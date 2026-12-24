//! What a script does outside itself, in a `when` (LANGUAGE.md §8, BUILTINS.md §14): its statements,
//! which are fixed when it's compiled, and what a run fires.

use alloc::string::String;

use chartscript_syntax::Span;

/// A statement of the script that fires at most once on each bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Statement {
    /// The call.
    pub(crate) span: Span,
    pub(crate) kind: StatementKind,
}

/// Which it is, and what doesn't change from bar to bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StatementKind {
    /// Its message is a literal until a run can make text (#25).
    Alert { message: String },
}

/// Something a run fired.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Fired<'a> {
    /// The call that fired it. Each fires at most once on a bar, however many ticks it has.
    pub span: Span,
    /// Whether the bar arrived live ([`Machine::set_live_from`](crate::Machine::set_live_from)). An
    /// alert is sent, and an order placed with a broker, only if it did (LANGUAGE.md §3).
    pub is_live: bool,
    /// What it is.
    pub effect: Effect<'a>,
}

/// What a script does outside itself.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Effect<'a> {
    /// `alert(…)`, which sends a message through the user's alert settings.
    Alert {
        /// The message.
        message: &'a str,
    },
}

impl Statement {
    /// What it does when it fires.
    pub(crate) fn effect(&self) -> Effect<'_> {
        match &self.kind {
            StatementKind::Alert { message } => Effect::Alert { message },
        }
    }
}
