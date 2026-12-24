//! Calls of `value_when` (BUILTINS.md §9).

use chartscript_check::Type;
use chartscript_check::builtins::Builtin;
use chartscript_syntax::ast::{AstNode as _, CallSuffix};

use super::calls::Called;
use super::{Lowered, Lowerer, Stop};
use crate::ir::{Address, Op, ValueWhenStep};
use crate::prices;
use crate::registers::{Registers, Size};

impl<'a> Lowerer<'a> {
    /// The call `call` of `builtin`, which is `value_when`.
    pub(super) fn value_when_call(
        &mut self,
        builtin: &'static Builtin,
        call: &Called<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let ty = self
            .value_when_type(call.arguments)
            .ok_or(Stop::Bug(call.at))?;
        let size = self.size_of(ty, call.at)?;
        let to = self.hint_or_fresh(hint, size);
        let mark = self.mark();
        let places = self.arguments(call.arguments)?;
        self.run_value_when(builtin, (call, &places), (to, size))?;
        self.release(mark);
        Ok(to)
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

    /// Runs a call of `builtin`: `written` is the call, and where the value of each of its arguments is. What it
    /// gives, which has this `size`, goes to `to`. This is apart from the walk through the arguments, which goes
    /// deep and needs little stack (`calls::postfix`).
    fn run_value_when(
        &mut self,
        builtin: &'static Builtin,
        written: (&Called<'a>, &[Registers<Address>]),
        (to, size): (Registers<Address>, Size),
    ) -> Lowered<()> {
        let (Called { arguments, at, .. }, places) = written;
        let bug = Stop::Bug(*at);
        self.note_keeper(*at)?;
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
}
