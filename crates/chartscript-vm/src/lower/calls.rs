//! Calls, and the fields and indexes after a value.

use alloc::string::String;
use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Constancy};
use chartscript_check::{DeclarationId, Folded, Resolution, Type, TypeKind};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode, CallSuffix, Expr, FieldSuffix, PostfixExpr, Suffix};

use super::expressions::Goal;
use super::history::{Of, Read};
use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop};
use crate::instruction::{BinaryOp, Instruction, UnaryOp};
use crate::ir::{Call, Op, Place};
use crate::missing::Missing;
use crate::prices;
use crate::registers::{Num, Registers, Size, Word};

/// What a postfix expression starts with: a value, or the call of a name.
enum Start<'a> {
    Value(Expr<'a>),
    Call(Callee, Called<'a>),
}

/// What a call calls.
enum Callee {
    /// A function the script declares.
    Function(DeclarationId),
    /// `record`
    Record,
    Maths(Maths),
    /// A built-in the compiler can't translate yet.
    Missing(&'static Builtin),
}

/// A call's arguments and where it is.
struct Called<'a> {
    arguments: CallSuffix<'a>,
    /// The name called.
    name: Span,
    /// The whole call.
    at: Span,
}

/// What a value is, for the field after it.
#[derive(Clone, Copy)]
enum Shape<'a> {
    Type(Type),
    /// A record that `record(…)` just made, which the checker keeps no type for on its own.
    Made(CallSuffix<'a>),
    /// A number or a word, which has no fields.
    Scalar,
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
}

impl<'a> Lowerer<'a> {
    /// A value and the calls, fields and indexes after it.
    ///
    /// Calls nest up to 256 deep through here, so what doesn't need an argument's value is worked
    /// out in functions of its own, whose stack is free again before the walk goes deeper.
    pub(super) fn postfix(
        &mut self,
        postfix: PostfixExpr<'a>,
        into: Option<Registers<Place>>,
    ) -> Lowered<Registers<Place>> {
        let (start, others) = self.start(postfix)?;
        // Only the last value goes to the target. One that a field is read of is larger.
        let target = if others == 0 { into } else { None };
        let found = match &start {
            Start::Value(base) => self.value(Some(*base), base.syntax().span()),
            Start::Call(Callee::Function(id), call) => self.function_call(*id, call, target),
            Start::Call(Callee::Record, call) => self.record(call, target),
            Start::Call(Callee::Maths(function), call) => self.maths_call(*function, call, target),
            Start::Call(Callee::Missing(builtin), call) => self.missing_call(builtin, call),
        };
        let value = found?;
        if others == 0 {
            return Ok(value);
        }
        self.suffixes(value, &start, postfix)
    }

    /// What `postfix` starts with, and how many suffixes come after that.
    fn start(&self, postfix: PostfixExpr<'a>) -> Lowered<(Start<'a>, usize)> {
        let span = postfix.syntax().span();
        let base = postfix.base().ok_or(Stop::Unreadable(span))?;
        let count = postfix.suffixes().count();
        let Some(Suffix::Call(arguments)) = postfix.suffixes().next() else {
            return Ok((Start::Value(base), count));
        };
        let name = base.syntax().span();
        let call = Called {
            arguments,
            name,
            at: Span::new(name.start, arguments.syntax().span().end),
        };
        let meaning = match without_brackets(base) {
            Some(Expr::Name(called)) => self.checked.meaning(called.syntax().id()),
            _ => None,
        };
        let callee = match meaning {
            Some(Resolution::Declared(id)) => Callee::Function(id),
            Some(Resolution::Builtin(builtin)) if builtin.name == "record" => Callee::Record,
            Some(Resolution::Builtin(builtin)) => {
                maths(builtin.name).map_or(Callee::Missing(builtin), Callee::Maths)
            }
            Some(Resolution::Unresolved | _) | None => return Err(Stop::Unreadable(span)),
        };
        Ok((Start::Call(callee, call), count.saturating_sub(1)))
    }

    /// What the suffixes of `postfix` give after `value`, which is what it starts with.
    fn suffixes(
        &mut self,
        value: Registers<Place>,
        start: &Start<'a>,
        postfix: PostfixExpr<'a>,
    ) -> Lowered<Registers<Place>> {
        let types = self.checked.types();
        let of_type = |ty: Option<Type>| ty.map_or(Shape::Scalar, Shape::Type);
        let (mut shape, done) = match start {
            Start::Value(base) => (of_type(types.of_expression(base.syntax().id())), 0),
            Start::Call(Callee::Function(id), _) => (of_type(types.of_declaration(*id)), 1),
            Start::Call(Callee::Record, call) => (Shape::Made(call.arguments), 1),
            Start::Call(Callee::Maths(_) | Callee::Missing(_), _) => (Shape::Scalar, 1),
        };
        let mut place = value;
        let mut of = match start {
            Start::Value(base) => self.name_read(*base),
            Start::Call(..) => None,
        };
        let mut offset = Size::default();
        let mut suffixes = postfix.suffixes().skip(done).peekable();
        while let Some(suffix) = suffixes.next() {
            match suffix {
                Suffix::Field(field) => {
                    let (by, ty) = self.field(shape, field)?;
                    place = moved(place, by);
                    offset = offset.plus(by);
                    shape = Shape::Type(ty);
                }
                Suffix::Index(index) => {
                    let at = Span::new(postfix.syntax().span().start, index.syntax().span().end);
                    // `p[1].price` is `p.price[1]`, so only that field is read.
                    while let Some(Suffix::Field(field)) = suffixes.peek().copied() {
                        suffixes.next();
                        let (by, ty) = self.field(shape, field)?;
                        place = moved(place, by);
                        offset = offset.plus(by);
                        shape = Shape::Type(ty);
                    }
                    let size = match shape {
                        Shape::Type(ty) => self.size_of(ty, at)?,
                        Shape::Made(call) => self.size_made(call)?,
                        Shape::Scalar => Size::NUM,
                    };
                    let read = Read {
                        of: of.unwrap_or(Of::Computed),
                        now: place,
                        offset,
                        size,
                    };
                    place = self.read_history(&read, index, at)?;
                    of = None;
                    offset = Size::default();
                }
                // Only a list's methods are called after a `.`: `xs.push(high)`.
                Suffix::Call(_) | _ => {
                    return self.missing(Missing::Lists, suffix.syntax().span());
                }
            }
        }
        Ok(place)
    }

    /// The size of the record `call` makes.
    fn size_made(&mut self, call: CallSuffix<'a>) -> Lowered<Size> {
        let at = call.syntax().span();
        let mut size = Size::default();
        for (_, ty) in self.made_fields(call)? {
            size = size.plus(self.size_of(ty, at)?);
        }
        Ok(size)
    }

    /// Where the field `field` is in a record of `shape`, and its type. Reading it costs nothing.
    fn field(&mut self, shape: Shape<'a>, field: FieldSuffix<'a>) -> Lowered<(Size, Type)> {
        let span = field.syntax().span();
        let name = field.name().ok_or(Stop::Unreadable(span))?.text();
        let types = self.checked.types();
        let fields: Vec<(String, Type)> = match shape {
            Shape::Type(ty) => match types.kind(ty) {
                TypeKind::Record(fields) => fields
                    .iter()
                    .map(|found| (String::from(found.name()), found.ty()))
                    .collect(),
                // The only thing after a list's `.` is a method.
                TypeKind::List(_) => return self.missing(Missing::Lists, span),
                TypeKind::Value(_) | TypeKind::Nothing | TypeKind::Unknown | _ => {
                    return Err(Stop::Unreadable(span));
                }
            },
            Shape::Made(call) => self.made_fields(call)?,
            Shape::Scalar => return Err(Stop::Unreadable(span)),
        };
        let mut offset = Size::default();
        for (found, ty) in fields {
            if found == name {
                return Ok((offset, ty));
            }
            offset = offset.plus(self.size_of(ty, span)?);
        }
        Err(Stop::Unreadable(span))
    }

    /// The names and types of the fields `record(…)` makes, sorted by name as a record's type has
    /// them.
    fn made_fields(&self, call: CallSuffix<'a>) -> Lowered<Vec<(String, Type)>> {
        let types = self.checked.types();
        let mut fields = Vec::new();
        for arg in call.args() {
            let field = arg
                .name()
                .zip(arg.value())
                .and_then(|(name, value)| {
                    let ty = types.of_expression(value.syntax().id())?;
                    Some((String::from(name.text()), ty))
                })
                .ok_or(Stop::Unreadable(arg.syntax().span()))?;
            fields.push(field);
        }
        fields.sort_by(|(a, _), (b, _)| a.cmp(b));
        Ok(fields)
    }

    /// A call of a function the script declares.
    fn function_call(
        &mut self,
        id: DeclarationId,
        call: &Called<'a>,
        into: Option<Registers<Place>>,
    ) -> Lowered<Registers<Place>> {
        let used = self.body.used;
        let args = self.arguments(call.arguments)?;
        let returned = self.checked.types().of_declaration(id);
        let size = self.size_of(returned.ok_or(Stop::Unreadable(call.at))?, call.at)?;
        // The result comes after the arguments, because the function may still read them after a
        // `return` in a branch has written it.
        let result = self.target_or_fresh(into, size);
        let step = Op::Call(Call {
            body: self.body_index(id),
            first_arg: self.body.body.args.len(),
            args: args.len(),
            result,
        });
        self.step(prices::call(count(&args)), call.at, step);
        self.body.body.args.extend(args);
        self.step(0, call.at, Op::Forget(result.num, size.nums));
        if into.is_some() {
            self.body.used = used;
        }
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
    fn arguments(&mut self, call: CallSuffix<'a>) -> Lowered<Vec<Registers<Place>>> {
        let mut args = Vec::new();
        for arg in call.args() {
            let value = self.value(arg.value(), arg.syntax().span())?;
            args.push(value);
        }
        Ok(args)
    }

    /// `record(name: value, …)`, whose fields go straight to their places in the record.
    fn record(
        &mut self,
        call: &Called<'a>,
        into: Option<Registers<Place>>,
    ) -> Lowered<Registers<Place>> {
        let at = call.at;
        let fields = self.made_fields(call.arguments)?;
        let mut offsets = Vec::new();
        let mut size = Size::default();
        for (name, ty) in fields {
            let field_size = self.size_of(ty, at)?;
            offsets.push((name, size, field_size));
            size = size.plus(field_size);
        }
        let result = self.target_or_fresh(into, size);
        let used = self.body.used;
        let mut args = 0_u32;
        let mut copied = 0_u32;
        for arg in call.arguments.args() {
            let span = arg.syntax().span();
            let name = arg.name().ok_or(Stop::Unreadable(span))?.text();
            let place = offsets
                .binary_search_by(|(field, _, _)| field.as_str().cmp(name))
                .ok()
                .and_then(|index| offsets.get(index))
                .ok_or(Stop::Unreadable(span))?;
            let (offset, field_size) = (place.1, place.2);
            let goal = Goal::part(moved(result, offset), field_size);
            self.value_into(arg.value(), span, goal)?;
            self.body.used = used;
            args = args.saturating_add(1);
            if self.is_record(arg.value()) {
                copied = copied.saturating_add(field_size.values());
            }
        }
        let units = prices::call(args).saturating_add(prices::copying(copied));
        self.pay(units, at);
        Ok(result)
    }

    fn is_record(&self, value: Option<Expr<'a>>) -> bool {
        let types = self.checked.types();
        value
            .and_then(|expr| types.of_expression(expr.syntax().id()))
            .is_some_and(|ty| matches!(types.kind(ty), TypeKind::Record(_)))
    }

    /// A call of a built-in of BUILTINS.md §5 that `chartscript-maths` has.
    fn maths_call(
        &mut self,
        function: Maths,
        call: &Called<'a>,
        into: Option<Registers<Place>>,
    ) -> Lowered<Registers<Place>> {
        let result = self.target_or_fresh(into, Size::NUM);
        let used = self.body.used;
        let args = self.arguments(call.arguments)?;
        self.body.used = used;
        self.maths_on(function, &args, call.at, result.num)?;
        Ok(result)
    }

    /// The instructions of `function` on `args`, which put its result in `to`.
    fn maths_on(
        &mut self,
        function: Maths,
        args: &[Registers<Place>],
        at: Span,
        to: Num<Place>,
    ) -> Lowered<()> {
        let units = prices::call(count(args));
        let mut nums = args.iter().map(|arg| arg.num);
        let x = nums.next().ok_or(Stop::Unreadable(at))?;
        // Each step after the first belongs to the same call, which is paid for once.
        let steps: Vec<(BinaryOp, Num<Place>)> = match function {
            Maths::Unary(op) => {
                self.emit(units, at, Instruction::Unary { op, to, x });
                return Ok(());
            }
            Maths::Chain(op) => nums.map(|arg| (op, arg)).collect(),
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
        for (op, b) in steps {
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
            let Some((found, value)) = self
                .checked
                .types()
                .parameter(arg.syntax().id())
                .zip(arg.value())
            else {
                continue;
            };
            let counted = match found.param.constancy {
                Constancy::Length { .. }
                | Constancy::Offset
                | Constancy::Constant
                | Constancy::Place => true,
                Constancy::Varies | Constancy::LiteralOrInput | _ => false,
            };
            let folded = self.checked.constants().value_of(value.syntax().id());
            if counted && matches!(folded, Some(Folded::Settings | Folded::Parameters)) {
                let span = value.syntax().span();
                let checked = Op::CheckConstant {
                    value: self.value(Some(value), span)?.num,
                    builtin: found.builtin,
                    param: found.param,
                };
                self.step(0, span, checked);
            }
        }
        self.missing(Missing::Builtin(builtin), call.name)
    }
}

/// How many arguments a call has.
fn count(args: &[Registers<Place>]) -> u32 {
    u32::try_from(args.len()).unwrap_or(u32::MAX)
}

/// `at`, moved `by` registers in each file.
const fn moved(at: Registers<Place>, by: Size) -> Registers<Place> {
    Registers {
        num: Num(at.num.0.after(by.nums)),
        word: Word(at.word.0.after(by.words)),
    }
}

/// The instructions of the built-in `name`, if the VM has them.
fn maths(name: &str) -> Option<Maths> {
    Some(match name {
        "abs" => Maths::Unary(UnaryOp::Abs),
        "floor" => Maths::Unary(UnaryOp::Floor),
        "ceil" => Maths::Unary(UnaryOp::Ceil),
        "sqrt" => Maths::Unary(UnaryOp::Sqrt),
        "min" => Maths::Chain(BinaryOp::Min),
        "max" => Maths::Chain(BinaryOp::Max),
        "round" => Maths::Round,
        "clamp" => Maths::Clamp,
        _ => return None,
    })
}
