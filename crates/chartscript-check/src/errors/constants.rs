//! The errors for constants, and their messages (BUILTINS.md §2, §11 and §12; LANGUAGE.md §9;
//! ADR 0006).

use alloc::string::String;
use core::fmt;

use chartscript_syntax::Span;

use super::types::InputPart;
use super::{line_of, quoted};
use crate::builtins::{Builtin, Constancy, Param};
use crate::constants::fold::is_whole;
use crate::constants::{InputLimits, Range};

/// An error in a value that must be a constant, or in the constant itself.
///
/// `builtin` and `param` name a built-in and its parameter, and `function` and `parameter` a
/// function the script declares and its parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConstantError {
    /// An argument that must be a constant and isn't, such as `sma(close, bar_index)`
    /// (BUILTINS.md §2).
    NotConstant {
        /// The built-in called.
        builtin: &'static Builtin,
        /// The parameter that takes a constant.
        param: &'static Param,
        /// The `let` it reads that a statement assigns again, if that's why it isn't one.
        assigned: Option<Assigned>,
    },
    /// A `tf` or `symbol:` that isn't a literal or an input (BUILTINS.md §11).
    NotLiteralOrInput {
        /// The built-in called.
        builtin: &'static Builtin,
        /// `tf` or `symbol`.
        param: &'static Param,
    },
    /// A constant argument below or past what its parameter takes, as in `sma(close, 0)`, or as in
    /// `f(0)` for `fn f(n) = sma(close, n)`.
    OutOfRange {
        /// The built-in called.
        builtin: &'static Builtin,
        /// The parameter, whose [`Constancy`] gives what it takes.
        param: &'static Param,
        /// The value, as the message writes it: `0`, `20,000` or `150%`. `None` if it's outside
        /// only by rounding, as `100% - 90% - 10%` is, whose digits would only confuse.
        value: Option<String>,
        /// Whether the inputs' defaults gave the value.
        from: ValueFrom,
        /// The function's parameter the value is passed to, which passes it on unchanged.
        through: Option<Passed>,
    },
    /// A constant argument that must be a whole number and isn't, as in `sma(close, 2.5)`.
    NotWholeNumber {
        /// The built-in called.
        builtin: &'static Builtin,
        /// The parameter.
        param: &'static Param,
        /// The value, as the message writes it, or `None` if it's within rounding of a whole
        /// number, as `0.1 * 3 * 10` is, whose digits would only confuse.
        value: Option<String>,
        /// Whether the inputs' defaults gave the value.
        from: ValueFrom,
        /// The function's parameter the value is passed to, which passes it on unchanged.
        through: Option<Passed>,
    },
    /// A constant argument that's `na` where that's no value, such as `hline(1e300 * 1e300, "H")`,
    /// whose result isn't finite (ADR 0013).
    IsNa {
        /// The built-in called.
        builtin: &'static Builtin,
        /// The parameter.
        param: &'static Param,
        /// Whether the inputs' defaults gave the value.
        from: ValueFrom,
        /// The function's parameter the value is passed to, which passes it on unchanged.
        through: Option<Passed>,
    },
    /// A call that passes something other than a constant to a parameter that needs one
    /// (ADR 0006).
    ParameterNotConstant {
        /// The function's name.
        function: Span,
        /// The parameter's name.
        parameter: Span,
        /// Why the parameter needs a constant.
        needs: NeedsConstant,
    },
    /// An input whose `from` or default is below what a length, an index, a place or a share it's
    /// passed as takes (BUILTINS.md §2).
    InputTooLow {
        /// Where the input is passed.
        used: ConstantUse,
        /// [`InputPart::From`] or [`InputPart::Default`].
        part: InputPart,
        /// The part's value, as the message writes it.
        value: String,
        /// The least `used` takes.
        least: Bound,
    },
    /// An input whose `to` or default is past what a length or a share it's passed as takes
    /// (BUILTINS.md §2).
    InputTooHigh {
        /// Where the input is passed.
        used: ConstantUse,
        /// [`InputPart::To`] or [`InputPart::Default`].
        part: InputPart,
        /// The part's value, as the message writes it.
        value: String,
        /// The most `used` takes.
        most: Bound,
    },
    /// An input passed as a length, an offset, an index or a place, whose default, `from`, `to`
    /// or `step` isn't a whole number (BUILTINS.md §2).
    InputNotWholeNumber {
        /// Where the input is passed.
        used: ConstantUse,
        /// The part that isn't whole. A choice never is: an input with a range has none.
        part: InputPart,
        /// The part's value, as the message writes it.
        value: String,
    },
    /// An input whose `from` is above its `to`, so no value fits (LANGUAGE.md §6).
    InputRangeReversed {
        /// `from`'s value, as the message writes it: `20`, `25%` or `3R`.
        from: String,
        /// `to`'s value, the same way.
        to: String,
        /// `from`'s value in the script, for the fix.
        from_written: Span,
        /// `to`'s value in the script.
        to_written: Span,
    },
    /// An input whose `step` is 0 or below (LANGUAGE.md §6).
    InputStepNotAboveZero {
        /// The step, as the message writes it.
        step: String,
        /// A step of the same type that would do: `1`, `1%` or `1R`.
        example: String,
    },
    /// An input whose default is outside its own `from … to` (LANGUAGE.md §6).
    InputDefaultOutside {
        /// The default, as the message writes it.
        default: String,
        /// `from`'s value, the same way.
        from: String,
        /// `to`'s value, the same way.
        to: String,
    },
    /// An input whose default isn't one of its choices (LANGUAGE.md §6).
    InputDefaultNotAChoice {
        /// The default in the script.
        default: Span,
    },
    /// A `title` that isn't a text written out, or that has a `{…}` in it (BUILTINS.md §13).
    TitleNotWritten {
        /// The output it's passed to.
        builtin: &'static Builtin,
    },
    /// A `title` that an output above has too (BUILTINS.md §13).
    TitleTaken {
        /// The output above.
        first: &'static Builtin,
        /// Where its name is, which gives the line.
        at: Span,
    },
}

/// The least or the most a constant argument takes, for an input passed as it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Bound {
    /// A whole number of bars or items, or an index or a place: `10,000`.
    Count(u32),
    /// A share in percent: `100%`.
    Percent(u32),
}

impl Bound {
    /// The bound as a number: 1 for `100%`.
    pub(crate) fn value(self) -> f64 {
        match self {
            Self::Count(count) => f64::from(count),
            Self::Percent(percent) => f64::from(percent) / 100.0,
        }
    }

    /// The bound as a message writes it in words: `10,000` or `100%`.
    fn shown(self) -> String {
        match self {
            Self::Count(count) => shown_count(count),
            Self::Percent(percent) => alloc::format!("{percent}%"),
        }
    }

    /// The bound as a script writes it: `10_000` or `100%`.
    fn written(self) -> String {
        match self {
            Self::Count(count) => written_count(count),
            Self::Percent(percent) => alloc::format!("{percent}%"),
        }
    }
}

/// Where a constant is used, for an error about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConstantUse {
    /// An argument of a built-in or a list method, such as `length` in `sma(close, length)`.
    Argument {
        /// The built-in.
        builtin: &'static Builtin,
        /// The parameter that takes the constant.
        param: &'static Param,
        /// The built-in's name in the call.
        at: Span,
    },
    /// The index of a read of history, `n` in `x[n]` (LANGUAGE.md §3).
    Index {
        /// The read's `[…]`.
        at: Span,
    },
}

impl ConstantUse {
    /// The range of the values this use takes, or `None` for a constant that takes any, such as
    /// `hline`'s price.
    pub(crate) const fn range(self) -> Option<Range> {
        match self {
            Self::Argument { param, .. } => param.constancy.range(),
            Self::Index { .. } => Some(Range::Whole(InputLimits {
                from: Some(0),
                to: None,
            })),
        }
    }

    /// Where it's used: the built-in's name, or the read's `[…]`.
    pub(crate) const fn at(self) -> Span {
        match self {
            Self::Argument { at, .. } | Self::Index { at } => at,
        }
    }
}

/// Why a function's parameter needs a constant from every call (ADR 0006).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum NeedsConstant {
    /// It sets the bounds of a `for` that keeps state, which the compiler unrolls.
    LoopBound,
    /// It sets a built-in's argument that takes a constant, such as a length.
    Argument(ConstantUse),
}

/// A function's parameter that a value is passed to, and that passes it on unchanged to a
/// built-in's constant argument (ADR 0006).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Passed {
    /// The function's name.
    pub function: Span,
    /// The parameter's name.
    pub parameter: Span,
    /// The built-in's name in the function, where the parameter is passed on.
    pub at: Span,
}

impl Passed {
    /// The parameter named at `parameter` of the function named at `function`, which passes it on
    /// to the built-in named at `at`.
    #[must_use]
    pub const fn new(function: Span, parameter: Span, at: Span) -> Self {
        Self {
            function,
            parameter,
            at,
        }
    }
}

/// A `let` that a statement assigns again, so it isn't a constant (BUILTINS.md §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Assigned {
    /// The `let`'s name where the constant reads it.
    pub name: Span,
    /// The first statement that assigns it.
    pub at: Span,
}

/// What a constant's value comes from, for the words a message uses for it. Literals come
/// first, so the greater of two parts' is what a result comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ValueFrom {
    /// Literals alone, so it's the same for every setting: "this one is 0".
    Literals,
    /// The inputs too, with their defaults: "these settings make it 0" (BUILTINS.md §2).
    Settings,
}

impl ConstantError {
    /// Writes the message. `text` is the source the error points at.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per error, each its message, so the messages read as a table"
    )]
    pub(super) fn write(
        &self,
        f: &mut fmt::Formatter<'_>,
        text: &str,
        source: &str,
    ) -> fmt::Result {
        match self {
            Self::NotConstant {
                builtin,
                param,
                assigned,
            } => {
                let reassigned =
                    assigned.map(|Assigned { name, at }| (name.text(source), line_of(source, at)));
                write_not_constant(f, builtin, param, reassigned, text)
            }
            Self::NotLiteralOrInput { builtin, param } => write!(
                f,
                "`{}`'s `{}` must be a literal or an input, because the chart loads it before the \
                 first bar; `{}` isn't one",
                builtin.name,
                param.name,
                quoted(text)
            ),
            Self::OutOfRange {
                builtin,
                param,
                value,
                from,
                through,
            } => {
                match through {
                    Some(passed) => {
                        write_passed(f, *passed, builtin, param, source)?;
                        match both_ends(param) {
                            Some((least, most)) => {
                                write!(f, ", which goes from {} to {}", least.shown(), most.shown())
                            }
                            // Only a place has no most.
                            None => f.write_str(", which can't be below 0"),
                        }?;
                    }
                    None => write_range(f, builtin, param)?,
                }
                let off_by_rounding = match from {
                    ValueFrom::Literals => "this one falls just outside after rounding",
                    ValueFrom::Settings => {
                        "with these settings it falls just outside after rounding"
                    }
                };
                write_value(f, value.as_deref(), *from, off_by_rounding)
            }
            Self::NotWholeNumber {
                builtin,
                param,
                value,
                from,
                through,
            } => {
                match through {
                    Some(passed) => {
                        write_passed(f, *passed, builtin, param, source)?;
                        f.write_str(", which must be a whole number")?;
                    }
                    None => write!(
                        f,
                        "`{}` needs a whole number for `{}`",
                        builtin.name, param.name
                    )?,
                }
                let off_by_rounding = match from {
                    ValueFrom::Literals => "this one isn't a whole number after rounding",
                    ValueFrom::Settings => {
                        "with these settings it isn't a whole number after rounding"
                    }
                };
                write_value(f, value.as_deref(), *from, off_by_rounding)
            }
            Self::IsNa {
                builtin,
                param,
                from,
                through,
            } => {
                match through {
                    Some(passed) => {
                        write_passed(f, *passed, builtin, param, source)?;
                        f.write_str(", which can't be `na`")?;
                    }
                    None => write!(f, "`{}`'s `{}` can't be `na`", builtin.name, param.name)?,
                }
                write_value(f, Some("na"), *from, "")
            }
            Self::ParameterNotConstant {
                function,
                parameter,
                needs,
            } => {
                write!(
                    f,
                    "`{}`'s `{}` ",
                    function.text(source),
                    parameter.text(source)
                )?;
                match needs {
                    NeedsConstant::LoopBound => {
                        f.write_str("sets the bounds of a `for` that keeps state")?;
                    }
                    NeedsConstant::Argument(used) => write_sets(f, *used, source)?,
                }
                write!(
                    f,
                    ", so every call must pass a constant for it, such as a literal or an input; \
                     `{}` isn't one",
                    quoted(text)
                )
            }
            Self::InputTooLow {
                used,
                part,
                value,
                least,
            } => {
                write_input_part(f, text, *part, value)?;
                f.write_str(", but ")?;
                write_user(f, *used, source)?;
                write!(f, " needs at least {}; write ", least.shown())?;
                write_fix(f, *part, *least)
            }
            Self::InputTooHigh {
                used,
                part,
                value,
                most,
            } => {
                write_input_part(f, text, *part, value)?;
                f.write_str(", but ")?;
                write_user(f, *used, source)?;
                write!(f, " takes at most {}; write ", most.shown())?;
                write_fix(f, *part, *most)
            }
            Self::InputRangeReversed {
                from,
                to,
                from_written,
                to_written,
            } => write!(
                f,
                "`{text}` goes from {from} to {to}, so no value fits; write `from {} to {}`",
                quoted(to_written.text(source)),
                quoted(from_written.text(source))
            ),
            Self::InputStepNotAboveZero { step, example } => write!(
                f,
                "`{text}` has a `step` of {step}, and a step has to be above 0; write one such as \
                 `step {example}`"
            ),
            Self::InputDefaultOutside { default, from, to } => write!(
                f,
                "`{text}` defaults to {default}, but it goes from {from} to {to}; write a default \
                 in that range"
            ),
            Self::InputDefaultNotAChoice { default } => write!(
                f,
                "`{text}` defaults to {}, which isn't one of its choices; add it to them, or make \
                 one of them the default",
                quoted(default.text(source))
            ),
            Self::TitleNotWritten { builtin } => write!(
                f,
                "`{}`'s `title` names its entry in the settings window, so it can't change; write \
                 a text without a `{{…}}`, such as `\"Average\"`",
                builtin.name
            ),
            Self::TitleTaken { first, at } => write!(
                f,
                "the `{}` on line {} already has this title, and each title names one entry in the \
                 settings window; give this one a title of its own",
                first.name,
                line_of(source, *at)
            ),
            Self::InputNotWholeNumber { used, part, value } => {
                write!(f, "`{text}` is {} ", noun(*used))?;
                write_user(f, *used, source)?;
                write!(
                    f,
                    ", so its {} must be a whole number; this one is {value}",
                    part.name()
                )
            }
        }
    }
}

/// "`ema`'s `length` must be a constant: …; `x` isn't one", or, for a `let` assigned again on
/// a line, "…, and `length` is assigned on line 6, so it isn't one; give the new value its own
/// `let`". For the width of `bbands` or `keltner`, it goes on with how to write bands whose width
/// changes.
fn write_not_constant(
    f: &mut fmt::Formatter<'_>,
    builtin: &Builtin,
    param: &Param,
    reassigned: Option<(&str, u32)>,
    text: &str,
) -> fmt::Result {
    let (name, param_name) = (builtin.name, param.name);
    match reassigned {
        Some((read, line)) => write!(
            f,
            "`{name}`'s `{param_name}` must be a constant, and `{read}` is assigned on line \
             {line}, so it isn't one; give the new value its own `let`"
        ),
        None => write!(
            f,
            "`{name}`'s `{param_name}` must be a constant: a literal, an input, or a `let` or \
             arithmetic on them; `{}` isn't one",
            quoted(text)
        ),
    }?;
    match upper_band(builtin, param) {
        Some(upper) if reassigned.is_none() => write!(
            f,
            "; for a width that changes from bar to bar, work out the bands yourself: the upper one is \
             `{upper}`, and the lower one has `-` in place of `+`"
        ),
        Some(_) | None => Ok(()),
    }
}

/// How a script writes the upper band of `builtin` itself, if `param` sets how wide its bands are.
fn upper_band(builtin: &Builtin, param: &Param) -> Option<&'static str> {
    match (builtin.name, param.name) {
        ("bbands", "mult") => Some("sma(src, length) + mult * stdev(src, length)"),
        ("keltner", "mult") => Some("ema(src, length) + mult * atr(atr_length)"),
        _ => None,
    }
}

/// "`sma` needs `length` from 1 to 10,000", "`mix` needs `share` from 0% to 100%", or for a
/// place "`at` counts places from the newest item, at 0, so `i` can't be below 0".
fn write_range(f: &mut fmt::Formatter<'_>, builtin: &Builtin, param: &Param) -> fmt::Result {
    match both_ends(param) {
        Some((least, most)) => write!(
            f,
            "`{}` needs `{}` from {} to {}",
            builtin.name,
            param.name,
            least.shown(),
            most.shown()
        ),
        // Only lengths, shares and places have a range, and a place has no most.
        None => write!(
            f,
            "`{}` counts places from the newest item, at 0, so `{}` can't be below 0",
            builtin.name, param.name
        ),
    }
}

/// The least and the most `param` takes, if it has both.
fn both_ends(param: &Param) -> Option<(Bound, Bound)> {
    let range = param.constancy.range()?;
    range.least().zip(range.most())
}

/// "; this one is 0", or "; these settings make it 0", or `off_by_rounding` for a value of `None`,
/// which would be right without rounding.
fn write_value(
    f: &mut fmt::Formatter<'_>,
    value: Option<&str>,
    from: ValueFrom,
    off_by_rounding: &str,
) -> fmt::Result {
    match (value, from) {
        (Some(shown), ValueFrom::Literals) => write!(f, "; this one is {shown}"),
        (Some(shown), ValueFrom::Settings) => write!(f, "; these settings make it {shown}"),
        (None, _) => write!(f, "; {off_by_rounding}"),
    }
}

/// "`f`'s `n` sets `sma`'s `length` on line 3".
fn write_passed(
    f: &mut fmt::Formatter<'_>,
    passed: Passed,
    builtin: &'static Builtin,
    param: &'static Param,
    source: &str,
) -> fmt::Result {
    write!(
        f,
        "`{}`'s `{}` ",
        passed.function.text(source),
        passed.parameter.text(source)
    )?;
    let used = ConstantUse::Argument {
        builtin,
        param,
        at: passed.at,
    };
    write_sets(f, used, source)
}

/// "sets `sma`'s `length` on line 3".
fn write_sets(f: &mut fmt::Formatter<'_>, used: ConstantUse, source: &str) -> fmt::Result {
    match used {
        ConstantUse::Argument { builtin, param, at } => write!(
            f,
            "sets `{}`'s `{}` on line {}",
            builtin.name,
            param.name,
            line_of(source, at)
        ),
        ConstantUse::Index { at } => {
            write!(f, "sets the index of `[…]` on line {}", line_of(source, at))
        }
    }
}

/// "`sma` on line 3", or "`[…]` on line 3".
fn write_user(f: &mut fmt::Formatter<'_>, used: ConstantUse, source: &str) -> fmt::Result {
    match used {
        ConstantUse::Argument { builtin, at, .. } => {
            write!(f, "`{}` on line {}", builtin.name, line_of(source, at))
        }
        ConstantUse::Index { at } => write!(f, "`[…]` on line {}", line_of(source, at)),
    }
}

/// "`length` starts at 1", "`length` goes to 20,000" or "`length` defaults to 0".
fn write_input_part(
    f: &mut fmt::Formatter<'_>,
    text: &str,
    part: InputPart,
    value: &str,
) -> fmt::Result {
    let verb = match part {
        InputPart::From => "starts at",
        InputPart::To => "goes to",
        // Only a default, `from` or `to` is out of range.
        InputPart::Default | InputPart::Step | InputPart::Choice => "defaults to",
    };
    write!(f, "`{text}` {verb} {value}")
}

/// "`from 2`", "`to 10_000`", "`to 100%`" or "`= 1`": the part written with `bound`.
fn write_fix(f: &mut fmt::Formatter<'_>, part: InputPart, bound: Bound) -> fmt::Result {
    let keyword = match part {
        InputPart::From => "from",
        InputPart::To => "to",
        InputPart::Default | InputPart::Step | InputPart::Choice => "=",
    };
    write!(f, "`{keyword} {}`", bound.written())
}

/// What an input passed to `used` is: "a length for", "an index for".
const fn noun(used: ConstantUse) -> &'static str {
    match used {
        ConstantUse::Argument { param, .. } => match param.constancy {
            Constancy::Offset => "an offset for",
            Constancy::Place => "a place for",
            // Only what must be a whole number gets here, so of these only a length.
            Constancy::Length { .. }
            | Constancy::Share
            | Constancy::Opacity
            | Constancy::Title
            | Constancy::Varies
            | Constancy::Constant
            | Constancy::LiteralOrInput => "a length for",
        },
        ConstantUse::Index { .. } => "an index for",
    }
}

/// A count as a message writes it in words: `10,000`.
pub(super) fn shown_count(count: u32) -> String {
    grouped(u64::from(count), ',')
}

/// A count as a script writes it: `10_000`.
fn written_count(count: u32) -> String {
    grouped(u64::from(count), '_')
}

/// `count` with `separator` between each group of three digits.
fn grouped(count: u64, separator: char) -> String {
    let digits = alloc::format!("{count}");
    let mut text = String::with_capacity(digits.len().saturating_mul(2));
    let length = digits.len();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && length.saturating_sub(at) % 3 == 0 {
            text.push(separator);
        }
        text.push(digit);
    }
    text
}

/// The size from which a message writes a number with an exponent, `1e16`, as the shortest form
/// that reads back as the same number does. Below it, digits grouped in threes read better.
const WITH_EXPONENT: f64 = 1e16;

/// A constant's value as a message writes it: `na`, `20,000`, `-1`, `2.5` or `1e30`.
///
/// Public so that the compiler's own messages can write numbers the way the checker's do.
#[must_use]
pub fn shown_number(value: f64) -> String {
    if value.is_nan() {
        return String::from("na");
    }
    if is_whole(value) && value.abs() < WITH_EXPONENT {
        let magnitude = alloc::format!("{:.0}", value.abs());
        let count = magnitude.parse::<u64>().unwrap_or(0);
        let sign = if value < 0.0 { "-" } else { "" };
        return alloc::format!("{sign}{}", grouped(count, ','));
    }
    alloc::format!("{value:?}")
}

/// A share as a message writes it, in percent: `na`, `150%`, `-10%` or `12.5%`.
///
/// It moves the decimal point in the text, because `0.07 * 100.0` isn't exactly 7.
#[must_use]
pub fn shown_percent(value: f64) -> String {
    if value.is_nan() {
        return String::from("na");
    }
    let scientific = alloc::format!("{value:e}");
    let (mantissa, power) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent = power.parse::<i32>().unwrap_or(0).saturating_add(2);
    let percent = alloc::format!("{mantissa}e{exponent}");
    match percent.parse::<f64>() {
        Ok(number) if number.is_finite() => alloc::format!("{}%", shown_number(number)),
        // Past the largest number once it's in percent.
        Ok(_) | Err(_) => alloc::format!("{percent}%"),
    }
}

#[cfg(test)]
mod tests {
    use super::shown_percent;

    #[test]
    fn percents_are_shown_from_the_shortest_digits() {
        let cases = [
            (1.5, "150%"),
            (0.07, "7%"),
            (1.07, "107%"),
            (0.125, "12.5%"),
            (0.0001, "0.01%"),
            (1e-6, "0.0001%"),
            (1e-7, "1e-5%"),
            (4.0 / 3.0, "133.33333333333334%"),
            (0.35 * 3.0, "104.99999999999999%"),
            (0.0, "0%"),
            (-0.0, "0%"),
            (-0.1, "-10%"),
            (200.0, "20,000%"),
            (1.5e13, "1,500,000,000,000,000%"),
            (1e14, "1e16%"),
            (1.5e30, "1.5e32%"),
            (1.5e307, "1.5e309%"),
            (f64::NAN, "na"),
        ];
        for (value, shown) in cases {
            assert_eq!(shown_percent(value), shown, "{value}");
        }
    }
}
