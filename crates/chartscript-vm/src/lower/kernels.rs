//! Calls of the built-ins that a kernel works out (ADR 0012).

use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Constancy, ParamType};

use super::calls::Called;
use super::{Lowered, Lowerer, Stop};
use crate::ir::{Address, KernelStep, Op};
use crate::kernels::{KernelKind, MOST_LENGTHS, size_of_value};
use crate::prices;
use crate::registers::Registers;

impl<'a> Lowerer<'a> {
    /// The call `call` of `builtin`, which the kernel `kind` works out.
    pub(super) fn kernel_call(
        &mut self,
        kind: KernelKind,
        builtin: &'static Builtin,
        call: &Called<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let to = self.hint_or_fresh(hint, kind.results());
        let mark = self.mark();
        let places = self.arguments(call.arguments)?;
        self.run_kernel(kind, builtin, (call, &places), to)?;
        self.release(mark);
        Ok(to)
    }

    /// Runs the kernel `kind` of a call of `builtin`: `written` is the call, and where the value of each of its
    /// arguments is. This is apart from the walk through them, which goes deep and needs little stack
    /// (`calls::postfix`).
    fn run_kernel(
        &mut self,
        kind: KernelKind,
        builtin: &'static Builtin,
        written: (&Called<'a>, &[Registers<Address>]),
        to: Registers<Address>,
    ) -> Lowered<()> {
        let (Called { arguments, at, .. }, places) = written;
        let bug = Stop::Bug(*at);
        self.note_keeper(*at)?;
        let mut lengths = [None; MOST_LENGTHS];
        let mut free = lengths.iter_mut();
        let mut multiple = None;
        let mut values = Vec::new();
        for param in builtin.signature.ok_or(bug)?.params {
            let place = self.argument_of(param, *arguments, places).ok_or(bug)?;
            if matches!(param.constancy, Constancy::Length { .. }) {
                *free.next().ok_or(bug)? = Some(place.num);
            } else if param.constancy == Constancy::Constant {
                multiple = Some(place.num);
            } else {
                let ParamType::Value(ty) = param.ty else {
                    return Err(bug);
                };
                values.push((place, size_of_value(ty)));
            }
        }
        let step = KernelStep {
            kind,
            lengths,
            multiple,
            args: self.side_by_side(&values, kind.args(), *at),
            to,
        };
        let count = u32::try_from(places.len()).unwrap_or(u32::MAX);
        let index = self.kernel_steps.len();
        self.kernel_steps.push(step);
        self.step(prices::call(count), *at, Op::Kernel(index));
        Ok(())
    }
}
