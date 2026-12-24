//! Calls of the built-ins that keep something from bar to bar: those that a kernel works out, and `value_when`
//! (ADR 0012).

use alloc::vec::Vec;

use chartscript_check::Type;
use chartscript_check::builtins::{Builtin, Constancy, Param, ParamType};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode as _, CallSuffix};

use super::calls::{Called, Callee, moved};
use super::{Lowered, Lowerer, Stop};
use crate::ir::{Address, KernelStep, Op, ValueWhenStep};
use crate::kernels::{KernelKind, MOST_LENGTHS, size_of_value};
use crate::prices;
use crate::registers::{Registers, Size};

impl<'a> Lowerer<'a> {
    /// The call `call` of `callee`, a built-in that keeps something from bar to bar.
    pub(super) fn keeping_call(
        &mut self,
        callee: &Callee,
        call: &Called<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let size = self.size_given(callee, call)?;
        let to = self.hint_or_fresh(hint, size);
        let mark = self.mark();
        let places = self.arguments(call.arguments)?;
        self.run_keeping(callee, (call, &places), (to, size))?;
        self.release(mark);
        Ok(to)
    }

    /// The size of what the call `call` of `callee` gives.
    fn size_given(&mut self, callee: &Callee, call: &Called<'a>) -> Lowered<Size> {
        if let Callee::Kernel(kind, _) = callee {
            return Ok(kind.results());
        }
        let ty = self.value_when_type(call.arguments);
        self.size_of(ty.ok_or(Stop::Bug(call.at))?, call.at)
    }

    /// Runs a call of `callee`: `written` is the call, and where the value of each of its arguments is. What it
    /// gives, which has this `size`, goes to `to`. This is apart from the walk through the arguments, which goes
    /// deep and needs little stack (`calls::postfix`).
    fn run_keeping(
        &mut self,
        callee: &Callee,
        written: (&Called<'a>, &[Registers<Address>]),
        (to, size): (Registers<Address>, Size),
    ) -> Lowered<()> {
        self.note_keeper(written.0.at)?;
        match callee {
            Callee::Kernel(kind, builtin) => self.run_kernel(*kind, builtin, written, to),
            Callee::ValueWhen(builtin) => self.run_value_when(builtin, written, (to, size)),
            Callee::Function(_)
            | Callee::Record
            | Callee::Maths(_)
            | Callee::TrueRange
            | Callee::Fade
            | Callee::Mix
            | Callee::Output(_)
            | Callee::Effect(_)
            | Callee::Missing(_) => Err(Stop::Bug(written.0.at)),
        }
    }

    /// Runs the kernel `kind` of a call of `builtin`: `written` is the call, and where the value of each of its
    /// arguments is.
    fn run_kernel(
        &mut self,
        kind: KernelKind,
        builtin: &'static Builtin,
        written: (&Called<'a>, &[Registers<Address>]),
        to: Registers<Address>,
    ) -> Lowered<()> {
        let (Called { arguments, at, .. }, places) = written;
        let bug = Stop::Bug(*at);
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

    /// The type of the `src` among the `arguments` of a `value_when`, which is also that of the call.
    pub(super) fn value_when_type(&self, arguments: CallSuffix<'a>) -> Option<Type> {
        let types = self.checked.types();
        let mut args = arguments.args();
        let src = args.find(|arg| {
            let passed = types.parameter(arg.syntax().id());
            passed.is_some_and(|found| found.param.name == "src")
        });
        types.of_expression(src?.value()?.syntax().id())
    }

    /// Runs a call of `value_when`, as [`run_kernel`](Self::run_kernel) does a kernel's. It puts what it gives,
    /// which has this `size`, at `to`.
    fn run_value_when(
        &mut self,
        builtin: &'static Builtin,
        written: (&Called<'a>, &[Registers<Address>]),
        (to, size): (Registers<Address>, Size),
    ) -> Lowered<()> {
        let (Called { arguments, at, .. }, places) = written;
        let bug = Stop::Bug(*at);
        let [cond, src, back] = builtin.signature.ok_or(bug)?.params else {
            return Err(bug);
        };
        let mut place_of = |param| self.argument_of(param, *arguments, places).ok_or(bug);
        let values = [(place_of(cond)?, Size::WORD), (place_of(src)?, size)];
        let occurrence = place_of(back)?.num;
        let args = self.side_by_side(&values, size.plus(Size::WORD), *at);
        let count = u32::try_from(places.len()).unwrap_or(u32::MAX);
        let units = prices::call(count).saturating_add(prices::copying(size.values()));
        let index = self.value_when_steps.len();
        self.value_when_steps.push(ValueWhenStep {
            size,
            occurrence,
            args,
            to,
        });
        self.step(units, *at, Op::ValueWhen(index));
        Ok(())
    }

    /// Where the value of `param` is: that of its argument among `arguments`, whose values are at `places`, or its
    /// default.
    fn argument_of(
        &mut self,
        param: &Param,
        arguments: CallSuffix<'a>,
        places: &[Registers<Address>],
    ) -> Option<Registers<Address>> {
        let given = arguments.args().zip(places).find(|(arg, _)| {
            let passed = self.checked.types().parameter(arg.syntax().id());
            passed.is_some_and(|found| found.param.name == param.name)
        });
        match given {
            Some((_, place)) => Some(*place),
            None => self.default_of(param).map(|(_, place)| place),
        }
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
