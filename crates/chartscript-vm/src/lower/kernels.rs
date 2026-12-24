//! Calls of the built-ins that a kernel works out (ADR 0012).

use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Constancy, ParamType};
use chartscript_syntax::Span;
use chartscript_syntax::ast::AstNode as _;

use super::calls::{Called, moved};
use super::{Lowered, Lowerer, Stop};
use crate::ir::{Address, KernelStep, Op};
use crate::kernels::{KernelKind, MOST_LENGTHS, size_of_value};
use crate::prices;
use crate::registers::{Registers, Size};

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
            let given = arguments.args().zip(places).find(|(arg, _)| {
                let passed = self.checked.types().parameter(arg.syntax().id());
                passed.is_some_and(|found| found.param.name == param.name)
            });
            let place = match given {
                Some((_, place)) => *place,
                None => self.default_of(param).ok_or(bug)?.1,
            };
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

    /// The `values`, each of this size, side by side in each file. One alone stays where it is.
    fn side_by_side(
        &mut self,
        values: &[(Registers<Address>, Size)],
        size: Size,
        at: Span,
    ) -> Registers<Address> {
        if let [(alone, _)] = values {
            return *alone;
        }
        let place = self.fresh(size);
        let mut next = Size::default();
        for (value, value_size) in values {
            self.copy(moved(place, next), *value, *value_size, at);
            next = next.plus(*value_size);
        }
        place
    }
}
