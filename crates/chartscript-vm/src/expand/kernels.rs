//! The calls of built-ins that a kernel works out. Each copy of a call has a kernel of its own (ADR 0014,
//! "Memory").

use chartscript_maths::whole_index;

use super::{Expander, Frame};
use crate::instruction::Instruction;
use crate::kernels::{KernelCall, MOST_LENGTHS};
use crate::program::Origin;
use crate::registers::Textless;

impl<'a> Expander<'a> {
    /// Expands the call `index` of the script's `kernel_steps`, whose lengths have been checked. `None` if one of
    /// them, or its `multiple`, isn't a constant, which is a bug.
    pub(super) fn kernel(&mut self, frame: &Frame<'a>, index: usize, origin: Origin) -> Option<()> {
        let step = self.script.kernel_steps.get(index)?;
        let mut lengths = [0; MOST_LENGTHS];
        for (length, register) in lengths.iter_mut().zip(step.lengths) {
            if let Some(found) = register {
                let value = self.constants.value(self.num(frame, found).0)?;
                *length = whole_index(value)?;
            }
        }
        let multiple = match step.multiple {
            Some(found) => Some(self.constants.value(self.num(frame, found).0)?),
            None => None,
        };
        let call = KernelCall {
            kind: step.kind,
            lengths,
            multiple,
        };
        self.pay_extra(call.extra_units(), origin);
        self.storage.note_window(call.window_bytes(), origin);
        let run = Instruction::Kernel {
            kind: step.kind,
            kernel: u32::try_from(self.kernels.len()).ok()?,
            to: Textless::of(self.registers_of(frame, step.to), step.kind.results())?,
            args: Textless::of(self.registers_of(frame, step.args), step.kind.args())?,
        };
        self.kernels.push(call);
        self.write(run, origin);
        Some(())
    }

    /// Pays `units` for the operation at `origin` that don't count towards the script's operations, because
    /// they aren't known before the settings are, or don't make the program larger (ADR 0023).
    fn pay_extra(&mut self, units: u32, origin: Origin) {
        if units > 0 {
            self.writer.charge(units, origin);
        }
    }
}
