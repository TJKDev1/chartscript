//! Calls of the built-ins that a kernel works out (ADR 0012).

use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Constancy};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode as _, CallSuffix};

use super::calls::moved;
use super::{Lowered, Lowerer, Stop};
use crate::ir::{Address, KernelStep, Op};
use crate::kernels::{KernelKind, MOST_LENGTHS};
use crate::prices;
use crate::registers::{Registers, Size};

impl<'a> Lowerer<'a> {
    /// Runs the kernel of a call of `builtin` at `at`, once its arguments have been worked out: `call` has them
    /// as they're written, and where the value of each is. What it gives goes in `to`.
    pub(super) fn kernel(
        &mut self,
        (kind, builtin): (KernelKind, &'static Builtin),
        call: (CallSuffix<'a>, &[Registers<Address>]),
        to: Registers<Address>,
        at: Span,
    ) -> Lowered<()> {
        let bug = Stop::Bug(at);
        self.note_keeper(at)?;
        let (arguments, places) = call;
        let mut lengths = [None; MOST_LENGTHS];
        let mut free = lengths.iter_mut();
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
            } else {
                values.push(place);
            }
        }
        let step = KernelStep {
            kind,
            lengths,
            args: self.side_by_side(&values, kind.args(), at),
            to,
        };
        let count = u32::try_from(places.len()).unwrap_or(u32::MAX);
        self.step(prices::call(count), at, Op::Kernel(step));
        Ok(())
    }

    /// The numbers at `values`, which take `size` together, side by side. One alone stays where it is.
    fn side_by_side(
        &mut self,
        values: &[Registers<Address>],
        size: Size,
        at: Span,
    ) -> Registers<Address> {
        if let [alone] = values {
            return *alone;
        }
        let place = self.fresh(size);
        for (by, value) in (0..).zip(values) {
            let own = Size { nums: by, words: 0 };
            self.copy(moved(place, own), *value, Size::NUM, at);
        }
        place
    }
}
