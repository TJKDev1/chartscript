//! Calls, and the fields and indexes after a value.

use alloc::string::String;
use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Constancy};
use chartscript_check::{DeclarationId, Folded, Resolution, Type, TypeKind};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode, CallSuffix, Expr, FieldSuffix, PostfixExpr, Suffix};

use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop};
use crate::instruction::{BinaryOp, Instruction, UnaryOp};
use crate::ir::{Call, Op, Place};
use crate::missing::Missing;
use crate::prices;
use crate::registers::{Num, Registers, Size, Word};

/// A value that a suffix may follow: where it is, and what tells its fields.
struct Valued<'a> {
    at: Registers<Place>,
    shape: Shape<'a>,
}

/// What a value is, for the field after it.
enum Shape<'a> {
    Type(Type),
    /// A record that `record(…)` just made, which the checker keeps no type for on its own.
    Made(CallSuffix<'a>),
    /// A number or a word, which has no fields.
    Scalar,
}

/// A built-in the VM has instructions for.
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
    pub(super) fn postfix(
        &mut self,
        postfix: PostfixExpr<'a>,
        into: Option<Registers<Place>>,
    ) -> Lowered<Registers<Place>> {
        let span = postfix.syntax().span();
        let base = postfix.base().ok_or(Stop::Unreadable(span))?;
        let mut suffixes = postfix.suffixes().peekable();
        let first_call = match suffixes.peek() {
            Some(Suffix::Call(call)) => Some(*call),
            _ => None,
        };
        // Only the last suffix's value goes `into` the target. Another could be larger.
        let last = postfix.suffixes().count();
        let mut done = 0_usize;
        let mut value = match first_call {
            Some(call) => {
                suffixes.next();
                done = 1;
                self.call(base, call, into.filter(|_| last == 1))?
            }
            None => {
                let ty = self.checked.types().of_expression(base.syntax().id());
                Valued {
                    at: self.value(Some(base), span)?,
                    shape: ty.map_or(Shape::Scalar, Shape::Type),
                }
            }
        };
        for suffix in suffixes {
            done = done.saturating_add(1);
            let at = suffix.syntax().span();
            value = match suffix {
                Suffix::Field(field) => self.field(&value, field)?,
                Suffix::Index(_) => return self.missing(Missing::History, at),
                // Only a list's methods are called after a `.`: `xs.push(high)`.
                Suffix::Call(_) | _ => return self.missing(Missing::Lists, at),
            };
        }
        Ok(value.at)
    }

    /// The field `field` of `value`, which costs nothing: it's where the record is.
    fn field(&mut self, value: &Valued<'a>, field: FieldSuffix<'a>) -> Lowered<Valued<'a>> {
        let span = field.syntax().span();
        let name = field.name().ok_or(Stop::Unreadable(span))?.text();
        let types = self.checked.types();
        let fields: Vec<(String, Type)> = match value.shape {
            Shape::Type(ty) => match types.kind(ty) {
                TypeKind::Record(fields) => fields
                    .iter()
                    .map(|found| (String::from(found.name()), found.ty()))
                    .collect(),
                // The only thing after a list's `.` is a method.
                TypeKind::List(_) => return self.missing(Missing::Lists, span),
                _ => return Err(Stop::Unreadable(span)),
            },
            Shape::Made(call) => self.made_fields(call)?,
            Shape::Scalar => return Err(Stop::Unreadable(span)),
        };
        let mut offset = Size::default();
        for (found, ty) in fields {
            if found == name {
                return Ok(Valued {
                    at: moved(value.at, offset),
                    shape: Shape::Type(ty),
                });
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

    /// `callee(…)`.
    fn call(
        &mut self,
        callee: Expr<'a>,
        call: CallSuffix<'a>,
        into: Option<Registers<Place>>,
    ) -> Lowered<Valued<'a>> {
        let name_span = callee.syntax().span();
        let at = Span::new(name_span.start, call.syntax().span().end);
        let meaning = match without_brackets(callee) {
            Some(Expr::Name(name)) => self.checked.meaning(name.syntax().id()),
            _ => None,
        };
        match meaning {
            Some(Resolution::Declared(id)) => self.function_call(id, call, at, into),
            Some(Resolution::Builtin(builtin)) if builtin.name == "record" => {
                self.record(call, at, into)
            }
            Some(Resolution::Builtin(builtin)) => {
                let result = match maths(builtin.name) {
                    Some(function) => self.maths_call(&function, call, at, into)?,
                    None => self.missing_call(builtin, call, name_span)?,
                };
                Ok(Valued {
                    at: result,
                    shape: Shape::Scalar,
                })
            }
            Some(Resolution::Unresolved | _) | None => Err(Stop::Unreadable(at)),
        }
    }

    /// A call of a function the script declares.
    fn function_call(
        &mut self,
        id: DeclarationId,
        call: CallSuffix<'a>,
        at: Span,
        into: Option<Registers<Place>>,
    ) -> Lowered<Valued<'a>> {
        let ty = self.checked.types().of_declaration(id);
        let returned = ty.ok_or(Stop::Unreadable(at))?;
        let used = self.body.used;
        let args = self.arguments(call)?;
        let size = self.size_of(returned, at)?;
        // The result may take the registers of the arguments' values only if nothing reads them
        // after it's written, which a `return` in a loop doesn't promise. So it comes after them.
        let result = self.into_or_fresh(into, size);
        let body = self.body_index(id);
        let first_arg = self.body.body.args.len();
        self.step(
            prices::call(count(&args)),
            at,
            Op::Call(Call {
                body,
                first_arg,
                args: args.len(),
                result,
            }),
        );
        self.body.body.args.extend(args);
        if into.is_some() {
            self.body.used = used;
        }
        Ok(Valued {
            at: result,
            shape: Shape::Type(returned),
        })
    }

    /// The body of the function `id`, which is written later if this is its first call.
    fn body_index(&mut self, id: DeclarationId) -> usize {
        let functions = &mut self.functions;
        *self.body_of.entry(id).or_insert_with(|| {
            functions.push(id);
            functions.len()
        })
    }

    /// Works out each argument of `call`, in order.
    fn arguments(&mut self, call: CallSuffix<'a>) -> Lowered<Vec<Registers<Place>>> {
        call.args()
            .map(|arg| self.value(arg.value(), arg.syntax().span()))
            .collect()
    }

    /// `record(name: value, …)`, whose fields go straight to their places in the record.
    fn record(
        &mut self,
        call: CallSuffix<'a>,
        at: Span,
        into: Option<Registers<Place>>,
    ) -> Lowered<Valued<'a>> {
        let fields = self.made_fields(call)?;
        let mut offsets = Vec::new();
        let mut size = Size::default();
        for (name, ty) in fields {
            let field_size = self.size_of(ty, at)?;
            offsets.push((name, size, field_size));
            size = size.plus(field_size);
        }
        let result = self.into_or_fresh(into, size);
        let used = self.body.used;
        let mut args = 0_u32;
        let mut copied = 0_u32;
        for arg in call.args() {
            let span = arg.syntax().span();
            let name = arg.name().ok_or(Stop::Unreadable(span))?.text();
            let place = offsets
                .binary_search_by(|(field, _, _)| field.as_str().cmp(name))
                .ok()
                .and_then(|index| offsets.get(index))
                .ok_or(Stop::Unreadable(span))?;
            let (offset, field_size) = (place.1, place.2);
            self.value_into(arg.value(), span, moved(result, offset), field_size)?;
            self.body.used = used;
            args = args.saturating_add(1);
            if self.is_record(arg.value()) {
                copied = copied.saturating_add(field_size.values());
            }
        }
        let units = prices::call(args).saturating_add(prices::copying(copied));
        self.pay(units, at);
        Ok(Valued {
            at: result,
            shape: Shape::Made(call),
        })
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
        function: &Maths,
        call: CallSuffix<'a>,
        at: Span,
        into: Option<Registers<Place>>,
    ) -> Lowered<Registers<Place>> {
        let result = self.into_or_fresh(into, Size::NUM);
        let to = result.num;
        let used = self.body.used;
        let args = self.arguments(call)?;
        self.body.used = used;
        let units = prices::call(count(&args));
        let mut nums = args.iter().map(|arg| arg.num);
        let x = nums.next().ok_or(Stop::Unreadable(at))?;
        // Each step after the first belongs to the same call, which is paid for once.
        let steps: Vec<(BinaryOp, Num<Place>)> = match function {
            Maths::Unary(op) => {
                self.emit(units, at, Instruction::Unary { op: *op, to, x });
                return Ok(result);
            }
            Maths::Chain(op) => nums.map(|arg| (*op, arg)).collect(),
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
        Ok(result)
    }

    /// A call of a built-in that's missing. Its constants are still checked with the settings and
    /// the arguments, so a script learns about a length out of range first.
    fn missing_call<T>(
        &mut self,
        builtin: &'static Builtin,
        call: CallSuffix<'a>,
        at: Span,
    ) -> Lowered<T> {
        for arg in call.args() {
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
        self.missing(Missing::Builtin(builtin), at)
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
