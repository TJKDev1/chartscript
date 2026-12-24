//! What the expander has to know about colours that isn't in the instructions (ADR 0027): which registers
//! are a name that a statement assigns again, and where the branches of an `if` expression and the
//! `return`s of a function leave their values.

use alloc::collections::BTreeMap;

use chartscript_check::builtins::ValueType;
use chartscript_check::{DeclarationId, Type, TypeKind, Types};
use chartscript_syntax::Span;

use super::{Lowered, Lowerer};
use crate::ir::{Address, ColorStep, Op};
use crate::registers::{Registers, Size, Word};

/// The colours of the body being written.
#[derive(Debug, Default)]
pub(super) struct BodyColors {
    /// The names with colours that a statement assigns after their declaration.
    names: BTreeMap<DeclarationId, Places>,
    /// What the body returns, if that can hold a colour.
    result: Option<Places>,
}

/// Places in a body for the colours of a value: one for each of its words.
#[derive(Clone, Copy, Debug)]
pub(super) struct Places {
    place: u32,
    count: u32,
}

impl Lowerer<'_> {
    /// Says that the name `id` was just declared with its value at `variable`, if it holds colours and a
    /// statement assigns it. Any other name has the colours of its value, which the expander finds at its
    /// registers.
    pub(super) fn declare_colors(
        &mut self,
        id: DeclarationId,
        ty: Type,
        variable: Registers<Address>,
        at: Span,
    ) -> Lowered<()> {
        if !self.assigned.contains(&id) || !holds_color(self.checked.types(), ty) {
            return Ok(());
        }
        let count = self.size_of(ty, at)?.words;
        let places = self.new_places(count);
        self.body.colors.names.insert(id, places);
        let (place, name) = (places.place, variable.word);
        self.color_step(at, ColorStep::Name { place, name, count });
        Ok(())
    }

    /// Says that an assignment at `at` has just put a value in the registers of the name `id`.
    pub(super) fn assign_colors(&mut self, id: DeclarationId, at: Span) {
        let places = self.body.colors.names.get(&id).copied();
        let variable = self.body.names.get(&id).copied();
        if let Some((Places { place, count }, registers)) = places.zip(variable) {
            let name = registers.word;
            self.color_step(at, ColorStep::Assign { place, name, count });
        }
    }

    /// Notes that a `return` at `at` put a value of type `ty` where the body's result goes.
    pub(super) fn return_colors(&mut self, ty: Type, at: Span) -> Lowered<()> {
        if !holds_color(self.checked.types(), ty) {
            return Ok(());
        }
        let count = self.size_of(ty, at)?.words;
        let known = self.body.colors.result;
        // They're empty at the start of each copy of the body.
        let result = known.unwrap_or_else(|| self.new_places(count));
        self.body.colors.result = Some(result);
        self.add_choice(Some(result), Word(Address::Result(0)), at);
        Ok(())
    }

    /// Says at the end of the body that its result is what any of its `return`s gave.
    pub(super) fn end_returns(&mut self, at: Span) {
        let result = self.body.colors.result;
        self.end_choice(result, Word(Address::Result(0)), at);
    }

    /// Places for the colours that an `if` expression of type `ty` can give, empty.
    pub(super) fn new_choice(&mut self, ty: Type, size: Size, at: Span) -> Option<Places> {
        if !holds_color(self.checked.types(), ty) {
            return None;
        }
        let places = self.new_places(size.words);
        let Places { place, count } = places;
        // An unrolled loop can go through the expression more than once.
        self.color_step(at, ColorStep::Clear { place, count });
        Some(places)
    }

    /// Adds the colours that a branch left at `from` to `choice`.
    pub(super) fn add_choice(&mut self, choice: Option<Places>, from: Word<Address>, at: Span) {
        if let Some(Places { place, count }) = choice {
            self.color_step(at, ColorStep::Add { place, from, count });
        }
    }

    /// Says that what's at `to` is any of the values of `choice`.
    pub(super) fn end_choice(&mut self, choice: Option<Places>, to: Word<Address>, at: Span) {
        if let Some(Places { place, count }) = choice {
            self.color_step(at, ColorStep::Recall { to, place, count });
        }
    }

    fn color_step(&mut self, at: Span, step: ColorStep) {
        self.step(0, at, Op::Colors(step));
    }

    /// Takes `count` places that nothing else in the body uses.
    const fn new_places(&mut self, count: u32) -> Places {
        let place = self.body.current.color_places;
        self.body.current.color_places = place.saturating_add(count);
        Places { place, count }
    }
}

/// Whether a value of type `ty` is a colour, or a record with one in it.
fn holds_color(types: &Types, ty: Type) -> bool {
    match types.kind(ty) {
        TypeKind::Value(value) => value == ValueType::Color,
        TypeKind::Record(fields) => fields.iter().any(|field| holds_color(types, field.ty())),
        TypeKind::List(_) | TypeKind::Nothing | TypeKind::Unknown | _ => false,
    }
}
