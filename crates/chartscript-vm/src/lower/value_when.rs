//! Calls of `value_when` (BUILTINS.md §9).

use chartscript_check::Type;
use chartscript_check::builtins::Builtin;
use chartscript_syntax::ast::{AstNode as _, CallSuffix, Expr};

use super::calls::{Called, count};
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
        let bug = Stop::Bug(call.at);
        let ty = self.value_when_type(call.arguments).ok_or(bug)?;
        let src = self.value_when_src(call.arguments).ok_or(bug)?;
        let size = self.kept_size_of(ty, src.syntax().span())?;
        let to = self.hint_or_fresh(hint, size);
        let mark = self.mark();
        let places = self.arguments(call.arguments)?;
        self.run_value_when(builtin, (call, &places), (to, size))?;
        self.release(mark);
        Ok(to)
    }

    /// The type of the `src` among the `arguments` of a `value_when`, which is also that of the call.
    pub(super) fn value_when_type(&self, arguments: CallSuffix<'a>) -> Option<Type> {
        let src = self.value_when_src(arguments)?;
        self.checked.types().of_expression(src.syntax().id())
    }

    /// The `src` among the `arguments` of a `value_when`.
    fn value_when_src(&self, arguments: CallSuffix<'a>) -> Option<Expr<'a>> {
        let mut args = arguments.args();
        args.find(|arg| self.is_passed_to(*arg, "src"))?.value()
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
        let [cond_param, src_param, occurrence_param] = builtin.signature.ok_or(bug)?.params else {
            return Err(bug);
        };
        let mut place_of = |param| self.argument_of(param, *arguments, places).ok_or(bug);
        let values = [
            (place_of(cond_param)?, Size::WORD),
            (place_of(src_param)?, size),
        ];
        let occurrence = place_of(occurrence_param)?.num;
        let args = self.side_by_side(&values, size.plus(Size::WORD), *at);
        let units = prices::call(count(places)).saturating_add(prices::copying(size.values()));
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
