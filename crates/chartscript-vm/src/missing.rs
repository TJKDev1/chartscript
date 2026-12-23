//! What the compiler can't translate yet, in one place. Each issue that adds something takes its
//! name off this list.

use core::fmt;

use chartscript_check::builtins::Builtin;

/// A part of the language the compiler can't translate yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Missing {
    /// A built-in, such as `ema` or `plot`.
    Builtin(&'static Builtin),
    /// Colours.
    Colors,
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
    /// Text.
    Text,
    /// Timeframes and markets.
    Timeframes,
    /// `when`.
    When,
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self {
            Self::Builtin(builtin) => return write!(f, "`{}`", builtin.name),
            Self::Colors => "colours",
            Self::History => "history",
            Self::Libraries => "libraries",
            Self::Lists => "lists",
            Self::State => "`state`",
            Self::Strategies => "strategies",
            Self::Text => "text",
            Self::Timeframes => "timeframes and markets",
            Self::When => "`when`",
        };
        f.write_str(what)
    }
}
