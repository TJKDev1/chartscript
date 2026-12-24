//! The lists that the code declares. Each copy of a declaration has a list of its own (ADR 0014, "Lists").

use chartscript_maths::whole_index;

use super::{Expander, Frame};
use crate::instruction::Instruction;
use crate::ir::ListStep;
use crate::program::Origin;

impl<'a> Expander<'a> {
    /// Expands the declaration `step`, whose capacity has been checked. `None` if that isn't a constant, which is a
    /// bug.
    pub(super) fn declare_list(
        &mut self,
        frame: &Frame<'a>,
        step: ListStep,
        origin: Origin,
    ) -> Option<()> {
        let capacity = whole_index(self.constants.value(self.num(frame, step.capacity).0)?)?;
        let made = Origin {
            span: step.made_at,
            ..origin
        };
        let list = self
            .storage
            .add_list(capacity, step.item, step.is_state, made)?;
        let place = usize::try_from(frame.first_list.checked_add(step.list)?).ok()?;
        if place >= self.lists.len() {
            // A body can declare a list in a branch that comes later than one that has been expanded.
            self.lists.resize(place.checked_add(1)?, u32::MAX);
        }
        *self.lists.get_mut(place)? = list;
        let to = self.word(frame, step.to);
        self.write(Instruction::DeclareList { to, list }, origin);
        // After the instruction, which leaves no colour in `to`.
        self.colors.declare_list(to.0, step.item.words);
        Some(())
    }

    /// Which of the program's lists is the list `list` of `frame`'s body.
    pub(super) fn list_of(&self, frame: &Frame<'a>, list: u32) -> Option<u32> {
        let place = usize::try_from(frame.first_list.checked_add(list)?).ok()?;
        self.lists.get(place).copied()
    }
}
