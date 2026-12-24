//! The names of what the compiler can't translate yet. `lower` decides where each applies: search for
//! `self.missing`. A built-in is missing until `calls::start` finds a `Callee` for it. Each issue
//! that adds something takes its name off this list.

use core::fmt;

use chartscript_check::builtins::{Builtin, ValueType};

/// A part of the language the compiler can't translate yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Missing {
    /// A built-in, such as `bars`.
    Builtin(&'static Builtin),
    /// Libraries, their functions included.
    Libraries,
    /// A list as a value: a copy of one, one that's passed to a function or given by one, or a choice of two.
    Lists,
    /// Values of a type, such as text.
    Values(ValueType),
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self {
            Self::Builtin(builtin) => return write!(f, "`{}`", builtin.name),
            Self::Libraries => "libraries",
            Self::Lists => "this use of a list",
            Self::Values(ty) => values(*ty),
        };
        f.write_str(what)
    }
}

/// Values of type `ty`, in a trader's words.
const fn values(ty: ValueType) -> &'static str {
    match ty {
        // Only the message of an alert can have a `{…}` yet (#25).
        ValueType::Text => "this use of text",
        ValueType::Color => "colours",
        ValueType::Dash => "line styles",
        ValueType::PlotKind => "plot kinds",
        ValueType::Shape => "marker shapes",
        ValueType::Place => "marker places",
        ValueType::Timeframe => "timeframes",
        ValueType::Symbol => "other markets",
        ValueType::Number
        | ValueType::Bool
        | ValueType::Side
        | ValueType::Fraction
        | ValueType::Risk
        | _ => "values of this type",
    }
}
