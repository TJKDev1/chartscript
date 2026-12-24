//! The errors for where a statement or a call may go, and their messages (LANGUAGE.md §8 and §9,
//! GRAMMAR.md §5, "Where things may appear" and "Effects and state").

use core::fmt;

use super::quoted;
use super::types::Keyword;
use crate::builtins::{Builtin, BuiltinKind, Gap};
use crate::placement::StatefulKind;

/// An error in where a statement or a call goes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlacementError {
    /// An effect, such as `alert`, outside every `when` (LANGUAGE.md §8).
    EffectOutsideWhen {
        /// The outermost `if` or `for` block it's in, if it's in one; never `when`, as an effect
        /// inside one is in place.
        block: Option<Keyword>,
    },
    /// An output, such as `plot`, inside a block (BUILTINS.md §13).
    OutputInBlock {
        /// The outermost block it's in.
        block: Keyword,
        /// How the output leaves out bars, for the fix.
        gap: Gap,
    },
    /// An effect called in a function's body (LANGUAGE.md §9).
    FunctionCallsEffect,
    /// An output called in a function's body (LANGUAGE.md §9).
    FunctionCallsOutput,
    /// A function that calls itself (LANGUAGE.md §9).
    FunctionCallsItself,
    /// A stateful call, or a read of a computed value's history, where it doesn't run on every
    /// bar (LANGUAGE.md §9).
    StatefulCallNotEveryBar {
        /// Where it is.
        place: Skipped,
        /// What keeps state. The error points at the name of a call, or at the whole read of a
        /// computed value's history (ADR 0003).
        kind: StatefulKind,
    },
    /// A `when` inside a block or a function (GRAMMAR.md §5).
    WhenNotAtTopLevel {
        /// The outermost block or the function it's in.
        inside: Enclosing,
    },
    /// A `state` inside an `if`, `when` or `for` block (GRAMMAR.md §5).
    StateInBlock {
        /// The outermost block it's in.
        block: Keyword,
    },
    /// A `state` after a `return` inside an `if` or `for` block, which may end the function first
    /// (ADR 0026).
    StateAfterReturn {
        /// The keyword of the outermost block the `return` is in.
        block: Keyword,
    },
    /// `all` anywhere but `exit(all)` (BUILTINS.md §3).
    AllOutsideExit,
    /// `live`, the host's colour, used in a script (BUILTINS.md §3).
    HostColorUsed,
    /// A built-in for strategies only, such as `enter` or `position`, in an indicator
    /// (BUILTINS.md §14 and §15).
    StrategyOnlyInIndicator,
    /// A built-in for strategies only in a library, whose functions serve indicators too
    /// (BUILTINS.md §14 and §15).
    StrategyOnlyInLibrary {
        /// The built-in, a function to call or a value to read.
        builtin: &'static Builtin,
    },
}

/// Where a stateful call doesn't run on every bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Skipped {
    /// Inside an `if` or `when` block, an `else` block included.
    Block(Keyword),
    /// In the condition of an `else if` (ADR 0021).
    ElseIfCondition,
    /// In a branch of an `if` expression, or the condition of its `else if`.
    IfExpression,
    /// On the right of `and`.
    RightOfAnd,
    /// On the right of `or`.
    RightOfOr,
    /// Inside a `for` over a range whose bounds aren't constants.
    LoopWithoutConstantBounds,
    /// Inside a `for` over a list.
    LoopOverList,
    /// Inside a `for` that has a `return` in it, which may end the function before the loop's next
    /// pass (ADR 0026).
    LoopWithReturn,
    /// After a `return` inside a block of this keyword, the outermost one, which may end the
    /// function first (ADR 0026).
    AfterReturn(Keyword),
}

/// What a misplaced statement is inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Enclosing {
    /// A block.
    Block(Keyword),
    /// A function's body.
    Function,
}

impl PlacementError {
    /// Writes the message. `text` is the source the error points at.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per error, each its message, so the messages read as a table"
    )]
    pub(super) fn write(&self, f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
        match self {
            Self::EffectOutsideWhen { block } => {
                write!(f, "`{text}` can only be used inside `when`")?;
                match block {
                    None => f.write_str(
                        "; put it in a `when` block, with the condition it should run on",
                    ),
                    Some(Keyword::For) => f.write_str("; put the `for` inside a `when` block"),
                    // Never `When`: an effect inside one is in place.
                    Some(Keyword::If | Keyword::When) => f.write_str(
                        ", not `if`; write `when` in place of `if`, and add `on every bar` to run \
                         it on every bar where the condition holds",
                    ),
                }
            }
            Self::OutputInBlock { block, gap } => {
                write!(
                    f,
                    "`{text}` goes outside every block, because it's a fixed entry in the settings \
                     window; move it out of the `{}`",
                    block.text()
                )?;
                match gap {
                    Gap::NaValue => f.write_str(
                        ", and give it `na` on the bars it shouldn't draw, as in \
                         `if c then x else na`",
                    ),
                    Gap::Condition => f.write_str(", and pass the condition as its first value"),
                    Gap::NaColor => {
                        f.write_str(", and give its colour `na` on the bars it shouldn't paint")
                    }
                    Gap::None => Ok(()),
                }
            }
            Self::FunctionCallsEffect => write!(
                f,
                "`{text}` is an effect, which a function can't call; return a value, and call \
                 `{text}` in a `when` outside the function"
            ),
            Self::FunctionCallsOutput => write!(
                f,
                "`{text}` is an output, which a function can't call; return the value, and call \
                 `{text}` outside the function"
            ),
            Self::FunctionCallsItself => write!(
                f,
                "`{text}` can't call itself; loop with `for`, or keep a running value in a `state`"
            ),
            Self::StatefulCallNotEveryBar { place, kind } => write_skipped(f, text, *place, *kind),
            Self::WhenNotAtTopLevel { inside } => {
                f.write_str(
                    "`when` only goes at the top level of a script, because each one remembers \
                     its condition from the bar before; ",
                )?;
                match inside {
                    Enclosing::Block(keyword @ (Keyword::If | Keyword::When)) => write!(
                        f,
                        "move it out of the `{}`, and join the conditions with `and`, as in \
                         `when a and b`",
                        keyword.text()
                    ),
                    Enclosing::Block(Keyword::For) => f.write_str("move it out of the `for`"),
                    Enclosing::Function => {
                        f.write_str("return a value, and use it in a `when` outside the function")
                    }
                }
            }
            Self::StateInBlock { block } => write!(
                f,
                "`state` only goes at the top level of a script or of a function, because a \
                 `state` in a block would start on whichever bar the block first runs; declare \
                 it above the `{}`, and assign it in the block",
                block.text()
            ),
            Self::StateAfterReturn { block } => write!(
                f,
                "`state` can't be declared after {statement} with a `return` in it, because it \
                 would only start on the first bar that gets past the `return`; declare it above \
                 that `{block}`",
                statement = block.statement(),
                block = block.text()
            ),
            Self::AllOutsideExit => {
                f.write_str("`all` only goes in `exit(all)`, where it means both sides")
            }
            Self::HostColorUsed => f.write_str(
                "`live` is the host's colour for live values, which a script can't use; pick \
                 another colour, such as `accent`",
            ),
            Self::StrategyOnlyInIndicator => write!(
                f,
                "`{text}` is for strategies only; start the script with `strategy \"…\"` in \
                 place of `indicator \"…\"`"
            ),
            Self::StrategyOnlyInLibrary { builtin } => match builtin.kind {
                BuiltinKind::Function => write!(
                    f,
                    "`{text}` is for strategies only, so a library can't call it; return a \
                     value from the function, and call `{text}` in a `when` in the strategy"
                ),
                // `position` and `equity`, the strategy's values.
                BuiltinKind::Value
                | BuiltinKind::Constant(_)
                | BuiltinKind::Method
                | BuiltinKind::Reserved => write!(
                    f,
                    "`{text}` is for strategies only, so a library can't read it; give the \
                     function a parameter, and pass the value in from the strategy"
                ),
            },
        }
    }
}

/// The message for what keeps state, of kind `kind` and written `text`, at `place`, where it
/// doesn't run on every bar.
fn write_skipped(
    f: &mut fmt::Formatter<'_>,
    text: &str,
    place: Skipped,
    kind: StatefulKind,
) -> fmt::Result {
    let verb = match kind {
        StatefulKind::Builtin(_) | StatefulKind::Function(_) => {
            write!(f, "`{text}` has to run on every bar")?;
            "called"
        }
        StatefulKind::ComputedHistory => {
            write!(
                f,
                "`{}` reads the history of a computed value, which is kept from bar to bar",
                quoted(text)
            )?;
            "read"
        }
    };
    write!(f, ", so it can't be {verb} ")?;
    write_place(f, place)?;
    write!(f, ", {}; ", reason(place))?;
    match kind {
        StatefulKind::Builtin(_) | StatefulKind::Function(_) => {
            f.write_str("put it in a `let` above ")?;
        }
        StatefulKind::ComputedHistory => f.write_str("put the value in a `let` above ")?,
    }
    match (above(place), place) {
        // The call isn't in the block, and the function may have others.
        (Some(keyword), Skipped::AfterReturn(_)) => write!(f, "that `{}`", keyword.text())?,
        (Some(keyword), _) => write!(f, "the `{}`", keyword.text())?,
        (None, _) => f.write_str("this line")?,
    }
    if kind == StatefulKind::ComputedHistory {
        f.write_str(", and read that name's history")?;
    }
    match place {
        Skipped::LoopWithoutConstantBounds => f.write_str(", or make the bounds constants"),
        Skipped::LoopOverList => f.write_str(", or loop over a range with constant bounds"),
        Skipped::LoopWithReturn => f.write_str(
            ", or assign the result to a `let` declared above the `for`, and `return` it below \
             the loop",
        ),
        Skipped::Block(_)
        | Skipped::ElseIfCondition
        | Skipped::IfExpression
        | Skipped::RightOfAnd
        | Skipped::RightOfOr
        | Skipped::AfterReturn(_) => Ok(()),
    }
}

/// Writes where `place` is, as in "inside `if`".
fn write_place(f: &mut fmt::Formatter<'_>, place: Skipped) -> fmt::Result {
    match place {
        Skipped::Block(keyword) => write!(f, "inside `{}`", keyword.text()),
        Skipped::ElseIfCondition => f.write_str("in an `else if` condition"),
        Skipped::IfExpression => f.write_str("in a branch of `if … then … else`"),
        Skipped::RightOfAnd => f.write_str("on the right of `and`"),
        Skipped::RightOfOr => f.write_str("on the right of `or`"),
        Skipped::LoopWithoutConstantBounds => {
            f.write_str("inside a `for` whose bounds aren't constants")
        }
        Skipped::LoopOverList => f.write_str("inside a `for` over a list"),
        Skipped::LoopWithReturn => f.write_str("inside a `for` with a `return` in it"),
        Skipped::AfterReturn(keyword) => {
            write!(f, "after {} with a `return` in it", keyword.statement())
        }
    }
}

/// Why a stateful call at `place` doesn't run on every bar.
const fn reason(place: Skipped) -> &'static str {
    match place {
        Skipped::Block(_) => "which doesn't run on every bar",
        Skipped::ElseIfCondition => "which only runs when the conditions before it were false",
        Skipped::IfExpression => "which only runs when it's chosen",
        Skipped::RightOfAnd => "which only runs when the left side is true",
        Skipped::RightOfOr => "which only runs when the left side is false",
        Skipped::LoopWithoutConstantBounds => "which can't be unrolled",
        Skipped::LoopOverList => "whose number of items changes from bar to bar",
        Skipped::LoopWithReturn => "which ends the loop early on some bars",
        Skipped::AfterReturn(_) => "which ends the function on some bars",
    }
}

/// The statement to put a `let` above, to move a stateful call out of `place`; `None` for the
/// line the call is on.
const fn above(place: Skipped) -> Option<Keyword> {
    match place {
        Skipped::Block(keyword) | Skipped::AfterReturn(keyword) => Some(keyword),
        Skipped::ElseIfCondition => Some(Keyword::If),
        Skipped::IfExpression | Skipped::RightOfAnd | Skipped::RightOfOr => None,
        Skipped::LoopWithoutConstantBounds | Skipped::LoopOverList | Skipped::LoopWithReturn => {
            Some(Keyword::For)
        }
    }
}
