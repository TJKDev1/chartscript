//! Reads of history, `x[n]` (LANGUAGE.md §5, ADR 0006).

use alloc::vec::Vec;

use chartscript_check::{DeclarationId, DeclarationKind, Folded, Resolution};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode, Expr, IndexSuffix};

use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop};
use crate::ir::{HistoryRead, InputKind, Lasting, Op, Place, ReadOf, Series};
use crate::prices;
use crate::program::BarField;
use crate::registers::{Registers, Size};

/// What a read of history reads, when it's a name and not a value worked out for the read.
#[derive(Clone, Copy, Debug)]
pub(super) enum Of {
    /// A `let`, a `state` or a parameter.
    Name(DeclarationId),
    Input(DeclarationId),
    Bar(BarField),
    /// Any other value, such as `(a + b)[1]`.
    Computed,
}

/// The value a read of history reads, as it is on this bar.
#[derive(Clone, Copy, Debug)]
pub(super) struct Read {
    pub(super) of: Of,
    pub(super) now: Registers<Place>,
    /// Where it starts in the value of the name, for a field.
    pub(super) offset: Size,
    pub(super) size: Size,
}

impl<'a> Lowerer<'a> {
    /// What a read of the history of `base`, or of a field of it, reads if it's a name.
    pub(super) fn name_read(&self, base: Expr<'a>) -> Option<Of> {
        let Expr::Name(name) = without_brackets(base)? else {
            return None;
        };
        match self.checked.meaning(name.syntax().id())? {
            Resolution::Declared(id) => {
                let declaration = self.checked.names().declaration(id)?;
                Some(if declaration.kind == DeclarationKind::Input {
                    Of::Input(id)
                } else {
                    Of::Name(id)
                })
            }
            Resolution::Builtin(builtin) => BarField::named(builtin.name).map(Of::Bar),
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
    ) -> Lowered<Registers<Place>> {
        let to = self.fresh(read.size);
        let used = self.body.used;
        let expr = index.index().ok_or(Stop::Unreadable(at))?;
        let span = expr.syntax().span();
        let back = self.value(Some(expr), span)?.num;
        self.body.used = used;
        let folded = self.checked.constants().value_of(expr.syntax().id());
        if matches!(folded, Some(Folded::Settings | Folded::Parameters)) {
            self.step(0, span, Op::CheckIndex(back));
        }
        let of = match read.of {
            Of::Name(id) => ReadOf::Name(self.series_of(id, read, at)?),
            Of::Input(id) => self.input_read(id, at)?,
            Of::Bar(field) => ReadOf::Bar(field),
            Of::Computed => ReadOf::Computed(read.now),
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

    /// The body's series of the name `id`, which `read` reads.
    fn series_of(&mut self, id: DeclarationId, read: &Read, at: Span) -> Lowered<usize> {
        let now = *self.body.names.get(&id).ok_or(Stop::Unreadable(at))?;
        let known = self.body.series_of.iter().position(|found| *found == id);
        let index = known.unwrap_or_else(|| {
            let state = self.body.states.iter().find(|state| state.variable == now);
            self.body.series_of.push(id);
            self.body.body.series.push(Series {
                now,
                nums: Vec::new(),
                words: Vec::new(),
                state: state.map(|found| found.slot),
            });
            self.body.body.series.len().saturating_sub(1)
        });
        let series = self.body.body.series.get_mut(index);
        note_read(series.ok_or(Stop::Unreadable(at))?, read);
        Ok(index)
    }

    /// The history of the input `id`: a column's is the bar's, and any other value is the same on
    /// every bar, and empty before the first.
    fn input_read(&mut self, id: DeclarationId, at: Span) -> Lowered<ReadOf> {
        let index = *self.input_at.get(&id).ok_or(Stop::Unreadable(at))?;
        let input = self.inputs.get(index).ok_or(Stop::Unreadable(at))?;
        if matches!(input.kind, InputKind::Column { .. }) {
            return Ok(ReadOf::Column(index));
        }
        let is_num = !matches!(input.kind, InputKind::Bool { .. });
        let known = self.series.iter().position(|(found, _)| *found == id);
        let now = self.input_value(id, at)?;
        let position = known.unwrap_or_else(|| {
            let series = Series {
                now,
                nums: if is_num { Vec::from([0]) } else { Vec::new() },
                words: if is_num { Vec::new() } else { Vec::from([0]) },
                state: None,
            };
            self.series.push((id, series));
            self.series.len().saturating_sub(1)
        });
        Ok(ReadOf::Input(position))
    }
}

/// Adds the values `read` reads to those `series` keeps.
fn note_read(series: &mut Series, read: &Read) {
    let end = read.offset.plus(read.size);
    for (kept, range) in [
        (&mut series.nums, read.offset.nums..end.nums),
        (&mut series.words, read.offset.words..end.words),
    ] {
        for register in range {
            if let Err(place) = kept.binary_search(&register) {
                kept.insert(place, register);
            }
        }
    }
}
