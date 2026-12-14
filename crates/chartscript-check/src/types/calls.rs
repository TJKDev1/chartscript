//! Calls, fields and methods: `x.f(1)[2]` and the arguments of a call (LANGUAGE.md §7,
//! BUILTINS.md §1).

use alloc::string::String;
use alloc::vec::Vec;

use chartscript_syntax::ast::{Arg, AstNode, CallSuffix, Expr, FieldSuffix, PostfixExpr, Suffix};
use chartscript_syntax::{Span, SyntaxToken};

use super::checker::{Checker, Expect, RISK_ALLOWED, Typed, span_of};
use super::expressions::Operand;
use super::table::{PendingField, Slot, TypeTable};
use super::{Field, Type};
use crate::builtins::{Builtin, BuiltinKind, ParamType, Passing, Returns, Signature, ValueType};
use crate::errors::TypeError;
use crate::names::suggest::closest;

/// The function a call is to, as the checker matches arguments to it.
pub(super) struct Callee<'s> {
    name: String,
    params: Vec<CalleeParam<'s>>,
    repeats_last: bool,
}

struct CalleeParam<'s> {
    name: &'s str,
    passing: Passing,
    takes: Takes,
}

/// What a parameter takes.
#[derive(Clone, Copy)]
enum Takes {
    Builtin(ParamType),
    Type(Type),
}

impl<'s> Callee<'s> {
    pub(super) fn builtin(name: &str, signature: &'static Signature) -> Self {
        Callee {
            name: String::from(name),
            params: signature
                .params
                .iter()
                .map(|param| CalleeParam {
                    name: param.name,
                    passing: param.passing,
                    takes: Takes::Builtin(param.ty),
                })
                .collect(),
            repeats_last: signature.repeats_last,
        }
    }

    fn declared(name: &str, params: &[(&'s str, Type)]) -> Self {
        Callee {
            name: String::from(name),
            params: params
                .iter()
                .map(|(param, ty)| CalleeParam {
                    name: param,
                    passing: Passing::InOrder,
                    takes: Takes::Type(*ty),
                })
                .collect(),
            repeats_last: false,
        }
    }
}

impl<'a> Checker<'a> {
    /// The value of a postfix expression. `statement` says it's a call on its own line, where a
    /// call may give no value.
    pub(super) fn postfix(&mut self, postfix: PostfixExpr<'a>, statement: bool) -> Typed {
        let base = postfix.base();
        let mut operand = match base {
            Some(Expr::Name(name)) => {
                let operand = self.name(name, Expect::default());
                if let Operand::Value(typed) = operand {
                    self.record_type(name.syntax().id(), typed.ty);
                }
                operand
            }
            other => Operand::Value(self.expr(other, Expect::default())),
        };
        let start = span_of(base).start;
        let suffixes: Vec<Suffix<'a>> = postfix.suffixes().collect();
        let mut callee = None;
        for (place, suffix) in suffixes.iter().enumerate() {
            let next_is_call =
                matches!(suffixes.get(place.saturating_add(1)), Some(Suffix::Call(_)));
            let span = Span::new(start, suffix.syntax().span().end);
            operand = match *suffix {
                Suffix::Field(field) => self.field(operand, field, next_is_call),
                Suffix::Index(history) => self.index(operand, history.index(), span),
                Suffix::Call(call) => {
                    let before = place.checked_sub(1).and_then(|at| suffixes.get(at));
                    callee = callee_name(operand, base, before);
                    Operand::Value(self.call(operand, call, span))
                }
                _ => Operand::unknown(),
            };
        }
        let typed = self.value_of(operand, postfix.syntax().span());
        let ends_in_call = matches!(suffixes.last(), Some(Suffix::Call(_)));
        if matches!(self.table.slot(typed.ty), Slot::Nothing) && !(statement && ends_in_call) {
            let name = callee.unwrap_or_default();
            self.type_error(postfix.syntax().span(), TypeError::NoValue { name });
            return Typed::unknown();
        }
        typed
    }

    /// `.name` after `operand`: a record's field, a list's method, or a library's function.
    fn field(&mut self, operand: Operand, field: FieldSuffix<'a>, next_is_call: bool) -> Operand {
        let Some(name) = field.name() else {
            return Operand::unknown();
        };
        if let Operand::Library | Operand::LibraryFunction = operand {
            return Operand::LibraryFunction;
        }
        let value = self.value_of(operand, field.syntax().span());
        let ty = value.ty;
        let list_method = crate::builtins::builtin(name.text(), self.version)
            .filter(|found| found.kind == BuiltinKind::Method);
        match (self.table.slot(ty).clone(), list_method) {
            (Slot::Unknown, _) => Operand::unknown(),
            (Slot::Record(fields), _) => self.record_field(&fields, name),
            (Slot::List(_), Some(method)) if next_is_call => Operand::Method { list: ty, method },
            (Slot::List(_), Some(_)) => {
                self.type_error(name.span(), TypeError::MethodNotCalled);
                Operand::unknown()
            }
            (Slot::List(_), None) => {
                let suggestion = list_method_for(name.text());
                self.type_error(name.span(), TypeError::NoMethod { suggestion });
                Operand::unknown()
            }
            (Slot::Var { .. }, Some(method)) if next_is_call => {
                self.item_of(ty);
                Operand::Method { list: ty, method }
            }
            (Slot::Var { .. }, _) => {
                let result = self.table.var(false);
                let pending = PendingField {
                    name: String::from(name.text()),
                    result,
                    span: name.span(),
                };
                self.table.expect_field(ty, pending);
                Operand::Value(Typed::of(result))
            }
            (_, Some(_)) if next_is_call => {
                let found = self.table.describe(ty);
                self.type_error(name.span(), TypeError::NotAList { found });
                Operand::unknown()
            }
            (_, _) => {
                let error = TypeError::NoField {
                    field: String::from(name.text()),
                    found: self.table.describe(ty),
                    suggestion: None,
                };
                self.type_error(name.span(), error);
                Operand::unknown()
            }
        }
    }

    fn record_field(&mut self, fields: &[Field], name: SyntaxToken<'a>) -> Operand {
        if let Some(field) = fields.iter().find(|field| field.name == name.text()) {
            return Operand::Value(Typed::of(field.ty));
        }
        let names = fields.iter().map(|field| field.name.as_str());
        let suggestion = closest(name.text(), names).map(String::from);
        let error = TypeError::NoField {
            field: String::from(name.text()),
            found: self.table.describe_fields(fields),
            suggestion,
        };
        self.type_error(name.span(), error);
        Operand::unknown()
    }

    /// `operand[index]`: history, of the same type (LANGUAGE.md §5).
    fn index(&mut self, operand: Operand, index: Option<Expr<'a>>, span: Span) -> Operand {
        let value = self.value_of(operand, span);
        let typed = self.expr(index, Expect::default());
        if !self.accepts(typed.ty, ValueType::Number) {
            let found = self.table.describe(typed.ty);
            self.type_error(span_of(index), TypeError::Index { found });
        }
        Operand::Value(Typed::of(value.ty))
    }

    /// A call of `operand` with the arguments of `call`, which spans `span` with its callee.
    fn call(&mut self, operand: Operand, call: CallSuffix<'a>, span: Span) -> Typed {
        let args: Vec<Arg<'a>> = call.args().collect();
        match operand {
            Operand::Builtin(builtin) => self.builtin_call(builtin, args, span),
            Operand::Function(id) => {
                let Some(function) = self.functions.get(&id).cloned() else {
                    self.unchecked_arguments(&args);
                    return Typed::unknown();
                };
                let name = self
                    .names
                    .declaration(id)
                    .map_or("", |declaration| declaration.name.text(self.tree.source()));
                let callee = Callee::declared(name, &function.params);
                self.arguments(&callee, args, None);
                Typed::of(function.result)
            }
            Operand::Method { list, method } => {
                let item = self.item_of(list);
                match method.signature {
                    Some(signature) => {
                        let callee = Callee::builtin(method.name, signature_ref(method));
                        self.arguments(&callee, args, item);
                        if signature.returns == Returns::Item {
                            Typed::of(item.unwrap_or(TypeTable::unknown()))
                        } else {
                            Typed::of(self.returned(signature.returns))
                        }
                    }
                    None => Typed::unknown(),
                }
            }
            Operand::Value(typed) => {
                if !self.table.is_unknown(typed.ty) {
                    let found = self.table.describe(typed.ty);
                    self.type_error(span, TypeError::NotCallable { found });
                }
                self.unchecked_arguments(&args);
                Typed::unknown()
            }
            Operand::Library | Operand::LibraryFunction => {
                self.unchecked_arguments(&args);
                Typed::unknown()
            }
        }
    }

    /// Checks the values of arguments to a function whose parameters aren't known.
    fn unchecked_arguments(&mut self, args: &[Arg<'a>]) {
        for arg in args {
            self.expr(arg.value(), Expect::default());
        }
    }

    fn builtin_call(&mut self, builtin: &'static Builtin, args: Vec<Arg<'a>>, span: Span) -> Typed {
        let Some(signature) = builtin.signature else {
            self.unchecked_arguments(&args);
            return Typed::unknown();
        };
        if signature.returns == Returns::NewRecord {
            return self.record_call(&args, span);
        }
        let callee = Callee::builtin(builtin.name, signature_ref(builtin));
        let given = self.arguments(&callee, args, None);
        let ty = if let Returns::SameAs(index) = signature.returns {
            given
                .get(index)
                .copied()
                .flatten()
                .unwrap_or(TypeTable::unknown())
        } else {
            self.returned(signature.returns)
        };
        Typed::of(ty)
    }

    /// `record(name: value, …)`: a record of the named arguments (ADR 0007).
    fn record_call(&mut self, args: &[Arg<'a>], span: Span) -> Typed {
        let mut fields: Vec<Field> = Vec::new();
        let mut complete = !args.is_empty();
        for arg in args {
            let typed = self.expr(arg.value(), Expect::default());
            let Some(name) = arg.name() else {
                complete = false;
                continue;
            };
            if fields.iter().any(|field| field.name == name.text()) {
                self.type_error(name.span(), TypeError::NamedTwice);
            } else if self.item_is_list(typed.ty) {
                let value = span_of(arg.value());
                self.type_error(value, TypeError::ListInside { record: true });
            } else {
                fields.push(Field {
                    name: String::from(name.text()),
                    ty: typed.ty,
                });
            }
        }
        if !complete {
            self.type_error(span, TypeError::RecordFields);
            return Typed::unknown();
        }
        let record = self.table.record(fields);
        if self.table.field_count(record).is_none() {
            self.type_error(span, TypeError::RecordTooLarge);
            return Typed::unknown();
        }
        self.records.push((record, span));
        Typed::of(record)
    }

    /// Matches `args` to `callee`'s parameters and checks each value, giving the type of the
    /// value each parameter got. A value in order goes to the next parameter passed in order, or
    /// to the last again for `min(a, b, …)`, and a named one to the parameter of its name. `item`
    /// is the type of the items of the list a method is called on.
    pub(super) fn arguments(
        &mut self,
        callee: &Callee<'_>,
        args: Vec<Arg<'a>>,
        item: Option<Type>,
    ) -> Vec<Option<Type>> {
        let mut given: Vec<Option<Type>> =
            core::iter::repeat_n(None, callee.params.len()).collect();
        let mut in_order = callee
            .params
            .iter()
            .enumerate()
            .filter(|(_, param)| param.passing == Passing::InOrder)
            .map(|(index, _)| index);
        let mut last_in_order = None;
        for arg in args {
            let value = arg.value();
            let param = match arg.name() {
                Some(name) => callee
                    .params
                    .iter()
                    .position(|param| param.name == name.text()),
                None => match in_order.next() {
                    Some(index) => {
                        last_in_order = Some(index);
                        Some(index)
                    }
                    None => last_in_order.filter(|_| callee.repeats_last),
                },
            };
            let Some(index) = param else {
                self.expr(value, RISK_ALLOWED);
                continue;
            };
            let typed = self.argument(callee, index, value, item);
            if let Some(slot) = given.get_mut(index) {
                *slot = Some(typed.ty);
            }
        }
        given
    }

    /// Checks the value of an argument against its parameter.
    fn argument(
        &mut self,
        callee: &Callee<'_>,
        index: usize,
        value: Option<Expr<'a>>,
        item: Option<Type>,
    ) -> Typed {
        let Some(param) = callee.params.get(index) else {
            return self.expr(value, Expect::default());
        };
        let expect = match param.takes {
            Takes::Builtin(ParamType::Value(ty)) => Expect {
                ty: Some(TypeTable::value(ty)),
                risk: false,
            },
            Takes::Builtin(ParamType::OneOf(types)) => Expect {
                ty: None,
                risk: types.contains(&ValueType::Risk),
            },
            Takes::Builtin(ParamType::Item) => Expect {
                ty: item,
                risk: false,
            },
            Takes::Type(ty) => Expect {
                ty: Some(ty),
                risk: false,
            },
            Takes::Builtin(ParamType::Any) => Expect::default(),
        };
        let typed = self.expr(value, expect);
        let parameter = match param.passing {
            Passing::InOrder => String::from(param.name),
            Passing::ByName | Passing::Default(_) => alloc::format!("{}:", param.name),
        };
        let span = span_of(value);
        let wanted = match param.takes {
            Takes::Builtin(ParamType::OneOf(allowed)) => self.one_of(typed.ty, allowed),
            Takes::Builtin(ParamType::Item) => {
                return self.list_item(typed, item, span);
            }
            Takes::Builtin(ParamType::Value(ty)) => self.mismatch(TypeTable::value(ty), typed.ty),
            Takes::Type(ty) => self.mismatch(ty, typed.ty),
            Takes::Builtin(ParamType::Any) => None,
        };
        if let Some(expected) = wanted {
            let found = self.table.describe(typed.ty);
            let function = callee.name.clone();
            let error = TypeError::Argument {
                function,
                parameter,
                expected,
                found,
            };
            self.type_error(span, error);
        }
        typed
    }

    /// What a parameter that takes `expected` wanted, if `found` isn't it.
    fn mismatch(&mut self, expected: Type, found: Type) -> Option<crate::errors::TypeName> {
        let wanted = self.table.describe(expected);
        self.table.unify(expected, found).err().map(|_| wanted)
    }

    /// What a parameter that takes any of `types` wanted, if `found` is none of them.
    fn one_of(
        &mut self,
        found: Type,
        types: &'static [ValueType],
    ) -> Option<crate::errors::TypeName> {
        if self.table.is_var(found)
            && let Some(first) = types.first()
            && self.table.unify(found, TypeTable::value(*first)).is_err()
        {
            return Some(crate::errors::TypeName::OneOf(types));
        }
        let fits = self.table.is_unknown(found)
            || self
                .value_type(found)
                .is_some_and(|value| types.contains(&value));
        (!fits).then_some(crate::errors::TypeName::OneOf(types))
    }

    /// Checks an item given to `push` or `set` is of the list's type.
    fn list_item(&mut self, typed: Typed, items: Option<Type>, span: Span) -> Typed {
        if self.item_is_list(typed.ty) {
            self.type_error(span, TypeError::ListInside { record: false });
            return typed;
        }
        let Some(item) = items else {
            return typed;
        };
        let holds = self.table.describe(item);
        if let Err(mismatch) = self.table.unify(item, typed.ty)
            && !self.too_large(mismatch, span)
        {
            let error = TypeError::ListItem {
                holds,
                found: self.table.describe(typed.ty),
            };
            self.type_error(span, error);
        }
        typed
    }
}

/// The name of what a call calls, for an error about the value it gives: a method's, the field's
/// after `.`, or the name the expression starts with.
fn callee_name(
    operand: Operand,
    base: Option<Expr<'_>>,
    before: Option<&Suffix<'_>>,
) -> Option<String> {
    if let Operand::Method { method, .. } = operand {
        return Some(String::from(method.name));
    }
    if let Some(Suffix::Field(field)) = before {
        return field.name().map(|name| String::from(name.text()));
    }
    let Some(Expr::Name(name)) = base else {
        return None;
    };
    name.name().map(|token| String::from(token.text()))
}

/// The signature of a built-in, which every function and method has.
fn signature_ref(builtin: &'static Builtin) -> &'static Signature {
    const NONE: Signature = Signature {
        params: &[],
        repeats_last: false,
        returns: Returns::Nothing,
    };
    builtin.signature.as_ref().unwrap_or(&NONE)
}

/// The list method Pine's name `name` stands for, or one a few letters away.
fn list_method_for(name: &str) -> Option<&'static str> {
    match name {
        "get" => Some("at"),
        "length" | "len" | "count" => Some("size"),
        "unshift" | "append" | "add" => Some("push"),
        _ => closest(
            name,
            ["push", "at", "set", "remove", "size", "clear"].into_iter(),
        ),
    }
}
