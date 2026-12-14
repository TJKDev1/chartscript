//! The errors for where a statement or a call may go, and their messages (LANGUAGE.md §8 and §9,
//! GRAMMAR.md §5, "Where things may appear" and "Effects and state").

use core::fmt;

use chartscript_syntax::Span;

use super::quoted;
use super::types::Keyword;
use crate::builtins::Gap;

/// An error in where a statement or a call goes.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PlacementError {
    /// An effect, such as `alert`, outside every `when` (LANGUAGE.md §8).
    EffectOutsideWhen {
        /// The outermost `if` or `for` block it's in, if it's in one.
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
    StatefulCallSkipped {
        /// Where it is.
        place: Skipped,
        /// What keeps state.
        call: Stateful,
    },
    /// A value passed to a parameter that bounds a `for` holding a stateful call, which isn't a
    /// constant (ADR 0006).
    LoopBoundNotConstant {
        /// The function's name.
        function: Span,
        /// The parameter's name.
        parameter: Span,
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
    /// `all` anywhere but `exit(all)` (BUILTINS.md §3).
    AllOutsideExit,
    /// `live`, the host's colour (LANGUAGE.md §4).
    HostColor,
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
}

/// What keeps state, for an error about where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Stateful {
    /// A call of a stateful built-in or function, whose name the error points at.
    Call,
    /// A read of a computed value's history, such as `(a + b)[1]`, which the error points at
    /// (ADR 0003).
    ComputedHistory,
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
    pub(super) fn write(
        &self,
        f: &mut fmt::Formatter<'_>,
        text: &str,
        source: &str,
    ) -> fmt::Result {
        match self {
            Self::EffectOutsideWhen { block } => {
                write!(f, "`{text}` can only be used inside `when`")?;
                match block {
                    None => f.write_str(
                        "; put it in a `when` block, with the condition it should run on",
                    ),
                    Some(Keyword::For) => f.write_str("; put the `for` inside a `when` block"),
                    Some(Keyword::If | Keyword::When) => f.write_str(
                        ", not `if`; write `when` in place of `if`, and add `on every bar` to run \
                         it on every bar where the condition holds",
                    ),
                }
            }
            Self::OutputInBlock { block, gap } => {
                write!(
                    f,
                    "`{text}` is an output, a fixed entry in the settings window, so it only goes \
                     at the top level of a script, outside every block; move it out of the \
                     `{}`",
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
                "`{text}` can't call itself, because every call is expanded in place; loop with \
                 `for`, or keep a running value in a `state`"
            ),
            Self::StatefulCallSkipped { place, call } => write_skipped(f, text, *place, *call),
            Self::LoopBoundNotConstant {
                function,
                parameter,
            } => write!(
                f,
                "`{}`'s `{}` sets the bounds of a `for` that keeps state, so every call passes a \
                 constant for it: a literal, an input, or arithmetic on them; `{}` isn't one",
                function.text(source),
                parameter.text(source),
                quoted(text)
            ),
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
                    Enclosing::Function => f.write_str(
                        "a function can't hold one, so return a value, and use it in a `when` \
                         outside the function",
                    ),
                }
            }
            Self::StateInBlock { block } => write!(
                f,
                "`state` only goes at the top level of a script or of a function, because a \
                 `state` in a block would start on whichever bar the block first runs; declare \
                 it above the `{}`, and assign it in the block",
                block.text()
            ),
            Self::AllOutsideExit => {
                f.write_str("`all` only goes in `exit(all)`, where it means both sides")
            }
            Self::HostColor => f.write_str(
                "`live` is the host's colour for live values, which a script can't use; pick \
                 another colour, such as `accent`",
            ),
        }
    }
}

/// The message for what keeps state, `call`, written `text`, where it doesn't run on every bar.
fn write_skipped(
    f: &mut fmt::Formatter<'_>,
    text: &str,
    place: Skipped,
    call: Stateful,
) -> fmt::Result {
    let verb = match call {
        Stateful::Call => {
            write!(f, "`{text}` keeps state")?;
            "called"
        }
        Stateful::ComputedHistory => {
            write!(
                f,
                "`{}` reads the history of a computed value, which is kept from bar to bar",
                quoted(text)
            )?;
            "read"
        }
    };
    let (place_text, reason) = where_and_why(place);
    write!(f, ", so it can't be {verb} {place_text}, {reason}; ")?;
    let above = match place {
        Skipped::Block(keyword) => match keyword {
            Keyword::If => "the `if`",
            Keyword::When => "the `when`",
            Keyword::For => "the `for`",
        },
        Skipped::ElseIfCondition => "the `if`",
        Skipped::IfExpression | Skipped::RightOfAnd | Skipped::RightOfOr => "this line",
        Skipped::LoopWithoutConstantBounds | Skipped::LoopOverList => "the `for`",
    };
    match call {
        Stateful::Call => write!(f, "put it in a `let` above {above}")?,
        Stateful::ComputedHistory => write!(
            f,
            "put the value in a `let` above {above}, and read that name's history"
        )?,
    }
    match place {
        Skipped::LoopWithoutConstantBounds => {
            f.write_str(", or make the bounds literals, inputs or arithmetic on them")
        }
        Skipped::LoopOverList => f.write_str(", or loop over a range with constant bounds"),
        Skipped::Block(_)
        | Skipped::ElseIfCondition
        | Skipped::IfExpression
        | Skipped::RightOfAnd
        | Skipped::RightOfOr => Ok(()),
    }
}

/// Where `place` is, and why a stateful call there doesn't run on every bar.
const fn where_and_why(place: Skipped) -> (&'static str, &'static str) {
    match place {
        Skipped::Block(keyword) => (
            match keyword {
                Keyword::If => "inside `if`",
                Keyword::When => "inside `when`",
                Keyword::For => "inside `for`",
            },
            "which doesn't run on every bar",
        ),
        Skipped::ElseIfCondition => (
            "in an `else if` condition",
            "which only runs when the conditions before it were false",
        ),
        Skipped::IfExpression => (
            "in a branch of `if … then … else`",
            "which only runs when it's chosen",
        ),
        Skipped::RightOfOr => (
            "on the right of `or`",
            "which only runs when the left side is false",
        ),
        Skipped::RightOfAnd => (
            "on the right of `and`",
            "which only runs when the left side is true",
        ),
        Skipped::LoopWithoutConstantBounds => (
            "inside a `for` whose bounds aren't constants",
            "where each pass needs a copy of the state",
        ),
        Skipped::LoopOverList => (
            "inside a `for` over a list",
            "whose number of items changes from bar to bar",
        ),
    }
}
