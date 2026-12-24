//! Calls of the output built-ins: `plot`, `hline`, `marker`, `fill`, `paint_candles`,
//! `paint_background` and `show` (BUILTINS.md §13).

use alloc::string::String;
use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Param, ParamType, Passing, ValueType};
use chartscript_maths::{NA, read_literal};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode, CallSuffix, Expr, TextPart};

use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop, all_at};
use crate::colors::{Role, WrittenColor};
use crate::instruction::{File, Instruction};
use crate::ir::{Address, Global, Op, OutputStep};
use crate::missing::Missing;
use crate::outputs::{Dash, Named, Output, OutputKind, Place, PlotKind, Shape, ShownAs, Texts};
use crate::prices;
use crate::program::BarField;
use crate::registers::{Registers, Size};

/// An argument of an output.
struct Given {
    param: &'static Param,
    value: GivenValue,
}

enum GivenValue {
    /// A value of the file it's in.
    At(File, Registers<Address>),
    Text(String),
}

impl<'a> Lowerer<'a> {
    /// The call `arguments` of the output `builtin`, at `at`: works out its arguments in the order
    /// they're written, pays, and draws its values in the order of its parameters.
    pub(super) fn output(
        &mut self,
        builtin: &'static Builtin,
        arguments: CallSuffix<'a>,
        at: Span,
    ) -> Lowered<()> {
        let bug = Stop::Bug(at);
        let given = self.output_arguments(arguments, at)?;
        let args = u32::try_from(given.len()).unwrap_or(u32::MAX);
        self.pay(prices::call(args), at);
        let mut texts = Vec::new();
        let mut constant = None;
        let mut color = None;
        let first = self.draws;
        for param in builtin.signature.ok_or(bug)?.params {
            let written = given.iter().find(|found| found.param.name == param.name);
            let (file, value) = match written.map(|found| &found.value) {
                Some(GivenValue::Text(text)) => {
                    texts.push((param.name, text.clone()));
                    continue;
                }
                Some(GivenValue::At(file, value)) => (*file, *value),
                None if param.ty == ParamType::Value(ValueType::Text) => continue,
                None if param.name == "offset" => continue,
                None => self.default_of(param).ok_or(bug)?,
            };
            if param.name == "offset" || param.name == "price" {
                constant = Some(value.num);
                continue;
            }
            if param.ty == ParamType::Value(ValueType::Color) {
                color = Some(value.word);
            }
            self.draw(file, value, at);
        }
        let output = Output {
            span: at,
            kind: kind_of(builtin.name, &texts).ok_or(bug)?,
            colors: Vec::new(),
            texts: texts_of(builtin.name, &texts, &given),
            first,
        };
        let step = OutputStep {
            index: self.outputs.len(),
            color: color.ok_or(bug)?,
            constant,
        };
        self.outputs.push(output);
        self.step(0, at, Op::Output(step));
        Ok(())
    }

    /// Works out the arguments of an output.
    fn output_arguments(&mut self, arguments: CallSuffix<'a>, at: Span) -> Lowered<Vec<Given>> {
        let mut given = Vec::new();
        for arg in arguments.args() {
            let found = self.checked.types().parameter(arg.syntax().id());
            let param = found.ok_or(Stop::Bug(at))?.param;
            let expr = arg.value().ok_or(Stop::Bug(at))?;
            let ty = self.type_of(expr);
            let value = if ty == Some(ValueType::Text) {
                GivenValue::Text(self.literal_text(expr)?)
            } else {
                let place = self.value(Some(expr), at)?;
                self.check_constant(arg, place);
                GivenValue::At(file_of(ty), place)
            };
            given.push(Given { param, value });
        }
        Ok(given)
    }

    /// Gives an output the value at `value`.
    fn draw(&mut self, file: File, value: Registers<Address>, at: Span) {
        let place = self.draws;
        let (size, draw) = match file {
            File::Num => (
                Size::NUM,
                Instruction::DrawNum {
                    place: place.nums,
                    from: value.num,
                },
            ),
            File::Word => (
                Size::WORD,
                Instruction::DrawWord {
                    place: place.words,
                    from: value.word,
                },
            ),
        };
        self.draws = place.plus(size);
        self.emit(0, at, draw);
    }

    /// The default of the optional parameter `param`, as BUILTINS.md writes it.
    pub(super) fn default_of(&mut self, param: &Param) -> Option<(File, Registers<Address>)> {
        let Passing::Optional { default } = param.passing else {
            return None;
        };
        let ParamType::Value(ty) = param.ty else {
            return None;
        };
        if let Some(field) = BarField::named(default) {
            return Some((File::Num, all_at(self.globals.num(Global::Bar(field)).0)));
        }
        let word = match ty {
            ValueType::Number | ValueType::Fraction => {
                let number = if default == "na" {
                    NA
                } else {
                    read_literal(default).ok()?
                };
                return Some((File::Num, self.constant_num(number)));
            }
            ValueType::Color if default == "na" => 0,
            ValueType::Color => {
                let color = WrittenColor::role(Role::named(default)?);
                return Some((File::Word, self.constant_color(color)));
            }
            ValueType::Dash => Dash::named(default)?.word(),
            ValueType::PlotKind => PlotKind::named(default)?.word(),
            ValueType::Shape => Shape::named(default)?.word(),
            ValueType::Place => Place::named(default)?.word(),
            ValueType::Bool
            | ValueType::Side
            | ValueType::Risk
            | ValueType::Text
            | ValueType::Timeframe
            | ValueType::Symbol
            | _ => return None,
        };
        Some((File::Word, self.constant_word(word)))
    }

    /// The register of a colour the script writes.
    pub(super) fn constant_color(&mut self, color: WrittenColor) -> Registers<Address> {
        all_at(self.globals.word(Global::Color(color)).0)
    }

    /// The text `expr`, which has to be a literal without a `{…}` until text runs (#25).
    pub(super) fn literal_text(&mut self, expr: Expr<'a>) -> Lowered<String> {
        let span = expr.syntax().span();
        let missing = Missing::Values(ValueType::Text);
        let Some(Expr::Text(text)) = without_brackets(expr) else {
            return self.missing(missing, span);
        };
        let mut out = String::new();
        for part in text.parts() {
            let TextPart::Chunk(chunk) = part else {
                return self.missing(missing, span);
            };
            read_chunk(chunk.text(), &mut out).ok_or(Stop::Bug(span))?;
        }
        Ok(out)
    }
}

/// The file of a value of type `ty`. A bare `na` that nothing fixes the type of is a number.
fn file_of(ty: Option<ValueType>) -> File {
    match ty {
        None | Some(ValueType::Number | ValueType::Fraction | ValueType::Risk) => File::Num,
        Some(_) => File::Word,
    }
}

/// Whether `name` is an output.
pub(super) fn is_output(name: &str) -> bool {
    kind_of(name, &[]).is_some()
}

/// What the output `name` is, with its title among `texts`.
fn kind_of(name: &str, texts: &[(&str, String)]) -> Option<OutputKind> {
    let title = text_named("title", texts);
    Some(match name {
        "plot" => OutputKind::Plot { title, offset: 0 },
        "hline" => OutputKind::Hline { title, price: 0.0 },
        "marker" => OutputKind::Marker { title, offset: 0 },
        "fill" => OutputKind::Fill,
        "paint_candles" => OutputKind::PaintCandles,
        "paint_background" => OutputKind::PaintBackground,
        "show" => OutputKind::Show,
        _ => return None,
    })
}

/// The texts of the output `name` that a run gives.
fn texts_of(name: &str, texts: &[(&str, String)], given: &[Given]) -> Texts {
    if name == "marker" {
        return Texts::Marker(text_named("text", texts));
    }
    if name != "show" {
        return Texts::None;
    }
    let value = given.iter().find(|found| found.param.name == "value");
    Texts::Show {
        row: text_named("row", texts),
        column: text_named("column", texts),
        value: match value.map(|found| &found.value) {
            Some(GivenValue::Text(text)) => ShownAs::Text(text.clone()),
            Some(GivenValue::At(File::Word, _)) => ShownAs::Bool,
            Some(GivenValue::At(File::Num, _)) | None => ShownAs::Number,
        },
    }
}

/// The text passed for the parameter `name`. Every one that can be left out is empty by default.
fn text_named(name: &str, texts: &[(&str, String)]) -> String {
    let found = texts.iter().find(|(param, _)| *param == name);
    found.map_or_else(String::new, |(_, text)| text.clone())
}

/// Adds the characters that `chunk` of a text stands for to `out` (GRAMMAR.md §2, "Text"). `None` if
/// it has an escape that isn't one, which the lexer refuses.
fn read_chunk(chunk: &str, out: &mut String) -> Option<()> {
    let mut chars = chunk.chars();
    while let Some(next) = chars.next() {
        let read = match next {
            // `{{` and `}}`.
            '{' | '}' => chars.next()?,
            '\\' => match chars.next()? {
                'n' => '\n',
                't' => '\t',
                'u' => {
                    let digits: String = chars
                        .by_ref()
                        .take_while(|digit| *digit != '}')
                        .skip(1)
                        .collect();
                    char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?
                }
                quoted @ ('"' | '\\') => quoted,
                _ => return None,
            },
            plain => plain,
        };
        out.push(read);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use alloc::string::String;

    use super::read_chunk;

    // GRAMMAR.md §2, "Text".
    #[test]
    fn a_text_reads_its_escapes() {
        for (chunk, expected) in [
            ("RSI 14", Some("RSI 14")),
            (r#"a \"b\" \\ c"#, Some(r#"a "b" \ c"#)),
            (r"a\nb\tc", Some("a\nb\tc")),
            (r"\u{e9}\u{1F600}!", Some("\u{e9}\u{1F600}!")),
            ("{{x}}", Some("{x}")),
            ("", Some("")),
            (r"\q", None),
            (r"\u{D800}", None),
            (r"\", None),
        ] {
            let mut out = String::new();
            let read = read_chunk(chunk, &mut out).map(|()| out.as_str());
            assert_eq!(read, expected, "{chunk}");
        }
    }
}
