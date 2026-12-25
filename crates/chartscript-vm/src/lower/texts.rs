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
use crate::registers::{PackedSize, Size};
use crate::texts::{Piece, Template};

impl<'a> Lowerer<'a> {
    /// Works out the values in `text`, which has a `{…}`, in the order they're written, and then prints it.
    pub(super) fn print(&mut self, text: Text<'a>) -> Lowered<()> {
        let at = text.syntax().span();
        let mut pieces = Vec::new();
        for part in text.parts() {
            pieces.push(match part {
                TextPart::Interpolation(interpolation) => self.piece(interpolation)?,
                TextPart::Chunk(_) | _ => Piece::Literal(part.value().ok_or(Stop::Bug(at))?),
            });
        }
        let template = Template { span: at, pieces };
        let size = template.size();
        let mark = self.mark();
        let values = self.fresh(size);
        let mut next = Size::default();
        for (part, piece) in text.parts().zip(&template.pieces) {
            if let TextPart::Interpolation(interpolation) = part {
                let goal = Goal::part(moved(values, next), piece.size());
                self.value_into(interpolation.expr(), interpolation.syntax().span(), goal)?;
            }
            next = next.plus(piece.size());
        }
        let print = Instruction::Print {
            template: u32::try_from(self.templates.len()).unwrap_or(u32::MAX),
            nums: values.num,
            words: values.word,
            size: PackedSize::of(size).ok_or(Stop::Bug(at))?,
        };
        self.emit(prices::printing(size.values()), at, print);
        self.release(mark);
        self.templates.push(template);
        Ok(())
    }

    /// How `interpolation` prints.
    fn piece(&mut self, interpolation: Interpolation<'a>) -> Lowered<Piece> {
        let bug = Stop::Bug(interpolation.syntax().span());
        let value = interpolation.expr().ok_or(bug)?;
        if interpolation.decimals().is_some() {
            let places = interpolation
                .places()
                .filter(|places| *places <= MAX_PLACES);
            return places.map(Piece::Decimals).ok_or(bug);
        }
        match self.type_of(value) {
            // A bare `na` too.
            None | Some(ValueType::Number) => Ok(Piece::Number),
            Some(ValueType::Bool) => Ok(Piece::Bool),
            Some(ty) => self.missing(Missing::Values(ty), value.syntax().span()),
        }
    }
}
