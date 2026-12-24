//! Texts with a `{…}`, whose characters a run works out (LANGUAGE.md §4).

use alloc::vec::Vec;

use chartscript_check::builtins::ValueType;
use chartscript_maths::MAX_PLACES;
use chartscript_syntax::ast::{AstNode as _, Interpolation, Text, TextPart};

use super::calls::moved;
use super::expressions::Goal;
use super::{Lowered, Lowerer, Stop};
use crate::instruction::Instruction;
use crate::missing::Missing;
use crate::prices;
use crate::registers::Size;
use crate::texts::{Piece, Template};

impl<'a> Lowerer<'a> {
    /// Works out the values in `text`, which has a `{…}`, in the order they're written, and then prints it.
    pub(super) fn print(&mut self, text: Text<'a>) -> Lowered<()> {
        let at = text.syntax().span();
        let mut printed = Vec::new();
        let mut pieces = Vec::new();
        for part in text.parts() {
            let piece = if let TextPart::Interpolation(interpolation) = part {
                let piece = self.piece(interpolation)?;
                printed.push((interpolation, piece.size()));
                piece
            } else {
                Piece::Literal(part.value().ok_or(Stop::Bug(at))?)
            };
            pieces.push(piece);
        }
        let template = Template { span: at, pieces };
        let size = template.size();
        let mark = self.mark();
        let values = self.fresh(size);
        let mut next = Size::default();
        for (interpolation, value_size) in &printed {
            let goal = Goal::part(moved(values, next), *value_size);
            self.value_into(interpolation.expr(), interpolation.syntax().span(), goal)?;
            next = next.plus(*value_size);
        }
        let print = Instruction::Print {
            text: u32::try_from(self.texts.len()).unwrap_or(u32::MAX),
            nums: values.num,
            words: values.word,
            size,
        };
        self.emit(prices::printing(size.values()), at, print);
        self.release(mark);
        self.texts.push(template);
        Ok(())
    }

    /// How `interpolation` prints.
    fn piece(&mut self, interpolation: Interpolation<'a>) -> Lowered<Piece> {
        let bug = Stop::Bug(interpolation.syntax().span());
        let value = interpolation.expr().ok_or(bug)?;
        if let Some(decimals) = interpolation.decimals() {
            let digits = decimals.text().strip_prefix(':').ok_or(bug)?;
            let places = digits.parse().map_err(|_error| bug)?;
            return if places <= MAX_PLACES {
                Ok(Piece::Decimals(places))
            } else {
                Err(bug)
            };
        }
        match self.type_of(value) {
            // A bare `na` too.
            None | Some(ValueType::Number) => Ok(Piece::Number),
            Some(ValueType::Bool) => Ok(Piece::Bool),
            Some(ty) => self.missing(Missing::Values(ty), value.syntax().span()),
        }
    }
}
