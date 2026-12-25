//! Calls, and the fields and indexes after a value.
//!
//! To add a built-in on numbers, give `UnaryOp` or `BinaryOp` a variant with its name, and `maths` a
//! line. One that a kernel works out goes in the table in
//! `crate::kernels`.

use alloc::boxed::Box;
use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Constancy, Param, Returns, ValueType};
use chartscript_check::{BuiltinParam, DeclarationId, Folded, Resolution, Type, TypeKind};
use chartscript_syntax::ast::{
    Arg, AstNode, CallSuffix, Expr, FieldSuffix, IndexSuffix, PostfixExpr, Suffix,
};
use chartscript_syntax::{Span, SyntaxToken};

use super::chain::{Chain, Link};
use super::effects::is_effect;
use super::expressions::Goal;
use super::history::{HistoryOf, Read};
use super::lists::{ChangeCall, ListRead};
use super::outputs::is_output;
use super::{Lowered, Lowerer, Stop, all_at};
use crate::instruction::{BinaryOp, Instruction, UnaryOp};
use crate::ir::{Address, Call, Op};
use crate::kernels::{KernelKind, size_of_value};
use crate::missing::Missing;
use crate::prices;
use crate::registers::{Num, Registers, Size, Word};
use crate::strategy::AccountField;

/// What a postfix expression starts with: a value, or the call of a name.
enum Start<'a> {
    Value(Expr<'a>),
    /// A field of `position`, which is read without the others.
    Account(AccountField),
    Call(Callee, Called<'a>),
    /// A call that changes a list. It's a statement of its own, and gives no value.
    Change(ChangeCall<'a>),
}

/// How a chain is worked out: what it starts with, and the chain.
///
/// [`Lowerer::postfix`] keeps it while the walk goes deeper, so it's in a box and takes no stack there.
struct Started<'a> {
    start: Start<'a>,
    /// How many suffixes come after the start.
    others: usize,
    chain: Chain<'a>,
}

/// Where the walk over the suffixes after a value is.
struct Walk<'a, 's> {
    /// The value so far, and what it is.
    place: Registers<Address>,
    shape: Shape<'a>,
    /// The name whose history an index reads, if it's one with nothing but fields after it.
    of: Option<HistoryOf>,
    /// Where the value is in what `of` names.
    offset: Size,
    left: &'s [Link<'a>],
}

/// A suffix that reads something, with the fields right after it.
enum SuffixRead<'a> {
    /// An item of a list, or its size.
    Item(ListRead<'a>),
    /// The history of a value, for an index at this place.
    History(Read, IndexSuffix<'a>, Span),
}

/// What a call calls.
enum Callee {
    /// A function the script declares.
    Function(DeclarationId),
    /// `record`
    Record,
    /// `list(capacity: n)`
    NewList(&'static Builtin),
    Maths(Maths),
    /// `fade(color, opacity)`
    Fade,
    /// `mix(a, b, share)`
    Mix,
    /// `tr()`
    TrueRange,
    /// `value_when(cond, src, occurrence)`
    ValueWhen(&'static Builtin),
    /// One that draws, such as `plot`.
    Output(&'static Builtin),
    /// One that a kernel works out, such as `ema`.
    Kernel(KernelKind, &'static Builtin),
    /// One that a `when` fires, such as `alert`.
    Effect(&'static Builtin),
    /// A built-in the compiler can't translate yet.
    Missing(&'static Builtin),
}

/// A call's arguments and where it is.
pub(super) struct Called<'a> {
    pub(super) arguments: CallSuffix<'a>,
    /// The name called.
    name: Span,
    /// The whole call.
    pub(super) at: Span,
}

/// What a value is, for the field after it.
#[derive(Clone, Copy)]
pub(super) enum Shape<'a> {
    Type(Type),
    /// A record that `record(…)` just made, which the checker keeps no type for on its own.
    Made(CallSuffix<'a>),
    /// A record that a built-in gives, with these fields in the order of BUILTINS.md.
    BuiltinRecord(&'static [(&'static str, ValueType)]),
    /// One value without fields, of this size.
    Scalar(Size),
}

/// Where a field is in its record.
struct FieldPlace<'a> {
    name: &'a str,
    ty: Type,
    offset: Size,
    size: Size,
}

/// A built-in the VM has instructions for.
#[derive(Clone, Copy)]
enum Maths {
    Unary(UnaryOp),
    /// One that works from the left over any number of arguments, as `min` does.
    Chain(BinaryOp),
    /// `round(x, digits: 0)`
    Round,
    /// `clamp(x, low, high)`
    Clamp,
    /// `pow(x, y)`
    Power,
}

impl<'a> Lowerer<'a> {
    /// A value and the calls, fields and indexes after it.
    ///
    /// Calls nest up to 256 deep through here, so what doesn't need an argument's value is worked
    /// out in functions of its own, whose stack is free again before the walk goes deeper.
    pub(super) fn postfix(
        &mut self,
        postfix: PostfixExpr<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let started = self.start(postfix)?;
        // Only the last value may use the hint. One that a field is read of is larger.
        let for_call = if started.others == 0 { hint } else { None };
        let found = match &started.start {
            Start::Value(base) => self.value(Some(*base), base.syntax().span()),
            Start::Account(field) => Ok(self.account_value(*field)),
            Start::Change(call) => self.change_list(call).map(|()| all_at(Address::Local(0))),
            Start::Call(callee, call) => match callee {
                Callee::Function(id) => self.function_call(*id, call, for_call),
                Callee::Record => self.record(call, for_call),
                Callee::NewList(builtin) => self.unnamed_list(builtin, call),
                Callee::Maths(function) => self.maths_call(*function, call, for_call),
                Callee::Fade | Callee::Mix => self.color_call(call, for_call),
                Callee::Kernel(kind, builtin) => self.kernel_call(*kind, builtin, call, for_call),
                Callee::ValueWhen(builtin) => self.value_when_call(builtin, call, for_call),
                Callee::TrueRange => Ok(self.true_range(call.at, for_call)),
                Callee::Output(_) | Callee::Effect(_) | Callee::Missing(_) => {
                    self.statement_call(callee, call)
                }
            },
        };
        let value = found?;
        self.suffixes(value, &started, hint)
    }

    /// The size of a value of `shape`, at `at`.
    pub(super) fn size_of_shape(&mut self, shape: Shape<'a>, at: Span) -> Lowered<Size> {
        match shape {
            Shape::Type(ty) => self.size_of(ty, at),
            Shape::Made(call) => self.size_made(call),
            Shape::BuiltinRecord(fields) => Ok(size_before(fields, None)),
            Shape::Scalar(size) => Ok(size),
        }
    }

    /// `tr()`, called at `at`.
    fn true_range(&mut self, at: Span, hint: Option<Registers<Address>>) -> Registers<Address> {
        let result = self.hint_or_fresh(hint, Size::NUM);
        let to = result.num;
        self.emit(prices::call(0), at, Instruction::TrueRange { to });
        result
    }

    /// A call that's a statement of its own, so it's never nested in another, or one that's missing. It gives
    /// no value, so nothing reads one there.
    fn statement_call(
        &mut self,
        callee: &Callee,
        call: &Called<'a>,
    ) -> Lowered<Registers<Address>> {
        match callee {
            Callee::Output(builtin) => self.output(builtin, call.arguments, call.at)?,
            Callee::Effect(builtin) => self.effect(builtin, call.arguments, call.at)?,
            Callee::Missing(builtin) => return self.missing_call(builtin, call),
            Callee::Function(_)
            | Callee::Record
            | Callee::NewList(_)
            | Callee::Maths(_)
            | Callee::Kernel(..)
            | Callee::TrueRange
            | Callee::ValueWhen(_)
            | Callee::Fade
            | Callee::Mix => return Err(Stop::Bug(call.at)),
        }
        Ok(all_at(Address::Local(0)))
    }

    /// What `postfix` starts with.
    fn start(&mut self, postfix: PostfixExpr<'a>) -> Lowered<Box<Started<'a>>> {
        let bug = Stop::Bug(postfix.syntax().span());
        let chain = Chain::of(postfix).ok_or(bug)?;
        let (start, own) = self.start_of(&chain, bug)?;
        Ok(Box::new(Started {
            start,
            others: chain.links.len().saturating_sub(own),
            chain,
        }))
    }

    /// What `chain` starts with, and how many of its suffixes belong to that.
    fn start_of(&mut self, chain: &Chain<'a>, bug: Stop) -> Lowered<(Start<'a>, usize)> {
        if let Some(call) = self.change_call(chain)? {
            return Ok((Start::Change(call), chain.links.len()));
        }
        let base = chain.base;
        if let Some(field) = self.position_field(chain) {
            return Ok((Start::Account(field), 1));
        }
        let Some(Link {
            suffix: Suffix::Call(arguments),
            span: at,
        }) = chain.links.first().copied()
        else {
            return Ok((Start::Value(base), 0));
        };
        let call = Called {
            arguments,
            name: base.syntax().span(),
            at,
        };
        let meaning = if let Expr::Name(called) = base {
            self.checked.meaning(called.syntax().id())
        } else {
            None
        };
        let callee = match meaning {
            Some(Resolution::Declared(id)) => Callee::Function(id),
            Some(Resolution::Builtin(builtin)) => callee_of(builtin),
            Some(Resolution::Unresolved | _) | None => return Err(bug),
        };
        Ok((Start::Call(callee, call), 1))
    }

    /// The field that `chain` reads of `position`, if it's `position.field`.
    fn position_field(&self, chain: &Chain<'a>) -> Option<AccountField> {
        let Some(Suffix::Field(field)) = chain.first() else {
            return None;
        };
        let is_position = self.written_name(chain.base) == Some("position");
        let name = field.name().filter(|_| is_position)?;
        AccountField::named(name.text())
    }

    /// What `start` gives.
    fn start_shape(&self, start: &Start<'a>) -> Shape<'a> {
        let types = self.checked.types();
        let of_type = |ty: Option<Type>| ty.map_or(Shape::Scalar(Size::NUM), Shape::Type);
        match start {
            Start::Value(base) => of_type(types.of_expression(base.syntax().id())),
            Start::Account(field) => Shape::Scalar(field.size()),
            Start::Change(_) => Shape::Scalar(Size::default()),
            Start::Call(Callee::Function(id), _) => of_type(types.of_declaration(*id)),
            Start::Call(Callee::Record, call) => Shape::Made(call.arguments),
            Start::Call(Callee::NewList(_), call) => {
                of_type(types.of_expression(call.arguments.syntax().id()))
            }
            Start::Call(Callee::Fade | Callee::Mix, _) => Shape::Scalar(Size::WORD),
            Start::Call(Callee::Kernel(kind, builtin), _) => kernel_shape(*kind, builtin),
            Start::Call(Callee::ValueWhen(_), call) => {
                of_type(self.value_when_type(call.arguments))
            }
            Start::Call(
                Callee::Maths(_)
                | Callee::TrueRange
                | Callee::Output(_)
                | Callee::Effect(_)
                | Callee::Missing(_),
                _,
            ) => Shape::Scalar(Size::NUM),
        }
    }

    /// What the suffixes after the start of `started` give after `value`, which the start gave. The last may use
    /// `hint` for its result.
    ///
    /// The places in lists and the indexes nest through here, so what each suffix means is worked out in a function of
    /// its own, and kept in boxes.
    fn suffixes(
        &mut self,
        value: Registers<Address>,
        started: &Started<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let Some(mut walk) = self.walk_from(value, started) else {
            return Ok(value);
        };
        while let Some(read) = self.next_read(&mut walk)? {
            let for_read = if walk.left.is_empty() { hint } else { None };
            walk.place = match read.as_ref() {
                SuffixRead::Item(item) => self.read_list(walk.place, item, for_read)?,
                SuffixRead::History(past, index, at) => self.read_history(past, *index, *at)?,
            };
        }
        Ok(walk.place)
    }

    /// The walk over the suffixes after the start of `started`, which gave `value`, if there are any.
    fn walk_from<'s>(
        &self,
        value: Registers<Address>,
        started: &'s Started<'a>,
    ) -> Option<Box<Walk<'a, 's>>> {
        let all = &started.chain.links;
        let first = all.len().saturating_sub(started.others);
        let left = all.get(first..).filter(|left| !left.is_empty())?;
        let of = match &started.start {
            Start::Value(base) => self.name_read(*base),
            Start::Account(field) => Some(HistoryOf::Account(*field)),
            Start::Call(..) | Start::Change(_) => None,
        };
        Some(Box::new(Walk {
            place: value,
            shape: self.start_shape(&started.start),
            of,
            offset: Size::default(),
            left,
        }))
    }

    /// Goes on with `walk` up to the next suffix that reads something. Gives that read, with `walk` at what comes after
    /// it, or `None` at the end.
    fn next_read(&mut self, walk: &mut Walk<'a, '_>) -> Lowered<Option<Box<SuffixRead<'a>>>> {
        while let Some((Link { suffix, span: at }, after)) = walk.left.split_first() {
            walk.left = after;
            let read = match suffix {
                Suffix::Field(_) if let Some(item) = self.item_of_shape(walk.shape) => {
                    let (found, rest) = self.parse_list_read((suffix, after), item, *at)?;
                    walk.left = rest;
                    walk.shape = found.shape;
                    SuffixRead::Item(found)
                }
                Suffix::Field(field) => {
                    let (by, shape) = self.field(walk.shape, *field)?;
                    walk.place = moved(walk.place, by);
                    walk.offset = walk.offset.plus(by);
                    walk.shape = shape;
                    continue;
                }
                Suffix::Index(index) => {
                    // `p[1].price` is `p.price[1]`, so only that field is read.
                    let (by, shape, rest) = self.fields(walk.shape, after)?;
                    walk.left = rest;
                    walk.shape = shape;
                    let past = Read {
                        of: walk.of.unwrap_or(HistoryOf::Computed),
                        now: moved(walk.place, by),
                        offset: walk.offset.plus(by),
                        size: self.size_of_shape(shape, *at)?,
                    };
                    SuffixRead::History(past, *index, *at)
                }
                // Only a list's methods are called after a `.`.
                Suffix::Call(_) | _ => return Err(Stop::Bug(*at)),
            };
            walk.of = None;
            walk.offset = Size::default();
            return Ok(Some(Box::new(read)));
        }
        Ok(None)
    }

    /// The type of the items of a value of `shape`, if it's a list.
    fn item_of_shape(&self, shape: Shape<'a>) -> Option<Type> {
        if let Shape::Type(ty) = shape {
            self.item_type(ty)
        } else {
            None
        }
    }

    /// Where the fields that `links` start with lead in a value of `shape`, what's there, and the links after them.
    pub(super) fn fields<'l>(
        &mut self,
        shape: Shape<'a>,
        links: &'l [Link<'a>],
    ) -> Lowered<(Size, Shape<'a>, &'l [Link<'a>])> {
        let (mut offset, mut found, mut left) = (Size::default(), shape, links);
        while let Some((
            Link {
                suffix: Suffix::Field(field),
                ..
            },
            after,
        )) = left.split_first()
        {
            let (by, field_shape) = self.field(found, *field)?;
            offset = offset.plus(by);
            found = field_shape;
            left = after;
        }
        Ok((offset, found, left))
    }

    /// The size of the record `call` makes.
    fn size_made(&mut self, call: CallSuffix<'a>) -> Lowered<Size> {
        Ok(size_of_all(&self.made_layout(call)?))
    }

    /// Where the field `field` is in a record of `shape`, and what it is. Reading it costs nothing.
    pub(super) fn field(
        &mut self,
        shape: Shape<'a>,
        field: FieldSuffix<'a>,
    ) -> Lowered<(Size, Shape<'a>)> {
        let span = field.syntax().span();
        let name = field.name().ok_or(Stop::Bug(span))?.text();
        let layout = match shape {
            Shape::Type(ty) => self.record_layout(ty, span)?,
            Shape::Made(call) => self.made_layout(call)?,
            Shape::BuiltinRecord(fields) => {
                let declared = fields.iter().find(|(known, _)| *known == name);
                let (_, ty) = declared.ok_or(Stop::Bug(span))?;
                return Ok((
                    size_before(fields, Some(name)),
                    Shape::Scalar(size_of_value(*ty)),
                ));
            }
            Shape::Scalar(_) => return Err(Stop::Bug(span)),
        };
        let place = layout.iter().find(|place| place.name == name);
        place
            .map(|found| (found.offset, Shape::Type(found.ty)))
            .ok_or(Stop::Bug(span))
    }

    /// Where each field of the record type `ty`, read at `at`, is.
    fn record_layout(&mut self, ty: Type, at: Span) -> Lowered<Vec<FieldPlace<'a>>> {
        let checked = self.checked;
        match checked.types().kind(ty) {
            TypeKind::Record(fields) => {
                self.layout(fields.iter().map(|field| (field.name(), field.ty())), at)
            }
            TypeKind::Value(_) | TypeKind::List(_) | TypeKind::Nothing | TypeKind::Unknown | _ => {
                Err(Stop::Bug(at))
            }
        }
    }

    /// Where each field that `record(…)` makes is: sorted by name, as a record's type has them.
    fn made_layout(&mut self, call: CallSuffix<'a>) -> Lowered<Vec<FieldPlace<'a>>> {
        let types = self.checked.types();
        let mut fields = Vec::new();
        for arg in call.args() {
            let field = arg.name().zip(arg.value()).and_then(|(name, value)| {
                Some((name.text(), types.of_expression(value.syntax().id())?))
            });
            fields.push(field.ok_or(Stop::Bug(arg.syntax().span()))?);
        }
        fields.sort_by_key(|(name, _)| *name);
        self.layout(fields.into_iter(), call.syntax().span())
    }

    /// Where each of `fields`, sorted by name, is: side by side in each file.
    fn layout(
        &mut self,
        fields: impl Iterator<Item = (&'a str, Type)>,
        at: Span,
    ) -> Lowered<Vec<FieldPlace<'a>>> {
        let mut places = Vec::new();
        let mut offset = Size::default();
        for (name, ty) in fields {
            let size = self.size_of(ty, at)?;
            places.push(FieldPlace {
                name,
                ty,
                offset,
                size,
            });
            offset = offset.plus(size);
        }
        Ok(places)
    }

    /// A call of a function the script declares.
    fn function_call(
        &mut self,
        id: DeclarationId,
        call: &Called<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let mark = self.mark();
        let args = self.arguments(call.arguments)?;
        let result = self.call_with(id, args, call.at, hint)?;
        // With a hint, the arguments are free after the call. Without one they lie below the
        // result, so they stay in use.
        if hint.is_some() {
            self.release(mark);
        }
        Ok(result)
    }

    /// Calls the function `id` with `args`, and says where the result is.
    fn call_with(
        &mut self,
        id: DeclarationId,
        args: Vec<Registers<Address>>,
        at: Span,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        if self.checked.placement().is_stateful(id) {
            self.note_keeper(at)?;
        }
        let returned = self.checked.types().of_declaration(id);
        let ty = returned.ok_or(Stop::Bug(at))?;
        let size = self.size_of(ty, at)?;
        // The result goes after the arguments, not over them: a body can write one field of it and
        // then read an argument, as in `record(a: p.b, b: p.a)`.
        let result = self.place_for(ty, size, hint, at)?;
        let step = Op::Call(Call {
            body: self.body_index(id),
            first_arg: self.body.current.args.len(),
            args: args.len(),
            result,
            in_use: self.mark(),
        });
        self.step(prices::call(count(&args)), at, step);
        self.body.current.args.extend(args);
        self.step(0, at, Op::Forget(result.num, size.nums));
        Ok(result)
    }

    /// The body of the function `id`, which is written later if this is its first call.
    fn body_index(&mut self, id: DeclarationId) -> usize {
        let functions = &mut self.functions;
        *self.body_of.entry(id).or_insert_with(|| {
            functions.push(id);
            functions.len()
        })
    }

    /// Works out each argument of `call`, in order. A loop and not an iterator chain, because each
    /// call nested in another's arguments takes this much more native stack.
    pub(super) fn arguments(&mut self, call: CallSuffix<'a>) -> Lowered<Vec<Registers<Address>>> {
        let mut args = Vec::new();
        for arg in call.args() {
            let value = self.value(arg.value(), arg.syntax().span())?;
            self.check_constant(arg, value);
            args.push(value);
        }
        Ok(args)
    }

    /// Where the value of `param` is: that of its argument among `arguments`, whose values are at `places`, or its
    /// default.
    pub(super) fn argument_of(
        &mut self,
        param: &Param,
        arguments: CallSuffix<'a>,
        places: &[Registers<Address>],
    ) -> Option<Registers<Address>> {
        let mut args = arguments.args().zip(places);
        match args.find(|(arg, _)| self.is_passed_to(*arg, param.name)) {
            Some((_, place)) => Some(*place),
            None => self.default_of(param).map(|(_, place)| place),
        }
    }

    /// Whether the argument `arg` of a built-in is for its parameter `name`.
    pub(super) fn is_passed_to(&self, arg: Arg<'a>, name: &str) -> bool {
        let passed = self.checked.types().parameter(arg.syntax().id());
        passed.is_some_and(|found| found.param.name == name)
    }

    /// The `values`, each of this size, side by side in each file. One alone stays where it is.
    pub(super) fn side_by_side(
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

    /// Has the argument `arg`, whose value is `value`, checked in each copy of the code if it's a
    /// constant of a built-in that depends on the settings or on a function's arguments. The
    /// checker has checked every other.
    pub(super) fn check_constant(&mut self, arg: Arg<'a>, value: Registers<Address>) {
        if let Some((found, span)) = self.checked_later(arg) {
            let check = Op::CheckConstant {
                value: value.num,
                builtin: found.builtin,
                param: found.param,
            };
            self.step(0, span, check);
        }
    }

    /// The parameter `arg` is passed to and where its value is written, if the value is a constant
    /// that only the compiler can check.
    fn checked_later(&self, arg: Arg<'a>) -> Option<(BuiltinParam, Span)> {
        let found = self.checked.types().parameter(arg.syntax().id())?;
        let counts = match found.param.constancy {
            Constancy::Length { .. }
            | Constancy::Offset
            | Constancy::Constant
            | Constancy::Share
            | Constancy::Opacity
            | Constancy::Place => true,
            Constancy::Varies | Constancy::LiteralOrInput | _ => false,
        };
        let value = arg.value()?.syntax();
        let folded = self.checked.constants().value_of(value.id())?;
        let depends = matches!(folded, Folded::Settings | Folded::Parameters);
        (counts && depends).then(|| (found, value.span()))
    }

    /// `record(name: value, …)`, whose fields go straight to their places in the record.
    fn record(
        &mut self,
        call: &Called<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let layout = self.made_layout(call.arguments)?;
        let result = self.hint_or_fresh(hint, size_of_all(&layout));
        let mark = self.mark();
        for arg in call.arguments.args() {
            let goal = field_goal(&layout, arg, result)?;
            self.value_into(arg.value(), arg.syntax().span(), goal)?;
            self.release(mark);
        }
        self.pay(self.record_price(call.arguments, &layout), call.at);
        // How far back an index reads isn't worked out from a record's field (ADR 0024).
        let size = size_of_all(&layout);
        self.step(0, call.at, Op::Forget(result.num, size.nums));
        Ok(result)
    }

    /// What `record(…)` costs: a call, and the copies of the records given to it (ADR 0023).
    fn record_price(&self, call: CallSuffix<'a>, layout: &[FieldPlace<'a>]) -> u32 {
        let types = self.checked.types();
        let is_record =
            |place: &&FieldPlace<'a>| matches!(types.kind(place.ty), TypeKind::Record(_));
        let copied = layout
            .iter()
            .filter(is_record)
            .map(|place| place.size.values());
        let args = u32::try_from(call.args().count()).unwrap_or(u32::MAX);
        prices::call(args).saturating_add(prices::copying(copied.sum()))
    }

    /// A call of a built-in of BUILTINS.md §5 that `chartscript-maths` has.
    fn maths_call(
        &mut self,
        function: Maths,
        call: &Called<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let result = self.hint_or_fresh(hint, Size::NUM);
        let mark = self.mark();
        let args = self.arguments(call.arguments)?;
        self.release(mark);
        self.maths_on(function, &args, call.at, result.num)?;
        Ok(result)
    }

    /// A call of `fade`, which has two arguments, or of `mix`, which has three.
    fn color_call(
        &mut self,
        call: &Called<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let result = self.hint_or_fresh(hint, Size::WORD);
        let mark = self.mark();
        let args = self.arguments(call.arguments)?;
        self.release(mark);
        let to = result.word;
        let instruction = match args.as_slice() {
            [x, opacity] => Instruction::Fade {
                to,
                x: x.word,
                opacity: opacity.num,
            },
            [a, b, share] => Instruction::Mix {
                to,
                a: a.word,
                b: b.word,
                share: share.num,
            },
            _ => return Err(Stop::Bug(call.at)),
        };
        self.emit(prices::call(count(&args)), call.at, instruction);
        Ok(result)
    }

    /// The instructions of `function` on `args`, which put its result in `to`. That's none of `args`,
    /// because it's written before the last of them is read.
    fn maths_on(
        &mut self,
        function: Maths,
        args: &[Registers<Address>],
        at: Span,
        to: Num<Address>,
    ) -> Lowered<()> {
        let units = if matches!(function, Maths::Power) {
            prices::call(count(args)).saturating_add(prices::POWER)
        } else {
            prices::call(count(args))
        };
        let mut nums = args.iter().map(|arg| arg.num);
        let x = nums.next().ok_or(Stop::Bug(at))?;
        // The operations after the first belong to the same call, which is paid for once.
        let operations: Vec<(BinaryOp, Num<Address>)> = match function {
            Maths::Unary(op) => {
                self.emit(units, at, Instruction::Unary { op, to, x });
                return Ok(());
            }
            Maths::Chain(op) => nums.map(|arg| (op, arg)).collect(),
            Maths::Power => nums.map(|arg| (BinaryOp::Power, arg)).collect(),
            Maths::Round => {
                let digits = nums.next().unwrap_or_else(|| self.constant_num(0.0).num);
                Vec::from([(BinaryOp::Round, digits)])
            }
            Maths::Clamp => [BinaryOp::Max, BinaryOp::Min]
                .into_iter()
                .zip(nums)
                .collect(),
        };
        let mut a = x;
        let mut price = units;
        for (op, b) in operations {
            self.emit(price, at, Instruction::Binary { op, to, a, b });
            a = to;
            price = 0;
        }
        Ok(())
    }

    /// A call of a built-in that's missing. Its constants are still checked with the settings and
    /// the arguments, so a script learns about a length out of range first.
    fn missing_call<T>(&mut self, builtin: &'static Builtin, call: &Called<'a>) -> Lowered<T> {
        for arg in call.arguments.args() {
            if self.checked_later(arg).is_some() {
                let value = self.value(arg.value(), arg.syntax().span())?;
                self.check_constant(arg, value);
            }
        }
        self.missing(Missing::Builtin(builtin), call.name)
    }
}

/// What a call of `builtin`, which the kernel `kind` works out, gives.
fn kernel_shape<'a>(kind: KernelKind, builtin: &'static Builtin) -> Shape<'a> {
    match builtin.signature.map(|signature| signature.returns) {
        Some(Returns::Record(fields)) => Shape::BuiltinRecord(fields),
        None
        | Some(
            Returns::Value(_)
            | Returns::Nothing
            | Returns::ListOfRecords(_)
            | Returns::SameAsArgument(_)
            | Returns::NewList
            | Returns::NewRecord
            | Returns::Item
            | _,
        ) => Shape::Scalar(kind.results()),
    }
}

/// The size of the fields of a record that come before the one called `end`, or of all of them. They're in the
/// order of their names.
fn size_before(fields: &[(&str, ValueType)], end: Option<&str>) -> Size {
    let before = fields
        .iter()
        .filter(|(name, _)| end.is_none_or(|end_name| *name < end_name));
    before.fold(Size::default(), |size, (_, ty)| {
        size.plus(size_of_value(*ty))
    })
}

/// The size of a record with the fields `layout`.
fn size_of_all(layout: &[FieldPlace<'_>]) -> Size {
    let sizes = layout.iter().map(|place| place.size);
    sizes.fold(Size::default(), Size::plus)
}

/// Where the value of the field `arg` goes in the record at `result`, whose fields are `layout`.
fn field_goal(
    layout: &[FieldPlace<'_>],
    arg: Arg<'_>,
    result: Registers<Address>,
) -> Lowered<Goal> {
    let name = arg.name().map(SyntaxToken::text);
    let index = name.and_then(|found| {
        let place = layout.binary_search_by_key(&found, |place| place.name);
        place.ok()
    });
    let place = index.and_then(|found| layout.get(found));
    place
        .map(|found| Goal::part(moved(result, found.offset), found.size))
        .ok_or_else(|| Stop::Bug(arg.syntax().span()))
}

/// How many arguments a call has.
pub(super) fn count(args: &[Registers<Address>]) -> u32 {
    u32::try_from(args.len()).unwrap_or(u32::MAX)
}

/// `at`, moved `by` registers in each file.
pub(super) const fn moved(at: Registers<Address>, by: Size) -> Registers<Address> {
    Registers {
        num: Num(at.num.0.after(by.nums)),
        word: Word(at.word.0.after(by.words)),
    }
}

/// What a call of `builtin` calls.
fn callee_of(builtin: &'static Builtin) -> Callee {
    match builtin.name {
        "record" => Callee::Record,
        "list" => Callee::NewList(builtin),
        "fade" => Callee::Fade,
        "mix" => Callee::Mix,
        "tr" => Callee::TrueRange,
        "value_when" => Callee::ValueWhen(builtin),
        name if is_output(name) => Callee::Output(builtin),
        name if is_effect(name) => Callee::Effect(builtin),
        name => {
            let kernel = KernelKind::named(name).map(|kind| Callee::Kernel(kind, builtin));
            let found = kernel.or_else(|| maths(name).map(Callee::Maths));
            found.unwrap_or(Callee::Missing(builtin))
        }
    }
}

/// The instructions of the built-in `name`, if the VM has them.
fn maths(name: &str) -> Option<Maths> {
    Some(match name {
        "abs" => Maths::Unary(UnaryOp::Abs),
        "floor" => Maths::Unary(UnaryOp::Floor),
        "ceil" => Maths::Unary(UnaryOp::Ceil),
        "sqrt" => Maths::Unary(UnaryOp::Sqrt),
        "log" => Maths::Unary(UnaryOp::Log),
        "exp" => Maths::Unary(UnaryOp::Exp),
        "pow" => Maths::Power,
        "min" => Maths::Chain(BinaryOp::Min),
        "max" => Maths::Chain(BinaryOp::Max),
        "round" => Maths::Round,
        "clamp" => Maths::Clamp,
        _ => return None,
    })
}
