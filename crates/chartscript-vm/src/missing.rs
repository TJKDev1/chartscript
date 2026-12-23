//! The names of what the compiler can't translate yet. `lower` decides where each applies: search for
//! `self.missing`. A built-in is missing until `calls::start` finds a `Callee` for it. Each issue
//! that adds something takes its name off this list.

use core::fmt;

use chartscript_check::builtins::{Builtin, ValueType};

/// A part of the language the compiler can't translate yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Missing {
    /// A built-in, such as `ema` or `plot`.
    Builtin(&'static Builtin),
    /// History, `x[n]`.
    History,
    /// Libraries, their functions included.
    Libraries,
    /// Lists.
    Lists,
    /// `state`.
    State,
    /// Strategies.
    Strategies,
    /// Values of a type, such as text.
    Values(ValueType),
    /// `when`.
    When,
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self {
            Self::Builtin(builtin) => return write!(f, "`{}`", builtin.name),
            Self::History => "history",
            Self::Libraries => "libraries",
            Self::Lists => "lists",
            Self::State => "`state`",
            Self::Strategies => "strategies",
            Self::Values(ty) => values(*ty),
            Self::When => "`when`",
        };
        f.write_str(what)
    }
}

/// Values of type `ty`, in a trader's words.
const fn values(ty: ValueType) -> &'static str {
    match ty {
        ValueType::Number => "numbers",
        ValueType::Bool => "bools",
        ValueType::Text => "text",
        ValueType::Color => "colours",
        ValueType::Dash => "line styles",
        ValueType::PlotKind => "plot kinds",
        ValueType::Shape => "marker shapes",
        ValueType::Place => "marker places",
        ValueType::Side => "sides",
        ValueType::Timeframe => "timeframes",
        ValueType::Fraction => "fractions",
        ValueType::Risk => "multiples of the stop",
        ValueType::Symbol => "other markets",
        _ => "values of this type",
    }
}
