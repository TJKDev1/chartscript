//! The errors for constants, and their messages (BUILTINS.md §2, §11 and §12; LANGUAGE.md §9;
//! ADR 0006).

use alloc::string::String;
use core::fmt;

use chartscript_syntax::Span;

use super::types::InputPart;
use super::{line_of, quoted};
use crate::builtins::{Builtin, Constancy, Param};
use crate::constants::InputLimits;
use crate::constants::fold::is_whole;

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
        /// The value, as the message writes it: `0` or `20,000`.
        value: String,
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
    /// An input whose `from`, or whose default when it has no `from`, is below what a length, an
    /// index or a place it's passed as takes (BUILTINS.md §2).
    InputTooLow {
        /// Where the input is passed.
        used: ConstantUse,
        /// [`InputPart::From`] or [`InputPart::Default`].
        part: InputPart,
        /// The part's value, as the message writes it.
        value: String,
        /// The least `used` takes.
        least: u32,
    },
    /// An input whose `to`, or whose default when it has no `to`, is past what a length it's
    /// passed as takes (BUILTINS.md §2).
    InputTooHigh {
        /// Where the input is passed.
        used: ConstantUse,
        /// [`InputPart::To`] or [`InputPart::Default`].
        part: InputPart,
        /// The part's value, as the message writes it.
        value: String,
        /// The most `used` takes.
        most: u32,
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

impl ConstantUse {
    /// The whole numbers this use takes, or `None` for a constant that counts nothing, such as
    /// `hline`'s price.
    pub(crate) const fn limits(self) -> Option<InputLimits> {
        match self {
            Self::Argument { param, .. } => param.constancy.limits(),
            Self::Index { .. } => Some(InputLimits {
                from: Some(0),
                to: None,
            }),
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
                        if let Some(InputLimits {
                            from: Some(least),
                            to: Some(most),
                        }) = param.constancy.limits()
                        {
                            write!(
                                f,
                                ", which goes from {} to {}",
                                shown_count(least),
                                shown_count(most)
                            )?;
                        }
                    }
                    None => write_range(f, builtin, param)?,
                }
                write_value(f, Some(value), *from)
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
                write_value(f, value.as_deref(), *from)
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
                write_value(f, Some("na"), *from)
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
                write!(f, " needs at least {}; write ", shown_count(*least))?;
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
                write!(f, " takes at most {}; write ", shown_count(*most))?;
                write_fix(f, *part, *most)
            }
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
/// `let`".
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
    }
}

/// "`sma` needs `length` from 1 to 10,000", or for a place "`at` counts places from the newest
/// item, at 0, so `i` can't be below 0".
fn write_range(f: &mut fmt::Formatter<'_>, builtin: &Builtin, param: &Param) -> fmt::Result {
    match param.constancy.limits() {
        Some(InputLimits {
            from: Some(least),
            to: Some(most),
        }) => write!(
            f,
            "`{}` needs `{}` from {} to {}",
            builtin.name,
            param.name,
            shown_count(least),
            shown_count(most)
        ),
        // Only lengths and places have a range, and a place has no most.
        Some(_) | None => write!(
            f,
            "`{}` counts places from the newest item, at 0, so `{}` can't be below 0",
            builtin.name, param.name
        ),
    }
}

/// "; this one is 0", or "; these settings make it 0". A value of `None` is within rounding of
/// a whole number.
fn write_value(f: &mut fmt::Formatter<'_>, value: Option<&str>, from: ValueFrom) -> fmt::Result {
    match (value, from) {
        (Some(shown), ValueFrom::Literals) => write!(f, "; this one is {shown}"),
        (Some(shown), ValueFrom::Settings) => write!(f, "; these settings make it {shown}"),
        (None, ValueFrom::Literals) => {
            f.write_str("; this one isn't a whole number after rounding")
        }
        (None, ValueFrom::Settings) => {
            f.write_str("; with these settings it isn't a whole number after rounding")
        }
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

/// "`from 2`", "`to 10_000`" or "`= 1`": the part written with `bound`.
fn write_fix(f: &mut fmt::Formatter<'_>, part: InputPart, bound: u32) -> fmt::Result {
    let keyword = match part {
        InputPart::From => "from",
        InputPart::To => "to",
        InputPart::Default | InputPart::Step | InputPart::Choice => "=",
    };
    write!(f, "`{keyword} {}`", written_count(bound))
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
