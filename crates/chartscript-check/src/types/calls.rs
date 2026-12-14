//! Calls, fields and methods: `x.f(1)[2]` and the arguments of a call (LANGUAGE.md §7,
//! BUILTINS.md §1).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_syntax::ast::{Arg, AstNode, CallSuffix, Expr, FieldSuffix, PostfixExpr, Suffix};
use chartscript_syntax::{Span, SyntaxKind, SyntaxToken};

use super::checker::{Checker, Expect, Place, RISK_ALLOWED, Typed, span_of};
use super::expressions::Operand;
use super::table::{MAX_FIELDS, PendingField, Slot, TypeTable};
use super::{Field, Type};
use crate::builtins::{
    BUILTINS, Builtin, BuiltinKind, ParamType, Passing, Returns, Signature, ValueType, builtin,
};
use crate::errors::{TypeError, TypeName};
use crate::names::suggest::closest;

/// The function a call is to, as the checker matches arguments to it. A function the script
/// declares has one, which all its calls share.
pub(super) struct Callee<'s> {
    name: String,
    params: Vec<CalleeParam<'s>>,
    /// Each parameter's place, by its name.
    places: BTreeMap<&'s str, usize>,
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
        let params = signature
            .params
            .iter()
            .map(|param| CalleeParam {
                name: param.name,
                passing: param.passing,
                takes: Takes::Builtin(param.ty),
            })
            .collect();
        Self::new(name, params, signature.repeats_last)
    }

    pub(super) fn declared(name: &str, written: &[(&'s str, Type)]) -> Self {
        let params = written
            .iter()
            .map(|(param, ty)| CalleeParam {
                name: param,
                passing: Passing::InOrder,
                takes: Takes::Type(*ty),
            })
            .collect();
        Self::new(name, params, false)
    }

    fn new(name: &str, params: Vec<CalleeParam<'s>>, repeats_last: bool) -> Self {
        let mut places = BTreeMap::new();
        for (index, param) in params.iter().enumerate() {
            places.entry(param.name).or_insert(index);
        }
        Callee {
            name: String::from(name),
            params,
            places,
            repeats_last,
        }
    }
}

/// The type and the span of the value each parameter of a call got, by the parameter's place.
/// A call names a few of a function's parameters, so it holds only those.
pub(super) type Given = BTreeMap<usize, (Type, Span)>;

impl<'a> Checker<'a> {
    /// The value of a postfix expression, as a call on its own line or as a value. Only on its
    /// own line may a call give no value.
    pub(super) fn postfix(&mut self, postfix: PostfixExpr<'a>, place: Place) -> Typed {
        let base = postfix.base();
        let mut operand = match base {
            Some(Expr::Name(name)) => {
                let operand = self.name(name, Expect::default());
                if let Operand::Value(typed) = operand {
                    self.note_expression_type(name.syntax().id(), typed.ty);
                }
                operand
            }
            other => Operand::Value(self.expr(other, Expect::default())),
        };
        let start = span_of(base).start;
        let suffixes: Vec<Suffix<'a>> = postfix.suffixes().collect();
        let mut callee = None;
        for (at, suffix) in suffixes.iter().enumerate() {
            let next_is_call = matches!(suffixes.get(at.saturating_add(1)), Some(Suffix::Call(_)));
            let span = Span::new(start, suffix.syntax().span().end);
            operand = match *suffix {
                Suffix::Field(field) => self.field(operand, field, next_is_call),
                Suffix::Index(history) => self.index(operand, history.index(), span),
                Suffix::Call(call) => {
                    let before = at.checked_sub(1).and_then(|index| suffixes.get(index));
                    callee = callee_name(operand, base, before);
                    Operand::Value(self.call(operand, call, span))
                }
                _ => Operand::unknown(),
            };
        }
        let typed = self.value_of(operand, postfix.syntax().span());
        let ends_in_call = matches!(suffixes.last(), Some(Suffix::Call(_)));
        let on_its_own = place == Place::Statement && ends_in_call;
        if matches!(self.table.slot(typed.ty), Slot::Nothing) && !on_its_own {
            let function = callee.unwrap_or_default();
            self.type_error(postfix.syntax().span(), TypeError::NoValue { function });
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
        let list_method =
            builtin(name.text(), self.version).filter(|found| found.kind == BuiltinKind::Method);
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
            // `na` is a number or a colour, which is neither a list nor a record (ADR 0005).
            (Slot::Var { na: false, .. }, Some(method)) if next_is_call => {
                self.item_of(ty);
                Operand::Method { list: ty, method }
            }
            (Slot::Var { na: false, .. }, _) => {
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
            self.type_error(span_of(index), TypeError::IndexNotNumber { found });
        }
        Operand::Value(Typed::of(value.ty))
    }

    /// A call of `operand` with the arguments of `call`, which spans `span` with its callee.
    fn call(&mut self, operand: Operand, call: CallSuffix<'a>, span: Span) -> Typed {
        let args: Vec<Arg<'a>> = call.args().collect();
        match operand {
            Operand::Builtin(builtin) => self.builtin_call(builtin, args, span),
            Operand::Function(id) => {
                let Some(function) = self.functions.get(&id) else {
                    self.unchecked_arguments(&args);
                    return Typed::unknown();
                };
                let (callee, result) = (Rc::clone(&function.callee), function.result);
                self.arguments(&callee, args, None);
                Typed::of(result)
            }
            Operand::Method { list, method } => {
                let item = self.item_of(list);
                let Some(signature) = &method.signature else {
                    return Typed::unknown();
                };
                let callee = Callee::builtin(method.name, signature);
                self.arguments(&callee, args, item);
                if signature.returns == Returns::Item {
                    Typed::of(item.unwrap_or(TypeTable::unknown()))
                } else {
                    Typed::of(self.returned(signature.returns))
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
        let Some(signature) = &builtin.signature else {
            self.unchecked_arguments(&args);
            return Typed::unknown();
        };
        if signature.returns == Returns::NewRecord {
            return self.record_call(&args, span);
        }
        let callee = Callee::builtin(builtin.name, signature);
        let given = self.arguments(&callee, args, None);
        let ty = if let Returns::SameAsArgument(index) = signature.returns {
            given
                .get(&index)
                .map_or(TypeTable::unknown(), |(ty, _)| *ty)
        } else {
            self.returned(signature.returns)
        };
        Typed::of(ty)
    }

    /// `record(name: value, …)`: a record of the named arguments (ADR 0007). Past 64 fields the
    /// record is too large, and the values after are still checked.
    fn record_call(&mut self, args: &[Arg<'a>], span: Span) -> Typed {
        let mut fields: Vec<Field> = Vec::new();
        let mut seen: BTreeSet<&'a str> = BTreeSet::new();
        let mut all_named = !args.is_empty();
        let mut too_large = false;
        for arg in args {
            let value = arg.value();
            let typed = self.expr(value, Expect::default());
            let Some(name) = arg.name() else {
                all_named = false;
                continue;
            };
            if !seen.insert(name.text()) {
                self.type_error(name.span(), TypeError::NamedTwice);
                continue;
            }
            let list = self.no_list(typed.ty, span_of(value), TypeError::ListInRecord);
            if list {
                continue;
            }
            if fields.len() == MAX_FIELDS {
                too_large = true;
                continue;
            }
            fields.push(Field {
                name: String::from(name.text()),
                ty: typed.ty,
            });
        }
        if !all_named {
            self.type_error(span, TypeError::RecordFieldsUnnamed);
            return Typed::unknown();
        }
        let record = self.table.record(fields);
        if too_large || self.table.field_count(record).is_none() {
            self.type_error(span, TypeError::RecordTooLarge);
            return Typed::unknown();
        }
        self.records.push((record, span));
        Typed::of(record)
    }

    /// Matches `args` to `callee`'s parameters and checks each value, giving the type and the
    /// span of the value each parameter got. A value in order goes to the next parameter passed
    /// in order, or to the last again for `min(a, b, …)`, and a named one to the parameter of its
    /// name. `item` is the type of the items of the list a method is called on.
    pub(super) fn arguments(
        &mut self,
        callee: &Callee<'_>,
        args: Vec<Arg<'a>>,
        item: Option<Type>,
    ) -> Given {
        let mut given = Given::new();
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
                Some(name) => callee.places.get(name.text()).copied(),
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
            given.insert(index, (typed.ty, arg.syntax().span()));
        }
        given
    }

    /// Checks the value of an argument against its parameter.
    ///
    /// The walk recurses through here for each call inside an argument, so the errors are made
    /// in the functions below it, which keeps this one's frame small.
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
        let span = span_of(value);
        if let Takes::Type(ty) = param.takes
            && self.table.is_var(ty)
            && is_bare_na(value)
        {
            self.expr(value, Expect::default());
            self.report_bare_na(callee, param, span);
            return Typed::unknown();
        }
        let typed = self.expr(value, expects(param.takes, item));
        let wanted = match param.takes {
            Takes::Builtin(ParamType::Item) => return self.list_item(typed, item, span),
            Takes::Builtin(ParamType::Series) => {
                self.series_argument(callee, param, typed.ty, span);
                return typed;
            }
            Takes::Builtin(ParamType::Constant(constants)) => {
                if !names_one_of(value, constants) {
                    self.report_not_one_of(callee, param, constants, span);
                }
                return typed;
            }
            Takes::Builtin(ParamType::OneOf(allowed)) => self.one_of(typed.ty, allowed),
            Takes::Builtin(ParamType::Value(ty)) => self.mismatch(TypeTable::value(ty), typed.ty),
            Takes::Type(ty) => self.parameter_mismatch(ty, typed.ty, span),
        };
        if let Some(expected) = wanted {
            self.report_argument(callee, param, expected, (typed.ty, span));
        }
        typed
    }

    fn report_bare_na(&mut self, callee: &Callee<'_>, param: &CalleeParam<'_>, span: Span) {
        let error = TypeError::NaForUntypedParameter {
            function: callee.name.clone(),
            parameter: String::from(param.name),
        };
        self.type_error(span, error);
    }

    /// Checks a value that keeps its history, such as `value_when`'s `src`, isn't a list.
    fn series_argument(
        &mut self,
        callee: &Callee<'_>,
        param: &CalleeParam<'_>,
        ty: Type,
        span: Span,
    ) {
        let error = TypeError::ListAsSeries {
            function: callee.name.clone(),
            parameter: String::from(param.name),
        };
        self.no_list(ty, span, error);
    }

    fn report_not_one_of(
        &mut self,
        callee: &Callee<'_>,
        param: &CalleeParam<'_>,
        constants: &'static [&'static str],
        span: Span,
    ) {
        let error = TypeError::NotOneOfConstants {
            function: callee.name.clone(),
            parameter: String::from(param.name),
            constants,
        };
        self.type_error(span, error);
    }

    /// What a parameter of a function the script declares, of type `ty`, wanted, if `found` isn't
    /// it. A call that fixes the type, with its value at `span`, is noted for later errors.
    fn parameter_mismatch(&mut self, ty: Type, found: Type, span: Span) -> Option<TypeName> {
        let open = self.table.is_var(ty);
        let wanted = self.mismatch(ty, found);
        if open && !self.table.is_var(ty) {
            self.fixed_by.insert(ty, span);
        }
        wanted
    }

    /// Reports an argument of type `found` at `span` for `param`, which takes `expected`.
    fn report_argument(
        &mut self,
        callee: &Callee<'_>,
        param: &CalleeParam<'_>,
        expected: TypeName,
        (found_ty, span): (Type, Span),
    ) {
        let function = callee.name.clone();
        let parameter = written_name(param);
        let found = self.table.describe(found_ty);
        let fixed_by = match param.takes {
            Takes::Type(ty) => self.fixed_by.get(&ty).copied(),
            Takes::Builtin(_) => None,
        };
        let error = match fixed_by {
            Some(call) => TypeError::ParameterTypeFixed {
                function,
                parameter,
                expected,
                found,
                call,
            },
            None => TypeError::ArgumentType {
                function,
                parameter,
                expected,
                found,
            },
        };
        self.type_error(span, error);
    }

    /// What a parameter that takes `expected` wanted, if `found` isn't it.
    fn mismatch(&mut self, expected: Type, found: Type) -> Option<TypeName> {
        let wanted = self.table.describe(expected);
        self.table.unify(expected, found).err().map(|_| wanted)
    }

    /// What a parameter that takes any of `types` wanted, if `found` is none of them.
    fn one_of(&mut self, found: Type, types: &'static [ValueType]) -> Option<TypeName> {
        if self.table.is_var(found)
            && let Some(first) = types.first()
            && self.table.unify(found, TypeTable::value(*first)).is_err()
        {
            return Some(TypeName::OneOf(types));
        }
        let fits = self.table.is_unknown(found)
            || self
                .value_type(found)
                .is_some_and(|value| types.contains(&value));
        (!fits).then_some(TypeName::OneOf(types))
    }

    /// Checks an item given to `push` or `set` is of the list's type.
    fn list_item(&mut self, typed: Typed, items: Option<Type>, span: Span) -> Typed {
        if self.no_list(typed.ty, span, TypeError::ListInList) {
            return typed;
        }
        let Some(item) = items else {
            return typed;
        };
        if let Err(mismatch) = self.table.unify(item, typed.ty)
            && !self.report_if_too_large(mismatch, span)
        {
            let error = TypeError::ListItemType {
                holds: self.table.describe(item),
                found: self.table.describe(typed.ty),
            };
            self.type_error(span, error);
        }
        typed
    }
}

/// What a parameter that takes `takes` expects of its value. `item` is the type of the items of
/// the list a method is called on.
fn expects(takes: Takes, item: Option<Type>) -> Expect {
    let ty = match takes {
        Takes::Builtin(ParamType::Value(ty)) => Some(TypeTable::value(ty)),
        Takes::Builtin(ParamType::Constant(_)) => Some(TypeTable::value(ValueType::Side)),
        Takes::Builtin(ParamType::Item) => item,
        Takes::Type(ty) => Some(ty),
        Takes::Builtin(ParamType::OneOf(_) | ParamType::Series) => None,
    };
    let risk = matches!(takes, Takes::Builtin(ParamType::OneOf(types)) if types.contains(&ValueType::Risk));
    Expect { ty, risk }
}

/// A parameter's name as an error writes it: with `:` after it for one passed by name.
fn written_name(param: &CalleeParam<'_>) -> String {
    match param.passing {
        Passing::InOrder => String::from(param.name),
        Passing::ByName | Passing::Optional { .. } => alloc::format!("{}:", param.name),
    }
}

/// Whether `value` is `na` and nothing else, in brackets or not.
fn is_bare_na(value: Option<Expr<'_>>) -> bool {
    match value {
        Some(Expr::Literal(literal)) => literal
            .token()
            .is_some_and(|token| token.kind() == SyntaxKind::NaKw),
        Some(Expr::Paren(paren)) => is_bare_na(paren.expr()),
        Some(_) | None => false,
    }
}

/// Whether `value` is the name of one of `constants`, written as itself.
fn names_one_of(value: Option<Expr<'_>>, constants: &[&str]) -> bool {
    let Some(Expr::Name(name)) = value else {
        return false;
    };
    name.name()
        .is_some_and(|token| constants.contains(&token.text()))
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

/// The list method Pine's name `name` stands for, or one a few letters away.
fn list_method_for(name: &str) -> Option<&'static str> {
    match name {
        "get" => Some("at"),
        "length" | "len" | "count" => Some("size"),
        "unshift" | "append" | "add" => Some("push"),
        _ => closest(name, list_methods()),
    }
}

/// The names of a list's methods, in the order of BUILTINS.md §12.
pub(super) fn list_methods() -> impl Iterator<Item = &'static str> {
    BUILTINS
        .iter()
        .filter(|builtin| builtin.kind == BuiltinKind::Method)
        .map(|builtin| builtin.name)
}
