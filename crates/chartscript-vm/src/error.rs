//! Why a script doesn't compile, in the language's words (ADR 0014, "Compiling").

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Display as _};

use chartscript_check::CheckError;
use chartscript_syntax::{LineIndex, Span};

use crate::missing::Missing;
use crate::settings::{InputType, InputValue};
use crate::{MAX_CALL_DEPTH, MAX_COLORS, MAX_STORAGE};

/// The bytes in 1 MiB.
const MEBIBYTE: u64 = 1_048_576;

/// The longest function name a location writes. A longer one is written `x`, as the checker's
/// messages do.
const QUOTED_BYTES: usize = 40;

/// Why a script doesn't compile, and where.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CompileError {
    /// The source the error points at.
    pub span: Span,
    /// What's wrong.
    pub kind: CompileErrorKind,
    /// The calls that led there, the innermost first, if it's inside a function.
    pub calls: Vec<Caller>,
}

/// A call of a function the script declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Caller {
    /// The function's name in its declaration.
    pub function: Span,
    /// The call.
    pub at: Span,
}

/// What's wrong, for a [`CompileError`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum CompileErrorKind {
    /// The checker found errors, which say what's wrong with the script.
    ScriptHasErrors,
    /// A setting doesn't suit its input.
    Setting(SettingError),
    /// A constant that depends on the settings or on a function's arguments doesn't suit where
    /// it's used (BUILTINS.md §2).
    Constant(Box<CheckError>),
    /// The script has more than [`MAX_OPERATIONS`](crate::MAX_OPERATIONS) operations.
    TooManyOperations(LimitPassed),
    /// Functions call each other more than [`MAX_CALL_DEPTH`](crate::MAX_CALL_DEPTH) deep.
    CallsTooDeep,
    /// What the script keeps from bar to bar takes more than [`MAX_STORAGE`](crate::MAX_STORAGE).
    TooMuchStorage {
        /// The bytes it takes.
        bytes: u64,
        /// What the error points at, the largest part of it.
        largest: StoragePart,
    },
    /// The script can make more than [`MAX_COLORS`](crate::MAX_COLORS) colours.
    TooManyColors,
    /// The colours of the script take more ways through the code than the compiler follows (ADR 0027).
    TooManyColorValues,
    /// The outputs' colours, added up, are more than
    /// [`MAX_OUTPUT_COLORS`](crate::MAX_OUTPUT_COLORS).
    TooManyOutputColors,
    /// A `mix` takes a colour that it made itself (ADR 0027).
    MixFeedsBack {
        /// The loop an earlier pass of which made the colour, or `None` if an earlier bar did.
        repeated_by: Option<Span>,
    },
    /// The compiler can't translate this yet.
    Missing(Missing),
    /// A bug in the compiler.
    Internal,
}

/// Where in the script's own code the 250,000 operations are passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LimitPassed {
    /// In a call the compiler was expanding.
    InCall,
    /// In a loop the compiler was unrolling.
    InLoop,
    /// In the script's own operations.
    Here,
}

/// What takes the storage a script keeps from bar to bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum StoragePart {
    /// A `state`.
    State,
    /// The history of a value.
    History,
}

/// Why an input doesn't take the setting it was given.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum SettingError {
    /// It's of another type than the input takes.
    WrongType {
        /// The setting.
        given: InputValue,
        /// What the input takes.
        takes: InputType,
    },
    /// It's `na` or infinite.
    NotFinite,
    /// It's outside the input's `from … to`.
    OutOfRange {
        /// The setting, as a script writes it: `300` or `50%`.
        value: String,
        /// The input's `from`, written the same way.
        from: String,
        /// The input's `to`.
        to: String,
    },
    /// It isn't one of the input's choices.
    NotAChoice {
        /// The setting, as a script writes it.
        value: String,
    },
}

impl CompileError {
    /// An error in the script's own code.
    pub(crate) const fn new(span: Span, kind: CompileErrorKind) -> Self {
        Self {
            span,
            kind,
            calls: Vec::new(),
        }
    }

    /// The error's message, in the language's words. It quotes `source`, the script compiled.
    #[must_use]
    pub fn message<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        fmt::from_fn(move |f| self.write_message(f, source))
    }

    /// The error as a user sees it, with its place before the message: `Line 5, column 9: …`, or
    /// `Line 5, column 9 (in rate, called on line 12): …` in a function.
    #[must_use]
    pub fn located<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        fmt::from_fn(move |f| {
            let lines = LineIndex::new(source);
            write_position(f, (source, &lines), self.span, self.calls.iter().copied())?;
            f.write_str(": ")?;
            self.write_message(f, source)
        })
    }

    fn write_message(&self, f: &mut fmt::Formatter<'_>, source: &str) -> fmt::Result {
        match &self.kind {
            CompileErrorKind::ScriptHasErrors => {
                f.write_str("this script has errors; fix them before running it")
            }
            CompileErrorKind::Setting(error) => {
                write!(f, "the setting for `{}` ", self.span.text(source))?;
                error.fmt(f)
            }
            CompileErrorKind::Constant(error) => error.message(source).fmt(f),
            CompileErrorKind::TooManyOperations(passes) => {
                f.write_str(
                    "once its functions and loops are expanded, this script has more than 250,000 \
                     operations; it passes the limit ",
                )?;
                f.write_str(match passes {
                    LimitPassed::InCall => "in the call here",
                    LimitPassed::InLoop => "in the loop here",
                    LimitPassed::Here => "here",
                })
            }
            CompileErrorKind::CallsTooDeep => write!(
                f,
                "functions call each other {} deep here; the limit is {MAX_CALL_DEPTH}",
                MAX_CALL_DEPTH.saturating_add(1)
            ),
            CompileErrorKind::TooMuchStorage { bytes, largest } => write!(
                f,
                "this script needs {} MiB for its state, history, lists and indicators, and a \
                 script may use {} MiB; this {} is the largest part",
                grouped(bytes.div_ceil(MEBIBYTE)),
                MAX_STORAGE.div_ceil(MEBIBYTE),
                match largest {
                    StoragePart::State => "`state`",
                    StoragePart::History => "history",
                }
            ),
            CompileErrorKind::TooManyColors => write!(
                f,
                "this script can make more than {MAX_COLORS} colours, the most it can have; it \
                 passes the limit here"
            ),
            CompileErrorKind::TooManyColorValues => f.write_str(
                "this script's colours take more ways through its code than the compiler can follow; it \
                 passes the limit here; choose colours in fewer places",
            ),
            CompileErrorKind::TooManyOutputColors => f.write_str(
                "the outputs of this script can have more than 4,096 colours in all; they pass the \
                 limit here",
            ),
            CompileErrorKind::MixFeedsBack { repeated_by } => {
                write_feeding_back(f, source, *repeated_by)
            }
            CompileErrorKind::Missing(missing) => {
                write!(f, "ChartScript can't run {missing} yet")
            }
            CompileErrorKind::Internal => f.write_str(
                "this script doesn't compile because of a bug in ChartScript; please report it with \
                 this script",
            ),
        }
    }
}

/// Writes that a `mix` takes its own colour, which an earlier pass of the loop at `repeated_by` made, or
/// an earlier bar.
fn write_feeding_back(
    f: &mut fmt::Formatter<'_>,
    source: &str,
    repeated_by: Option<Span>,
) -> fmt::Result {
    let Some(repeated) = repeated_by else {
        return f.write_str(
            "this `mix` takes a colour made from its own history, so it would make a new colour on \
             every bar; mix colours that don't depend on it",
        );
    };
    write!(
        f,
        "this `mix` takes a colour that an earlier pass of the loop on line {} made with it, so every \
         pass would make a new colour; work out the mix before the loop, or take the colour from a name \
         the loop doesn't assign",
        LineIndex::new(source)
            .line_column(source, repeated.start)
            .line
    )
}

/// `number` with a comma between each group of three digits: `32,768`.
fn grouped(number: u64) -> String {
    let digits = format!("{number}");
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && digits.len().saturating_sub(index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Writes where something is: `Line 5, column 9`, or `Line 5, column 9 (in rate, called on line 12)`
/// in a function, with `calls` the calls that led there, the innermost first. `source` is the script
/// with its lines, which a caller with many places works out once.
pub(crate) fn write_position(
    f: &mut fmt::Formatter<'_>,
    source: (&str, &LineIndex),
    span: Span,
    calls: impl Iterator<Item = Caller>,
) -> fmt::Result {
    let (text, lines) = source;
    let at = lines.line_column(text, span.start);
    write!(f, "Line {}, column {}", at.line, at.column)?;
    let mut opening = " (";
    for call in calls {
        let name = call.function.text(text);
        let shown = if name.len() > QUOTED_BYTES { "x" } else { name };
        let line = lines.line_column(text, call.at.start).line;
        write!(f, "{opening}in {shown}, called on line {line}")?;
        opening = ", ";
    }
    if opening == ", " {
        f.write_str(")")
    } else {
        Ok(())
    }
}

/// Writes what follows "the setting for `length`".
impl fmt::Display for SettingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongType { given, takes } => {
                match given {
                    InputValue::Number(_) => f.write_str("is a number")?,
                    InputValue::Bool(_) => f.write_str("is a bool")?,
                    InputValue::Side(_) => f.write_str("is a side")?,
                    InputValue::Column(field) => write!(f, "is the bar's `{}`", field.name())?,
                    InputValue::Color(_) => f.write_str("is a colour")?,
                    InputValue::Dash(_) => f.write_str("is a dash")?,
                    InputValue::PlotKind(_) => f.write_str("is a plot kind")?,
                    InputValue::Shape(_) => f.write_str("is a marker shape")?,
                    InputValue::Place(_) => f.write_str("is a place")?,
                }
                f.write_str(", and it takes ")?;
                f.write_str(match takes {
                    InputType::Number => "a number",
                    InputType::Fraction => "a fraction such as `50%`",
                    InputType::Risk => "a multiple of the stop such as `3R`",
                    InputType::Bool => "`true` or `false`",
                    InputType::Side => "`long`, `short` or `flat`",
                    InputType::Column => "a bar value such as `close`",
                    InputType::Color => "a colour such as `up` or `#7c5cff`",
                    InputType::Dash => "a dash such as `dashed`",
                    InputType::PlotKind => "a plot kind such as `line`",
                    InputType::Shape => "a marker shape such as `circle`",
                    InputType::Place => "`above` or `below`",
                })
            }
            Self::NotFinite => f.write_str("is `na`, and an input always has a value"),
            Self::OutOfRange { value, from, to } => {
                write!(f, "is {value}, and it goes from {from} to {to}")
            }
            Self::NotAChoice { value } => {
                write!(f, "is {value}, which isn't one of its choices")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::{String, ToString as _};
    use alloc::{format, vec};

    use chartscript_syntax::Span;

    use super::{Caller, CompileError, CompileErrorKind, grouped};

    #[test]
    fn long_numbers_have_commas() {
        for (number, expected) in [
            (0, "0"),
            (999, "999"),
            (1_000, "1,000"),
            (32_768, "32,768"),
            (123_456, "123,456"),
            (1_048_576, "1,048,576"),
        ] {
            assert_eq!(grouped(number), expected);
        }
    }

    // GRAMMAR.md §7, "Messages": a bug in ChartScript.
    #[test]
    fn a_compiler_bug_asks_for_a_report() {
        let error = CompileError::new(Span::new(0, 0), CompileErrorKind::Internal);
        assert_eq!(
            error.located("chartscript 1").to_string(),
            "Line 1, column 1: this script doesn't compile because of a bug in ChartScript; please \
             report it with this script",
            "at the start when nothing says where"
        );
    }

    // LANGUAGE.md §5: a message quotes at most 40 bytes of the script, and writes `x` for more.
    #[test]
    fn a_place_quotes_names_of_at_most_40_bytes() {
        for (length, shown) in [(40, "a".repeat(40)), (41, String::from("x"))] {
            let source = "a".repeat(length);
            let end = u32::try_from(length).unwrap();
            let error = CompileError {
                calls: vec![Caller {
                    function: Span::new(0, end),
                    at: Span::new(0, 1),
                }],
                ..CompileError::new(Span::new(0, 1), CompileErrorKind::ScriptHasErrors)
            };
            let expected = format!(
                "Line 1, column 1 (in {shown}, called on line 1): this script has errors; fix them \
                 before running it"
            );
            assert_eq!(
                error.located(&source).to_string(),
                expected,
                "{length} bytes"
            );
        }
    }
}
