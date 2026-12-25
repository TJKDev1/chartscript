//! Texts (LANGUAGE.md §4): those written out, and those with a `{…}`, whose characters a run works out.

use alloc::vec::Vec;

use chartscript_check::builtins::ValueType;
use chartscript_maths::MAX_PLACES;
use chartscript_syntax::ast::{AstNode as _, Interpolation, Text, TextPart};

use super::calls::moved;
use super::expressions::Goal;
use super::{Lowered, Lowerer, Stop, all_at};
use crate::instruction::Instruction;
use crate::ir::Address;
use crate::missing::Missing;
use crate::prices;
use crate::registers::{PackedSize, Registers, Size};
use crate::texts::{Piece, SharedText, Template};

impl<'a> Lowerer<'a> {
    /// Where the text `text` is.
    pub(super) fn text(
        &mut self,
        text: Text<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        match text.value() {
            Some(written) => Ok(self.constant_text(&written)),
            None => self.print(text, hint),
        }
    }

    /// The register of a text that the script writes out.
    pub(super) fn constant_text(&mut self, written: &str) -> Registers<Address> {
        all_at(self.globals.text(SharedText::new(written)).0)
    }

    /// Works out the values in `text`, which has a `{…}`, in the order they're written, and then prints it. Gives where
    /// the text is.
    pub(super) fn print(
        &mut self,
        text: Text<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let at = text.syntax().span();
        let mut pieces = Vec::new();
        for part in text.parts() {
            pieces.push(match part {
                TextPart::Interpolation(interpolation) => self.piece(interpolation)?,
                TextPart::Chunk(_) | _ => Piece::Literal(part.value().ok_or(Stop::Bug(at))?),
            });
        }
        let template = Template { pieces };
        let size = template.size();
        let result = self.hint_or_fresh(hint, Size::TEXT);
        let mark = self.mark();
        let mut values = self.fresh(size);
        if size.texts == 0 {
            // The text takes the place of the first text it prints, so without any it can go straight to its own.
            values.text = result.text;
        }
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
            from: values,
            size: PackedSize::of(size).ok_or(Stop::Bug(at))?,
        };
        self.emit(prices::printing(size.values()), at, print);
        self.templates.push(template);
        self.copy(result, values, Size::TEXT, at);
        self.release(mark);
        Ok(result)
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
            Some(ValueType::Text) => Ok(Piece::Text),
            Some(ty) => self.missing(Missing::Values(ty), value.syntax().span()),
        }
    }
}
