//! The errors for constants, and their messages (BUILTINS.md §2, §11 and §12; LANGUAGE.md §9;
//! ADR 0006).

use alloc::string::String;
use core::fmt;

use chartscript_syntax::{LineColumn, Span};

use super::quoted;
use super::types::InputPart;
use crate::builtins::{Builtin, Constancy, MAX_LENGTH, Param};
use crate::constants::fold::is_whole;

/// An error in a value that must be a constant, or in the constant itself.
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
    },
    /// A `tf` or `symbol:` that isn't a literal or an input (BUILTINS.md §11).
    NotLiteralOrInput {
        /// The built-in called.
        builtin: &'static Builtin,
        /// `tf` or `symbol`.
        param: &'static Param,
    },
    /// A constant argument below or past what its parameter takes, as in `sma(close, 0)`.
    OutOfRange {
        /// The built-in called.
        builtin: &'static Builtin,
        /// The parameter, whose [`Constancy`] gives what it takes.
        param: &'static Param,
        /// The value, as the message writes it: `0` or `20,000`.
        value: String,
        /// Whether the inputs' defaults gave the value.
        from: ValueFrom,
    },
    /// A constant argument that must be a whole number and isn't, as in `sma(close, 2.5)`.
    NotWholeNumber {
        /// The built-in called.
        builtin: &'static Builtin,
        /// The parameter.
        param: &'static Param,
        /// The value, as the message writes it.
        value: String,
        /// Whether the inputs' defaults gave the value.
        from: ValueFrom,
    },
    /// A call that passes something other than a constant to a parameter that needs one
    /// (ADR 0006).
    ParameterNotConstant {
        /// The function's name.
        function: Span,
        /// The parameter's name.
        parameter: Span,
        /// Why the parameter needs a constant.
        sets: Sets,
    },
    /// A constant passed to a parameter that a function passes on as a length, below or past
    /// what the length takes (ADR 0006).
    ParameterOutOfRange {
        /// The function's name.
        function: Span,
        /// The parameter's name.
        parameter: Span,
        /// The length it's passed on as.
        sets: ConstantUse,
        /// The value, as the message writes it.
        value: String,
        /// Whether the inputs' defaults gave the value.
        from: ValueFrom,
    },
    /// A constant passed to a parameter that a function passes on as a length, which isn't a
    /// whole number (ADR 0006).
    ParameterNotWholeNumber {
        /// The function's name.
        function: Span,
        /// The parameter's name.
        parameter: Span,
        /// The length it's passed on as.
        sets: ConstantUse,
        /// The value, as the message writes it.
        value: String,
        /// Whether the inputs' defaults gave the value.
        from: ValueFrom,
    },
    /// An input whose `from` is below what a length, an index or a place it's passed as takes
    /// (BUILTINS.md §2).
    InputFromTooLow {
        /// Where the input is passed.
        used: ConstantUse,
        /// The input's `from`, as the message writes it.
        from: String,
    },
    /// An input whose `to` is past what a length it's passed as takes (BUILTINS.md §2).
    InputToTooHigh {
        /// Where the input is passed.
        used: ConstantUse,
        /// The input's `to`, as the message writes it.
        to: String,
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
}

/// Where a constant that counts something is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConstantUse {
    /// An argument of a built-in or a list method, such as `length` in `sma(close, length)`.
    Argument {
        /// The built-in.
        builtin: &'static Builtin,
        /// The parameter, a length, an offset or a place.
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

/// Why a function's parameter needs a constant from every call (ADR 0006).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Sets {
    /// It sets the bounds of a `for` that keeps state, which the compiler unrolls.
    LoopBound,
    /// It sets a built-in's argument that takes a constant, such as a length.
    Argument(ConstantUse),
}

/// What a constant's value comes from, for the words a message uses for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ValueFrom {
    /// Literals alone: "this one is 0".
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
            Self::NotConstant { builtin, param } => write!(
                f,
                "`{}`'s `{}` must be a constant: a literal, an input, or a `let` or arithmetic on \
                 them; `{}` isn't one",
                builtin.name,
                param.name,
                quoted(text)
            ),
            Self::NotLiteralOrInput { builtin, param } => write!(
                f,
                "`{}`'s `{}` must be a literal or an input, because it becomes an edge in the \
                 engine's graph; `{}` isn't one",
                builtin.name,
                param.name,
                quoted(text)
            ),
            Self::OutOfRange {
                builtin,
                param,
                value,
                from,
            } => {
                write_range(f, builtin, param)?;
                write_value(f, value, *from)
            }
            Self::NotWholeNumber {
                builtin,
                param,
                value,
                from,
            } => {
                write!(
                    f,
                    "`{}` needs a whole number for `{}`",
                    builtin.name, param.name
                )?;
                write_value(f, value, *from)
            }
            Self::ParameterNotConstant {
                function,
                parameter,
                sets,
            } => {
                write!(
                    f,
                    "`{}`'s `{}` ",
                    function.text(source),
                    parameter.text(source)
                )?;
                match sets {
                    Sets::LoopBound => {
                        f.write_str("sets the bounds of a `for` that keeps state")?;
                    }
                    Sets::Argument(used) => write_sets(f, *used, source)?,
                }
                write!(
                    f,
                    ", so every call passes a constant for it; `{}` isn't one",
                    quoted(text)
                )
            }
            Self::ParameterOutOfRange {
                function,
                parameter,
                sets,
                value,
                from,
            } => {
                write!(
                    f,
                    "`{}`'s `{}` ",
                    function.text(source),
                    parameter.text(source)
                )?;
                write_sets(f, *sets, source)?;
                if let ConstantUse::Argument { param, .. } = sets
                    && let Constancy::Length { from: least } = param.constancy
                {
                    write!(
                        f,
                        ", which goes from {} to {}",
                        shown_count(least),
                        shown_count(MAX_LENGTH)
                    )?;
                }
                write_value(f, value, *from)
            }
            Self::ParameterNotWholeNumber {
                function,
                parameter,
                sets,
                value,
                from,
            } => {
                write!(
                    f,
                    "`{}`'s `{}` ",
                    function.text(source),
                    parameter.text(source)
                )?;
                write_sets(f, *sets, source)?;
                f.write_str(", which must be a whole number")?;
                write_value(f, value, *from)
            }
            Self::InputFromTooLow { used, from } => {
                let least = match used {
                    ConstantUse::Argument { param, .. } => match param.constancy {
                        Constancy::Length { from: least } => least,
                        Constancy::Varies
                        | Constancy::Offset
                        | Constancy::Constant
                        | Constancy::LiteralOrInput
                        | Constancy::Place => 0,
                    },
                    ConstantUse::Index { .. } => 0,
                };
                write!(f, "`{text}` starts at {from}, but ")?;
                write_user(f, *used, source)?;
                write!(f, " needs at least {least}; write `from {least}`")
            }
            Self::InputToTooHigh { used, to } => {
                write!(f, "`{text}` goes to {to}, but ")?;
                write_user(f, *used, source)?;
                write!(
                    f,
                    " takes at most {}; write `to {}`",
                    shown_count(MAX_LENGTH),
                    written_count(MAX_LENGTH)
                )
            }
            Self::InputNotWholeNumber { used, part, value } => {
                write!(f, "`{text}` is {} ", noun(*used))?;
                write_user(f, *used, source)?;
                let part_name = match part {
                    InputPart::Default => "default",
                    InputPart::From => "`from`",
                    InputPart::To => "`to`",
                    InputPart::Step => "`step`",
                    // An input with a range has no choices, so this never shows.
                    InputPart::Choice => "choice",
                };
                write!(
                    f,
                    ", so its {part_name} must be a whole number; this one is {value}"
                )
            }
        }
    }
}

/// "`sma` needs `length` from 1 to 10,000", or for a place "`at` counts places from the newest
/// item, at 0, so `i` can't be below 0".
fn write_range(f: &mut fmt::Formatter<'_>, builtin: &Builtin, param: &Param) -> fmt::Result {
    match param.constancy {
        Constancy::Length { from } => write!(
            f,
            "`{}` needs `{}` from {} to {}",
            builtin.name,
            param.name,
            shown_count(from),
            shown_count(MAX_LENGTH)
        ),
        // Only lengths and places have a range.
        Constancy::Place
        | Constancy::Varies
        | Constancy::Offset
        | Constancy::Constant
        | Constancy::LiteralOrInput => write!(
            f,
            "`{}` counts places from the newest item, at 0, so `{}` can't be below 0",
            builtin.name, param.name
        ),
    }
}

/// "; this one is 0", or "; these settings make it 0".
fn write_value(f: &mut fmt::Formatter<'_>, value: &str, from: ValueFrom) -> fmt::Result {
    match from {
        ValueFrom::Literals => write!(f, "; this one is {value}"),
        ValueFrom::Settings => write!(f, "; these settings make it {value}"),
    }
}

/// "sets `sma`'s `length` on line 3".
fn write_sets(f: &mut fmt::Formatter<'_>, used: ConstantUse, source: &str) -> fmt::Result {
    match used {
        ConstantUse::Argument { builtin, param, at } => write!(
            f,
            "sets `{}`'s `{}` on line {}",
            builtin.name,
            param.name,
            line(source, at)
        ),
        ConstantUse::Index { at } => {
            write!(f, "sets the index of `[…]` on line {}", line(source, at))
        }
    }
}

/// "`sma` on line 3", or "`[…]` on line 3".
fn write_user(f: &mut fmt::Formatter<'_>, used: ConstantUse, source: &str) -> fmt::Result {
    match used {
        ConstantUse::Argument { builtin, at, .. } => {
            write!(f, "`{}` on line {}", builtin.name, line(source, at))
        }
        ConstantUse::Index { at } => write!(f, "`[…]` on line {}", line(source, at)),
    }
}

/// What an input passed to `used` is: "a length for", "an index for".
const fn noun(used: ConstantUse) -> &'static str {
    match used {
        ConstantUse::Argument { param, .. } => match param.constancy {
            Constancy::Offset => "an offset for",
            Constancy::Place => "a place for",
            Constancy::Length { .. }
            | Constancy::Varies
            | Constancy::Constant
            | Constancy::LiteralOrInput => "a length for",
        },
        ConstantUse::Index { .. } => "an index for",
    }
}

/// The line `span` starts on.
fn line(source: &str, span: Span) -> u32 {
    LineColumn::of(source, span.start).line
}

/// A count as a message writes it in words: `10,000`.
fn shown_count(count: u32) -> String {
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
pub(crate) fn shown(value: f64) -> String {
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
