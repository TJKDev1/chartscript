//! The calls of `value_when`. Each copy of a call has rings of its own (ADR 0014, "Memory").

use chartscript_maths::whole_index;

use super::{Expander, Frame};
use crate::instruction::Instruction;
use crate::program::Origin;
use crate::registers::Textless;
use crate::value_when::ValueWhenCall;

impl<'a> Expander<'a> {
    /// Expands the call `index` of the script's `value_when_steps`, whose `occurrence` has been checked. `None` if that
    /// isn't a constant, which is a bug.
    pub(super) fn value_when(
        &mut self,
        frame: &Frame<'a>,
        index: usize,
        origin: Origin,
    ) -> Option<()> {
        let step = self.script.value_when_steps.get(index)?;
        let value = self.constants.value(self.num(frame, step.occurrence).0)?;
        let occurrence = whole_index(value)?;
        let (nums, words) =
            self.storage
                .add_value_when(step.size, ValueWhenCall::kept(occurrence), origin);
        let run = Instruction::ValueWhen {
            call: u32::try_from(self.value_whens.len()).ok()?,
            nums: u8::try_from(step.size.nums).ok()?,
            words: u8::try_from(step.size.words).ok()?,
            to: Textless::of(self.registers_of(frame, step.to), step.size)?,
            args: Textless::of(self.registers_of(frame, step.args), step.size)?,
        };
        self.value_whens.push(ValueWhenCall {
            occurrence,
            nums,
            words,
        });
        self.write(run, origin);
        Some(())
    }
}
