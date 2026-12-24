//! `when` blocks, and the calls that only they may make (LANGUAGE.md §8, BUILTINS.md §14).

use chartscript_check::builtins::Builtin;
use chartscript_syntax::Span;
use chartscript_syntax::ast::{self, AstNode, CallSuffix, WhenStmt, WhenTiming};

use super::{Lowered, Lowerer, Stop};
use crate::effects::{Statement, StatementKind};
use crate::instruction::{Instruction, Timing};
use crate::ir::{Lasting, Op, When};
use crate::prices;
use crate::registers::Size;

impl<'a> Lowerer<'a> {
    /// `when condition on … { … }`. The condition is worked out on every run, and a slot keeps what it was
    /// on the last closed bar.
    pub(super) fn when(&mut self, event: WhenStmt<'a>) -> Lowered<()> {
        let span = event.syntax().span();
        let bug = Stop::Bug(span);
        let written = event
            .timing()
            .map_or(Some(ast::Timing::Close), WhenTiming::timing);
        let timing = written.and_then(timing_of).ok_or(bug)?;
        let mark = self.mark();
        let condition = self.value(event.condition(), span)?.word;
        self.release(mark);
        let slots = self.body.current.state;
        self.body.current.state = slots.plus(Size::WORD);
        let done = self.new_label();
        let head = When {
            timing,
            condition,
            slot: slots.words,
            done,
        };
        self.step(prices::OPERATION, span, Op::Lasting(Lasting::When(head)));
        self.block(event.block().ok_or(bug)?)?;
        self.step(0, span, Op::Label(done));
        Ok(())
    }

    /// The call `arguments` of the effect `builtin`, at `at`.
    pub(super) fn effect(
        &mut self,
        builtin: &'static Builtin,
        arguments: CallSuffix<'a>,
        at: Span,
    ) -> Lowered<()> {
        let bug = Stop::Bug(at);
        let mut args = arguments.args();
        let message = args.next().and_then(ast::Arg::value).ok_or(bug)?;
        let kind = match builtin.name {
            "alert" => StatementKind::Alert {
                message: self.literal_text(message)?,
            },
            _ => return Err(bug),
        };
        let statement = u32::try_from(self.statements.len()).unwrap_or(u32::MAX);
        self.statements.push(Statement { span: at, kind });
        self.emit(prices::call(1), at, Instruction::Fire { statement });
        Ok(())
    }
}

/// Whether `name` is an effect that compiles.
pub(super) fn is_effect(name: &str) -> bool {
    name == "alert"
}

/// The timing that the words `on …` name.
const fn timing_of(written: ast::Timing) -> Option<Timing> {
    Some(match written {
        ast::Timing::Close => Timing::Close,
        ast::Timing::Tick => Timing::Tick,
        ast::Timing::EveryBar => Timing::EveryBar,
        ast::Timing::EveryTick => Timing::EveryTick,
        _ => return None,
    })
}
