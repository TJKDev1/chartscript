//! Reads of history, `x[n]` (LANGUAGE.md §5, ADR 0006).

use chartscript_check::{DeclarationId, DeclarationKind, Folded, Resolution};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode, Expr, IndexSuffix};

use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop};
use crate::ir::{Address, History, HistoryRead, InputKind, Lasting, Op, ReadOf};
use crate::prices;
use crate::program::BarField;
use crate::registers::{Registers, Size};

/// What a read of history reads.
#[derive(Clone, Copy, Debug)]
pub(super) enum HistoryOf {
    /// A `let`, a `state` or a parameter.
    Name(DeclarationId),
    Input(DeclarationId),
    Bar(BarField),
    /// A value that's worked out for the read, such as `(a + b)[1]`.
    Computed,
}

/// The value a read of history reads, as it is on this bar.
#[derive(Clone, Copy, Debug)]
pub(super) struct Read {
    pub(super) of: HistoryOf,
    pub(super) now: Registers<Address>,
    /// Where it starts in the value of the name, for a field.
    pub(super) offset: Size,
    pub(super) size: Size,
}

impl<'a> Lowerer<'a> {
    /// What a read of the history of `base`, or of a field of it, reads if it's a name.
    pub(super) fn name_read(&self, base: Expr<'a>) -> Option<HistoryOf> {
        let Expr::Name(name) = without_brackets(base)? else {
            return None;
        };
        match self.checked.meaning(name.syntax().id())? {
            Resolution::Declared(id) => {
                let declaration = self.checked.names().declaration(id)?;
                Some(if declaration.kind == DeclarationKind::Input {
                    HistoryOf::Input(id)
                } else {
                    HistoryOf::Name(id)
                })
            }
            Resolution::Builtin(builtin) => BarField::named(builtin.name).map(HistoryOf::Bar),
            Resolution::Unresolved | _ => None,
        }
    }

    /// Reads `read` as many bars ago as `index` says, and gives where the result is. `at` is the
    /// whole read.
    pub(super) fn read_history(
        &mut self,
        read: &Read,
        index: IndexSuffix<'a>,
        at: Span,
    ) -> Lowered<Registers<Address>> {
        let to = self.fresh(read.size);
        let mark = self.mark();
        let expr = index.index().ok_or(Stop::Bug(at))?;
        let span = expr.syntax().span();
        let back = self.value(Some(expr), span)?.num;
        self.release(mark);
        let folded = self.checked.constants().value_of(expr.syntax().id());
        if matches!(folded, Some(Folded::Settings | Folded::Parameters)) {
            self.step(0, span, Op::CheckIndex(back));
        }
        let of = match read.of {
            HistoryOf::Name(id) => ReadOf::Name(self.history_of(id, at)?),
            HistoryOf::Input(id) => self.input_read(id, at)?,
            HistoryOf::Bar(field) => ReadOf::Bar(field),
            HistoryOf::Computed => {
                self.note_keeper(at)?;
                ReadOf::Computed(read.now)
            }
        };
        let step = Op::Lasting(Lasting::Read(HistoryRead {
            of,
            offset: read.offset,
            size: read.size,
            back,
            to,
        }));
        self.step(prices::giving(read.size.values()), at, step);
        Ok(to)
    }

    /// Where the history of the name `id` is among the body's.
    fn history_of(&mut self, id: DeclarationId, at: Span) -> Lowered<usize> {
        if let Some(index) = self.body.history_at.get(&id) {
            return Ok(*index);
        }
        let history = History {
            now: *self.body.names.get(&id).ok_or(Stop::Bug(at))?,
            state: self.body.slots.get(&id).copied(),
        };
        let index = self.body.current.histories.len();
        self.body.current.histories.push(history);
        self.body.history_at.insert(id, index);
        Ok(index)
    }

    /// The history of the input `id`: a column's is the bar's, and any other value is the same on
    /// every bar, and empty before the first.
    fn input_read(&mut self, id: DeclarationId, at: Span) -> Lowered<ReadOf> {
        let index = *self.input_at.get(&id).ok_or(Stop::Bug(at))?;
        let input = self.inputs.get(index).ok_or(Stop::Bug(at))?;
        if matches!(input.kind, InputKind::Column { .. }) {
            return Ok(ReadOf::Column(index));
        }
        if let Some(known) = self.input_history_at.get(&id) {
            return Ok(ReadOf::Input(*known));
        }
        let now = self.input_value(id, at)?;
        let position = self.input_histories.len();
        self.input_histories.push(History { now, state: None });
        self.input_history_at.insert(id, position);
        Ok(ReadOf::Input(position))
    }
}
