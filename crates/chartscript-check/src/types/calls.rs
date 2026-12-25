//! Calls, fields and methods: `x.f(1)[2]` and the arguments of a call (LANGUAGE.md §7,
//! BUILTINS.md §1).
//!
//! The checker recurses for the values in a call's arguments and in an index, up to the nesting
//! limit. So that a level takes little stack, what's known of a postfix expression is kept in a
//! [`Chain`] on the heap, and only [`Checker::postfix`] and [`Checker::check_values`] are open while
//! a value in it is checked. They do nothing but ask for the next value and hand back its type. The
//! rest is in functions that return before the checker goes a level deeper.
//!
//! With all of this in one function, a debug build overflowed the plugin's 1 MiB at about 160
//! nested calls (#131). `every_kind_of_expression_nested_to_the_limit` in `tests/limits.rs` holds
//! it to 256.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::{self, Vec};
use core::fmt;

use chartscript_syntax::ast::{
    Arg, AstNode, CallSuffix, Expr, FieldSuffix, IndexSuffix, PostfixExpr, Suffix,
};
use chartscript_syntax::{LanguageVersion, Span, SyntaxToken};

use super::checker::{Checker, Expect, Place, Rule, Typed, span_of};
use super::expressions::Operand;
use super::table::{MAX_FIELDS, Slot, TypeTable};
use super::{BuiltinParam, Field, Type};
use crate::builtins::{
    Builtin, BuiltinKind, Param, ParamType, Passing, Returns, Signature, ValueType, builtin,
    list_methods,
};
use crate::errors::TypeError;
use crate::kept::{Kept, ScriptText};
use crate::names::Resolution;
use crate::names::suggest::closest;
use crate::work::Counted as _;
use crate::written::{BareNa, bare_na, pine_nz_callee};

/// The function a call is to, as the checker matches arguments to it. A function the script
/// declares has one, which all its calls share.
pub(super) struct Callee<'s> {
    name: &'s str,
    /// The built-in called, for a built-in or a list method.
    builtin: Option<&'static Builtin>,
    params: Vec<CalleeParam<'s>>,
    /// Each parameter's place, by its name.
    places: BTreeMap<&'s str, usize>,
    repeats_last: bool,
    /// The place of the built-in's one optional parameter, if it has one, it comes last and no
    /// parameter is passed by name only, which a value in order may go to too (BUILTINS.md §1).
    optional_in_order: Option<usize>,
}

struct CalleeParam<'s> {
    name: &'s str,
    passing: Passing,
    takes: Takes,
    /// The built-in's parameter, for a built-in.
    builtin: Option<&'static Param>,
}

/// What a parameter takes.
#[derive(Clone, Copy)]
enum Takes {
    Builtin(ParamType),
    Type(Type),
}

impl<'s> Callee<'s> {
    /// The built-in or list method `builtin`, which has the signature `signature`.
    pub(super) fn builtin(builtin: &'static Builtin, signature: &'static Signature) -> Self {
        let mut callee = Self::options(builtin.name, signature);
        callee.builtin = Some(builtin);
        callee
    }

    /// Options passed as arguments, as a header's are, named `name`.
    pub(super) fn options(name: &'s str, signature: &'static Signature) -> Self {
        let params = signature
            .params
            .iter()
            .map(|param| CalleeParam {
                name: param.name,
                passing: param.passing,
                takes: Takes::Builtin(param.ty),
                builtin: Some(param),
            })
            .collect();
        Self::new(name, params, signature.repeats_last)
    }

    pub(super) fn declared(name: &'s str, written: &[(&'s str, Type)]) -> Self {
        let params = written
            .iter()
            .map(|(param, ty)| CalleeParam {
                name: param,
                passing: Passing::InOrder,
                takes: Takes::Type(*ty),
                builtin: None,
            })
            .collect();
        Self::new(name, params, false)
    }

    fn new(name: &'s str, params: Vec<CalleeParam<'s>>, repeats_last: bool) -> Self {
        let mut places = BTreeMap::new();
        for (index, param) in params.iter().counted().enumerate() {
            places.entry(param.name).or_insert(index);
        }
        let mut optional = params
            .iter()
            .enumerate()
            .filter(|(_, param)| matches!(param.passing, Passing::Optional { .. }));
        let by_name = params.iter().any(|param| param.passing == Passing::ByName);
        let optional_in_order = match (optional.next(), optional.next()) {
            (Some((index, _)), None) if index.saturating_add(1) == params.len() && !by_name => {
                Some(index)
            }
            _ => None,
        };
        Callee {
            name,
            builtin: None,
            params,
            places,
            repeats_last,
            optional_in_order,
        }
    }

    /// The parameters as BUILTINS.md writes them, in brackets: `(src, length)`. A function with
    /// more than [`SHOWN_PARAMS`] shows the first two and the last, so a message stays short and
    /// quick to write.
    fn signature(&self, kept: &Kept) -> ScriptText {
        let count = self.params.len();
        let shown: Vec<&CalleeParam<'_>> = if count > SHOWN_PARAMS {
            self.params
                .iter()
                .take(2)
                .chain(self.params.last())
                .collect()
        } else {
            self.params.iter().collect()
        };
        let mut text = String::from("(");
        for (index, param) in shown.iter().counted().enumerate() {
            if index > 0 {
                text.push_str(", ");
            }
            if count > SHOWN_PARAMS && index == 2 {
                text.push_str("…, ");
            }
            text.push_str(&Written(param, Shown::WithDefault).to_string());
        }
        if self.repeats_last {
            text.push_str(", …");
        }
        text.push(')');
        kept.copy(&text)
    }
}

/// How many parameters an error lists before it leaves some out: those of `enter`, the built-in
/// with the most.
const SHOWN_PARAMS: usize = 8;

/// A parameter's name as an error writes it: `src`, or `size:` for one passed by name.
fn written_name(param: &CalleeParam<'_>, kept: &Kept) -> ScriptText {
    kept.copy(&Written(param, Shown::WithoutDefault).to_string())
}

/// The same for a parameter of a built-in.
pub(super) fn builtin_param_name(param: &'static Param, kept: &Kept) -> ScriptText {
    let written = CalleeParam {
        name: param.name,
        passing: param.passing,
        takes: Takes::Builtin(param.ty),
        builtin: Some(param),
    };
    written_name(&written, kept)
}

/// A parameter as BUILTINS.md writes it: `src`, `size:` or `color: accent`, with its default or
/// without.
struct Written<'p, 's>(&'p CalleeParam<'s>, Shown);

/// Whether a written parameter shows its default.
#[derive(Clone, Copy)]
enum Shown {
    WithDefault,
    WithoutDefault,
}

impl fmt::Display for Written<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(param, shown) = self;
        match (param.passing, shown) {
            (Passing::InOrder, _) => f.write_str(param.name),
            (Passing::ByName, _) | (Passing::Optional { .. }, Shown::WithoutDefault) => {
                write!(f, "{}:", param.name)
            }
            (Passing::Optional { default }, Shown::WithDefault) => {
                write!(f, "{}: {default}", param.name)
            }
        }
    }
}

/// The value each parameter of a call got, by the parameter's place. A call names a few of a
/// function's parameters, so it holds only those.
pub(super) type Given = BTreeMap<usize, GivenArgument>;

/// The value a parameter got.
#[derive(Clone, Copy, Debug)]
pub(super) struct GivenArgument {
    ty: Type,
    /// The whole argument, with its name.
    argument: Span,
    /// The value, without its name.
    value: Span,
}

/// A postfix expression being checked, one suffix after another.
struct Chain<'a> {
    postfix: PostfixExpr<'a>,
    suffixes: Vec<Suffix<'a>>,
    /// The place in `suffixes` of the next one.
    next: usize,
    /// What the base and the suffixes before `next` give.
    operand: Operand,
    /// The end of the value `operand` is.
    operand_end: u32,
    /// What the last call calls, for an error about the value it gives.
    callee: Option<&'a str>,
}

/// The values one suffix reads, or a header's options: which to check next, and what's known from
/// those checked so far.
pub(super) enum Values<'a> {
    /// `[…]`, on a value of type `ty`.
    Index {
        /// The index, until it's checked.
        index: Option<IndexSuffix<'a>>,
        /// Where an error about the index points.
        span: Span,
        ty: Type,
    },
    /// The arguments of a call of something that can't be matched to parameters. The call gives
    /// an unknown value.
    Unmatched(vec::IntoIter<Arg<'a>>),
    Record(Box<RecordCall<'a>>),
    Arguments(Box<Arguments<'a>>),
}

/// A call of `record(name: value, …)` being checked.
pub(super) struct RecordCall<'a> {
    args: vec::IntoIter<Arg<'a>>,
    /// The argument whose value is being checked.
    current: Option<Arg<'a>>,
    fields: Vec<Field>,
    seen: BTreeSet<&'a str>,
    all_named: bool,
    too_large: bool,
    /// The call with its callee.
    span: Span,
}

/// The arguments of a call, or a header's options, being matched to parameters and checked.
pub(super) struct Arguments<'a> {
    callee: Rc<Callee<'a>>,
    args: vec::IntoIter<Arg<'a>>,
    /// The argument whose value is being checked.
    current: Option<Matched<'a>>,
    given: Given,
    matcher: Matcher<'a>,
    /// The type of the items of the list a method is called on.
    item: Option<Type>,
    /// The call with its callee, which an error for a missing argument points at. A header's
    /// options have none.
    call: Option<Span>,
    gives: Gives,
}

impl Arguments<'_> {
    /// Whether these are a header's options, rather than what a call passes.
    const fn is_header(&self) -> bool {
        self.call.is_none()
    }
}

/// An argument and the parameter it was matched to.
#[derive(Clone, Copy)]
struct Matched<'a> {
    arg: Arg<'a>,
    /// The parameter's place, or `None` if it matched none, which has its error.
    param: Option<usize>,
}

/// What a call gives, once its arguments are checked.
#[derive(Clone, Copy)]
enum Gives {
    /// What the signature of this built-in or list method says.
    Builtin(&'static Builtin, &'static Signature),
    /// What a function the script declares returns.
    Type(Type),
}

impl<'a> Values<'a> {
    fn unmatched(call: CallSuffix<'a>) -> Self {
        let args: Vec<Arg<'a>> = call.args().counted().collect();
        Self::Unmatched(args.into_iter())
    }

    /// How many values are left to check.
    fn count(&self) -> usize {
        match self {
            Self::Index { index, .. } => usize::from(index.is_some()),
            Self::Unmatched(args) => args.len(),
            Self::Record(record) => record.args.len(),
            Self::Arguments(arguments) => arguments.args.len(),
        }
    }

    /// The options of a header, which `callee` takes.
    pub(super) fn options(callee: Callee<'a>, options: Vec<Arg<'a>>) -> Self {
        let gives = Gives::Type(TypeTable::nothing());
        Self::arguments(Rc::new(callee), options, None, None, gives)
    }

    fn arguments(
        callee: Rc<Callee<'a>>,
        args: Vec<Arg<'a>>,
        item: Option<Type>,
        call: Option<Span>,
        gives: Gives,
    ) -> Self {
        Self::Arguments(Box::new(Arguments {
            callee,
            args: args.into_iter(),
            current: None,
            given: Given::new(),
            matcher: Matcher::default(),
            item,
            call,
            gives,
        }))
    }
}

impl<'a> Checker<'a> {
    /// The value of a postfix expression, as a call on its own line or as a value. Only on its
    /// own line may a call give no value.
    pub(super) fn postfix(&mut self, postfix: PostfixExpr<'a>, place: Place) -> Typed {
        let mut chain = Box::new(self.open_chain(postfix));
        // `open_chain` leaves this base to us, so that it has returned before the checker goes a
        // level deeper.
        if let Some(base) = postfix.base().filter(|base| !matches!(base, Expr::Name(_))) {
            chain.operand = Operand::Value(self.expr(Some(base), Expect::default()));
        }
        while let Some(mut values) = self.next_suffix_values(&mut chain) {
            self.check_values(&mut values);
            chain.operand = self.suffix_result(values);
            self.note_given_list(&chain);
        }
        self.close_chain(&chain, place)
    }

    /// Notes the type of what the suffix of `chain` that was just checked gives, if it's a call that gives a list. In
    /// `list(capacity: 2).at(0)`, nothing else says what the list's items are.
    fn note_given_list(&mut self, chain: &Chain<'a>) {
        let checked = chain
            .next
            .checked_sub(1)
            .and_then(|index| chain.suffixes.get(index));
        if let (Some(Suffix::Call(call)), Operand::Value(given)) = (checked, chain.operand)
            && matches!(self.table.slot(given.ty), Slot::List(_))
        {
            self.note_expression_type(call.syntax().id(), given.ty);
        }
    }

    /// Checks each of `values`. It's open at every level, so keep locals and error paths out of it.
    ///
    /// It counts them first, so no mistake in [`next_value`](Self::next_value) can make it loop
    /// forever.
    pub(super) fn check_values(&mut self, values: &mut Values<'a>) {
        for _ in 0..values.count() {
            let Some((value, expect)) = self.next_value(values) else {
                return;
            };
            let typed = self.expr(value, expect);
            self.finish_value(values, typed);
        }
    }

    /// Starts checking `postfix` with its base, if that's a name. Any other is still to check.
    fn open_chain(&mut self, postfix: PostfixExpr<'a>) -> Chain<'a> {
        let base = postfix.base();
        let operand = match base {
            Some(Expr::Name(name)) => {
                let operand = self.name(name, Expect::default());
                if let Operand::Value(typed) = operand {
                    self.note_expression_type(name.syntax().id(), typed.ty);
                }
                operand
            }
            _ => Operand::unknown(),
        };
        Chain {
            postfix,
            suffixes: postfix.suffixes().counted().collect(),
            next: 0,
            operand,
            operand_end: span_of(base).end,
            callee: None,
        }
    }

    /// Goes along `chain` to the next suffix that reads values, and gives those. `None` at the end.
    fn next_suffix_values(&mut self, chain: &mut Chain<'a>) -> Option<Values<'a>> {
        let start = span_of(chain.postfix.base()).start;
        loop {
            let at = chain.next;
            let suffix = *chain.suffixes.get(at)?;
            chain.next = at.saturating_add(1);
            let operand_span = Span::new(start, chain.operand_end);
            let span = Span::new(start, suffix.syntax().span().end);
            chain.operand_end = span.end;
            match suffix {
                Suffix::Field(field) => {
                    let next_is_call =
                        matches!(chain.suffixes.get(chain.next), Some(Suffix::Call(_)));
                    chain.operand = self.field(chain.operand, field, next_is_call, operand_span);
                }
                Suffix::Index(history) => {
                    return Some(self.index(chain.operand, history, operand_span));
                }
                Suffix::Call(call) => return Some(self.call(chain, at, call, span)),
                _ => chain.operand = Operand::unknown(),
            }
        }
    }

    /// What `chain` gives as a whole, where it's used as `place`.
    fn close_chain(&mut self, chain: &Chain<'a>, place: Place) -> Typed {
        let span = chain.postfix.syntax().span();
        let typed = self.value_of(chain.operand, span);
        let ends_in_call = matches!(chain.suffixes.last(), Some(Suffix::Call(_)));
        let on_its_own = place == Place::Statement && ends_in_call;
        if matches!(self.table.slot(typed.ty), Slot::Nothing) && !on_its_own {
            self.type_error_with(span, |_, kept| TypeError::NoValue {
                function: kept.copy(chain.callee.unwrap_or("")),
            });
            return Typed::unknown();
        }
        typed
    }

    /// The next of `values` to check, and what's expected of it.
    fn next_value(&mut self, values: &mut Values<'a>) -> Option<(Option<Expr<'a>>, Expect)> {
        match values {
            Values::Index { index, .. } => Some((index.take()?.index(), Expect::default())),
            Values::Unmatched(args) => Some((args.next()?.value(), Expect::default())),
            Values::Record(record) => {
                record.current = Some(record.args.next()?);
                Some((record.current.and_then(Arg::value), Expect::default()))
            }
            Values::Arguments(arguments) => self.next_argument(arguments),
        }
    }

    /// Handles the type of the value [`next_value`](Self::next_value) gave last.
    fn finish_value(&mut self, values: &mut Values<'a>, typed: Typed) {
        match values {
            Values::Index { span, .. } => {
                if !self.accepts(typed.ty, ValueType::Number) {
                    self.type_error_with(*span, |table, kept| {
                        let found = table.describe(typed.ty, kept);
                        TypeError::IndexNotNumber { found }
                    });
                }
            }
            Values::Unmatched(_) => {}
            Values::Record(record) => self.finish_field(record, typed),
            Values::Arguments(arguments) => self.finish_argument(arguments, typed),
        }
    }

    /// What the suffix that read `values` gives, now they're all checked.
    pub(super) fn suffix_result(&mut self, values: Values<'a>) -> Operand {
        let typed = match values {
            Values::Index { ty, .. } => Typed::of(self.with_history(ty)),
            Values::Unmatched(_) => Typed::unknown(),
            Values::Record(record) => self.record(*record),
            Values::Arguments(arguments) => self.call_result(&arguments),
        };
        Operand::Value(typed)
    }

    /// `.name` after `operand`, which spans `operand_span`: a record's field, a list's method, or
    /// a library's function.
    fn field(
        &mut self,
        operand: Operand,
        field: FieldSuffix<'a>,
        next_is_call: bool,
        operand_span: Span,
    ) -> Operand {
        let Some(name) = field.name() else {
            return Operand::unknown();
        };
        if let Operand::Library | Operand::LibraryFunction = operand {
            return Operand::LibraryFunction;
        }
        let value = self.value_of(operand, operand_span);
        let ty = value.ty;
        let list_method =
            builtin(name.text(), self.version).filter(|found| found.kind == BuiltinKind::Method);
        match (self.table.slot(ty), list_method) {
            (Slot::Unknown, _) => Operand::unknown(),
            (Slot::Record(_), _) => self.record_field(ty, name),
            (Slot::List(_), Some(method)) if next_is_call => Operand::Method { list: ty, method },
            (Slot::List(_), _) => {
                self.type_error(name.span(), not_a_method_call(name.text(), self.version));
                Operand::unknown()
            }
            // `na` is a number or a colour, which is neither a list nor a record (ADR 0005).
            (Slot::Var { na: false, .. }, Some(method)) if next_is_call => {
                self.item_of(ty);
                Operand::Method { list: ty, method }
            }
            (Slot::Var { na: false, .. }, _) => {
                let result = self.table.expect_field(ty, name.text(), name.span());
                Operand::Value(Typed::of(result))
            }
            (_, Some(_)) if next_is_call => {
                self.type_error_with(name.span(), |table, kept| {
                    let found = table.describe(ty, kept);
                    TypeError::NotAList { found }
                });
                Operand::unknown()
            }
            (_, _) => {
                self.type_error_with(name.span(), |table, kept| TypeError::NoField {
                    field: kept.copy(name.text()),
                    found: table.describe(ty, kept),
                    suggestion: None,
                });
                Operand::unknown()
            }
        }
    }

    /// The field `name` of the record `record`.
    fn record_field(&mut self, record: Type, name: SyntaxToken<'a>) -> Operand {
        if let Some(field) = self.table.field(record, name.text()) {
            return Operand::Value(Typed::of(field));
        }
        self.type_error_with(name.span(), |table, kept| {
            let suggestion = if let Slot::Record(fields) = table.slot(record) {
                closest(name.text(), fields.iter().map(|field| &*field.name))
            } else {
                None
            };
            TypeError::NoField {
                field: kept.copy(name.text()),
                found: table.describe(record, kept),
                suggestion: suggestion.map(|meant| kept.copy(meant)),
            }
        });
        Operand::unknown()
    }

    /// `operand[index]`, where `operand` spans `operand_span`: history, of the same type
    /// (LANGUAGE.md §5). The `[…]` suffix gets the type too, which the history pass reads.
    fn index(
        &mut self,
        operand: Operand,
        history: IndexSuffix<'a>,
        operand_span: Span,
    ) -> Values<'a> {
        let value = self.value_of(operand, operand_span);
        self.note_expression_type(history.syntax().id(), value.ty);
        Values::Index {
            index: Some(history),
            span: span_of(history.index()),
            ty: value.ty,
        }
    }

    /// Pine's `na(x)`, which ChartScript writes `x is na`. Its arguments are checked as values.
    fn na_called(&mut self, call: CallSuffix<'a>, span: Span) -> Values<'a> {
        let args: Vec<Arg<'a>> = call.args().counted().collect();
        let tested = match args.as_slice() {
            [only] if only.name().is_none() => only.value().map(|value| value.syntax().span()),
            _ => None,
        };
        self.type_error(span, TypeError::NaCalled { tested });
        Values::unmatched(call)
    }

    /// Whether `postfix` calls Pine's `nz`, and the script declares no `nz`.
    fn calls_pine_nz(&self, postfix: PostfixExpr<'a>) -> bool {
        pine_nz_callee(postfix).is_some_and(|callee| {
            self.names.resolution(callee.syntax().id()) == Some(Resolution::Unresolved)
        })
    }

    /// Pine's `nz(x)` or `nz(x, y)`, which ChartScript writes `x ?? 0` or `x ?? y`. Its
    /// arguments are checked as values.
    fn nz_called(&mut self, call: CallSuffix<'a>, span: Span) -> Values<'a> {
        let args: Vec<Arg<'a>> = call.args().counted().collect();
        let in_order = |arg: &Arg<'a>| {
            arg.name()
                .is_none()
                .then(|| arg.value().map(|value| value.syntax().span()))
                .flatten()
        };
        let (tested, replacement) = match args.as_slice() {
            [only] => (in_order(only), None),
            [value, instead] => (in_order(value), in_order(instead)),
            _ => (None, None),
        };
        let error = TypeError::NzCalled {
            tested,
            replacement,
        };
        self.type_error(span, error);
        Values::unmatched(call)
    }

    /// The values of `call`, the suffix of `chain` at `at`, which spans `span` with its callee.
    fn call(
        &mut self,
        chain: &mut Chain<'a>,
        at: usize,
        call: CallSuffix<'a>,
        span: Span,
    ) -> Values<'a> {
        let base = chain.postfix.base();
        if at == 0 && is_plain_na(base) {
            return self.na_called(call, span);
        }
        if at == 0 && self.calls_pine_nz(chain.postfix) {
            return self.nz_called(call, span);
        }
        let before = at
            .checked_sub(1)
            .and_then(|index| chain.suffixes.get(index));
        chain.callee = callee_name(chain.operand, base, before);
        let args = || call.args().counted().collect();
        match chain.operand {
            Operand::Builtin(builtin) => match &builtin.signature {
                None => Values::unmatched(call),
                Some(signature) if signature.returns == Returns::NewRecord => {
                    Self::record_call(call, span)
                }
                Some(signature) => {
                    let callee = Rc::new(Callee::builtin(builtin, signature));
                    let gives = Gives::Builtin(builtin, signature);
                    Values::arguments(callee, args(), None, Some(span), gives)
                }
            },
            Operand::Function(id) => match self.functions.get(&id) {
                None => Values::unmatched(call),
                Some(function) => {
                    let gives = Gives::Type(function.result);
                    let callee = Rc::clone(&function.callee);
                    Values::arguments(callee, args(), None, Some(span), gives)
                }
            },
            Operand::Method { list, method } => {
                let item = self.item_of(list);
                let Some(signature) = &method.signature else {
                    return Values::unmatched(call);
                };
                if signature.returns == Returns::Nothing {
                    self.check_list_changed(chain, at);
                }
                let callee = Rc::new(Callee::builtin(method, signature));
                let gives = Gives::Builtin(method, signature);
                Values::arguments(callee, args(), item, Some(span), gives)
            }
            Operand::Value(typed) => {
                // A field of a value whose type isn't known yet can turn out to be a method that a list doesn't have.
                if matches!(before, Some(Suffix::Field(_))) {
                    self.breaks(Rule::Called, typed.ty, span);
                } else if !self.table.is_unknown(typed.ty) {
                    self.type_error_with(span, |table, kept| {
                        let found = table.describe(typed.ty, kept);
                        TypeError::NotCallable { found }
                    });
                }
                Values::unmatched(call)
            }
            Operand::Library | Operand::LibraryFunction => Values::unmatched(call),
        }
    }

    /// Checks that the list may change that the method called by the suffix of `chain` at `at` changes.
    fn check_list_changed(&mut self, chain: &Chain<'a>, at: usize) {
        let before = chain.suffixes.get(..at).unwrap_or_default();
        // A list has no history, which is an error of its own (`history/walker.rs`).
        let mut others = before.iter().counted();
        if others.any(|suffix| matches!(suffix, Suffix::Index(_))) {
            return;
        }
        if let Some(Suffix::Field(field)) = before.last()
            && let Some(name) = field.name()
        {
            // Any suffix before the method's name makes the list another value.
            let named = if at == 1 { chain.postfix.base() } else { None };
            self.check_list_change(named, name);
        }
    }

    /// `record(name: value, …)`: a record of the named arguments (ADR 0007). Past 64 fields the
    /// record is too large, and the values after are still checked.
    fn record_call(call: CallSuffix<'a>, span: Span) -> Values<'a> {
        let args: Vec<Arg<'a>> = call.args().counted().collect();
        Values::Record(Box::new(RecordCall {
            all_named: !args.is_empty(),
            args: args.into_iter(),
            current: None,
            fields: Vec::new(),
            seen: BTreeSet::new(),
            too_large: false,
            span,
        }))
    }

    /// Adds the argument whose value `typed` is to `record` as a field.
    fn finish_field(&mut self, record: &mut RecordCall<'a>, typed: Typed) {
        let Some(arg) = record.current.take() else {
            return;
        };
        let Some(name) = arg.name() else {
            record.all_named = false;
            return;
        };
        if !record.seen.insert(name.text()) {
            self.type_error(name.span(), TypeError::NamedTwice);
            return;
        }
        let is_list = self.breaks(Rule::NoListInRecord, typed.ty, span_of(arg.value()));
        if record.fields.len() == MAX_FIELDS {
            record.too_large = true;
            return;
        }
        record.fields.push(Field {
            name: self.table.field_name(name.text()),
            // A field with an error is still there, so reading it gives no second one.
            ty: if is_list {
                TypeTable::unknown()
            } else {
                typed.ty
            },
        });
    }

    /// The record `call` builds.
    fn record(&mut self, call: RecordCall<'a>) -> Typed {
        if !call.all_named {
            self.type_error(call.span, TypeError::RecordFieldsUnnamed);
            return Typed::unknown();
        }
        let record = self.table.record(call.fields);
        if call.too_large || self.table.field_count(record).is_none() {
            self.type_error(call.span, TypeError::RecordTooLarge);
            return Typed::unknown();
        }
        self.records.push((record, call.span));
        Typed::of(record)
    }

    /// Matches the next of `arguments` to its parameter, and gives its value and what the
    /// parameter expects of it.
    fn next_argument(
        &mut self,
        arguments: &mut Arguments<'a>,
    ) -> Option<(Option<Expr<'a>>, Expect)> {
        let arg = arguments.args.next()?;
        let callee = Rc::clone(&arguments.callee);
        let param = self.match_argument(&callee, &mut arguments.matcher, arg, &arguments.given);
        arguments.current = Some(Matched { arg, param });
        let Some(found) = param.and_then(|index| callee.params.get(index)) else {
            return Some((arg.value(), Expect::default()));
        };
        if let (Some(builtin), Some(builtin_param)) = (callee.builtin, found.builtin) {
            let matched_to = BuiltinParam {
                builtin,
                param: builtin_param,
            };
            self.parameters.push((arg.syntax().id(), matched_to));
        }
        if arguments.is_header()
            && let (Some(option), Some(value)) = (found.builtin, arg.value())
            && !self.check_option_written(option, value)
        {
            // It isn't typed, so it gets no second error.
            return Some((None, Expect::default()));
        }
        let expect = if self.is_untyped_na(found, arg.value()) {
            Expect::default()
        } else {
            expects(found.takes, arguments.item)
        };
        Some((arg.value(), expect))
    }

    /// Whether `value` is a bare `na` for a parameter whose type no call has fixed yet, which `na`
    /// can't fix (ADR 0005).
    fn is_untyped_na(&self, param: &CalleeParam<'_>, value: Option<Expr<'a>>) -> bool {
        matches!(param.takes, Takes::Type(ty) if self.table.is_var(ty)) && is_plain_na(value)
    }

    /// Checks the argument whose value `typed` is against its parameter.
    fn finish_argument(&mut self, arguments: &mut Arguments<'a>, typed: Typed) {
        let Some(Matched {
            arg,
            param: Some(index),
        }) = arguments.current.take()
        else {
            return;
        };
        let callee = Rc::clone(&arguments.callee);
        let value = arg.value();
        let checked = match callee.params.get(index) {
            Some(param) => self.argument(&callee, param, (value, typed), arguments.item),
            None => typed,
        };
        let option = callee.params.get(index).and_then(|param| param.builtin);
        if arguments.is_header()
            && let (Some(param), Some(written)) = (option, value)
        {
            self.option_range(param, written, checked);
        }
        let argument = GivenArgument {
            ty: checked.ty,
            argument: arg.syntax().span(),
            value: span_of(value),
        };
        arguments.given.insert(index, argument);
    }

    /// The checks of a call as a whole, and what it gives.
    fn call_result(&mut self, arguments: &Arguments<'a>) -> Typed {
        let Arguments { callee, given, .. } = arguments;
        // A value in the wrong place was likely meant for the parameter that looks missing.
        if let Some(whole) = arguments.call
            && !arguments.matcher.misplaced
        {
            self.missing_argument(callee, given, whole);
        }
        if callee
            .params
            .iter()
            .counted()
            .all(|param| matches!(param.takes, Takes::Builtin(_)))
        {
            self.risk_needs_stop(callee, given);
            self.distance_or_price(callee, given);
        }
        let (builtin, returns) = match arguments.gives {
            Gives::Type(ty) => return Typed::of(ty),
            Gives::Builtin(builtin, signature) => (builtin, signature.returns),
        };
        self.label_needs_at(builtin, arguments);
        if returns == Returns::NewList {
            let item = self.table.var(false);
            let list = self.table.list(item);
            self.new_lists
                .extend(arguments.call.map(|call| (item, call)));
            return Typed::of(list);
        }
        Typed::of(match returns {
            Returns::Item => arguments.item.unwrap_or(TypeTable::unknown()),
            Returns::SameAsArgument(index) => {
                given.get(&index).map_or(TypeTable::unknown(), |argument| {
                    self.with_history(argument.ty)
                })
            }
            Returns::Nothing
            | Returns::Value(_)
            | Returns::Record(_)
            | Returns::ListOfRecords(_)
            | Returns::NewList
            | Returns::NewRecord => self.returned(returns),
        })
    }

    /// The parameter `arg` is for, with an error if it can't be matched or is passed the wrong
    /// way.
    fn match_argument(
        &mut self,
        callee: &Callee<'_>,
        matcher: &mut Matcher<'a>,
        arg: Arg<'a>,
        given: &Given,
    ) -> Option<usize> {
        let span = arg.syntax().span();
        let Some(name) = arg.name() else {
            if let Some(first) = matcher.first_named {
                matcher.misplaced = true;
                self.type_error_with(span, |_, kept| TypeError::InOrderAfterNamed {
                    named: kept.copy(first),
                });
                return None;
            }
            return self.in_order_argument(callee, matcher, span);
        };
        matcher.first_named.get_or_insert(name.text());
        let Some(index) = callee.places.get(name.text()).copied() else {
            self.unknown_argument(callee, name);
            return None;
        };
        if given.contains_key(&index) {
            self.type_error(name.span(), TypeError::NamedTwice);
            return None;
        }
        let param = callee.params.get(index)?;
        if param.passing == Passing::InOrder {
            self.type_error_with(span, |_, kept| TypeError::NameNotTaken {
                function: kept.copy(callee.name),
                parameter: kept.copy(param.name),
                value: span_of(arg.value()),
            });
        }
        Some(index)
    }

    /// Reports a named argument `callee` doesn't take, with the one Pine's name stands for or one
    /// a few letters away.
    fn unknown_argument(&mut self, callee: &Callee<'_>, name: SyntaxToken<'a>) {
        self.type_error_with(name.span(), |_, kept| {
            let names = callee.params.iter().map(|param| param.name);
            let suggestion = pine_argument(name.text())
                .iter()
                .find(|meant| callee.places.contains_key(**meant))
                .copied()
                .or_else(|| closest(name.text(), names));
            TypeError::UnknownArgument {
                function: kept.copy(callee.name),
                suggestion: suggestion.map(|meant| kept.copy(meant)),
                signature: callee.signature(kept),
            }
        });
    }

    /// The parameter a value in order is for: the next one passed in order, or the next passed by
    /// name, which is an error that names it.
    fn in_order_argument(
        &mut self,
        callee: &Callee<'_>,
        matcher: &mut Matcher<'a>,
        span: Span,
    ) -> Option<usize> {
        if let Some(index) = matcher.next_in_order(callee) {
            return Some(index);
        }
        if let Some(index) = matcher.next_by_name(callee) {
            let param = callee.params.get(index)?;
            self.type_error_with(span, |_, kept| {
                let function = kept.copy(callee.name);
                let parameter = kept.copy(param.name);
                match param.passing {
                    Passing::Optional { .. } => TypeError::NeedsNameAmongOptional {
                        function,
                        parameter,
                    },
                    Passing::InOrder | Passing::ByName => TypeError::NeedsName {
                        function,
                        parameter,
                    },
                }
            });
            return Some(index);
        }
        self.type_error_with(span, |_, kept| TypeError::ExtraArgument {
            function: kept.copy(callee.name),
            signature: callee.signature(kept),
        });
        None
    }

    /// Checks `value`, an argument of type `typed` for `param`, and gives its type, or unknown if
    /// it can't be told. `item` is the type of the items of the list a method is called on.
    fn argument(
        &mut self,
        callee: &Callee<'_>,
        param: &CalleeParam<'_>,
        (value, typed): (Option<Expr<'a>>, Typed),
        item: Option<Type>,
    ) -> Typed {
        let span = span_of(value);
        if self.is_untyped_na(param, value) {
            self.report_bare_na(callee, param, span);
            return Typed::unknown();
        }
        let wanted = match param.takes {
            Takes::Builtin(ParamType::Item) => {
                if let (Some(items), Some(method)) = (item, callee.builtin) {
                    self.check_item(typed, items, span, method.name);
                }
                return typed;
            }
            // A value that keeps its history, such as `value_when`'s `src`, isn't a list.
            Takes::Builtin(ParamType::Series) => {
                let rule = Rule::NoListAsSeries {
                    function: callee.builtin.map_or("", |builtin| builtin.name),
                    parameter: param.builtin.map_or("", |builtin| builtin.name),
                };
                self.breaks(rule, typed.ty, span);
                return typed;
            }
            Takes::Builtin(ParamType::Constant(constants)) => {
                if !names_one_of(value, constants) {
                    self.report_not_one_of(callee, param, constants, span);
                }
                return typed;
            }
            Takes::Builtin(ParamType::OneOf(allowed)) => {
                // Only a built-in has such a parameter.
                if let (Some(builtin), Some(known)) = (callee.builtin, param.builtin) {
                    let rule = Rule::OneOf {
                        builtin,
                        param: known,
                        types: allowed,
                    };
                    self.breaks(rule, typed.ty, span);
                }
                return typed;
            }
            Takes::Builtin(ParamType::Value(ty)) => self.mismatch(TypeTable::value(ty), typed.ty),
            Takes::Type(ty) => self.parameter_mismatch(ty, typed.ty, span),
        };
        if let Some(expected) = wanted {
            self.report_argument(callee, param, expected, (typed.ty, span));
        }
        typed
    }

    fn report_bare_na(&mut self, callee: &Callee<'_>, param: &CalleeParam<'_>, span: Span) {
        self.type_error_with(span, |_, kept| TypeError::NaForUntypedParameter {
            function: kept.copy(callee.name),
            parameter: kept.copy(param.name),
        });
    }

    fn report_not_one_of(
        &mut self,
        callee: &Callee<'_>,
        param: &CalleeParam<'_>,
        constants: &'static [&'static str],
        span: Span,
    ) {
        self.type_error_with(span, |_, kept| TypeError::NotOneOfConstants {
            function: kept.copy(callee.name),
            parameter: kept.copy(param.name),
            constants,
        });
    }

    /// What a parameter of a function the script declares, of type `ty`, wanted, if `found` isn't
    /// it. A call that fixes the type, with its value at `span`, is noted for later errors.
    fn parameter_mismatch(&mut self, ty: Type, found: Type, span: Span) -> Option<Type> {
        let open = self.table.is_var(ty);
        let wanted = self.mismatch(ty, found);
        if open && !self.table.is_var(ty) {
            self.fixed_by.insert(ty, span);
        }
        wanted
    }

    /// Reports an argument of type `found` at `span` for `param`, which takes `wanted`.
    fn report_argument(
        &mut self,
        callee: &Callee<'_>,
        param: &CalleeParam<'_>,
        wanted: Type,
        (found_ty, span): (Type, Span),
    ) {
        let fixed_by = match param.takes {
            Takes::Type(ty) => self.fixed_by.get(&ty).copied(),
            Takes::Builtin(_) => None,
        };
        self.type_error_with(span, |table, kept| {
            let function = kept.copy(callee.name);
            let parameter = written_name(param, kept);
            let expected = table.describe(wanted, kept);
            let found = table.describe(found_ty, kept);
            match fixed_by {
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
            }
        });
    }

    /// What a parameter that takes `expected` wanted, if `found` isn't it.
    fn mismatch(&mut self, expected: Type, found: Type) -> Option<Type> {
        // Unifying changes nothing when it fails, so `expected` still is what it was before.
        let failed = self.table.unify(expected, found).is_err();
        failed.then_some(expected)
    }

    /// Reports the first required parameter no argument gave. Every parameter before it was
    /// given, so this looks at no more parameters than the call has arguments.
    fn missing_argument(&mut self, callee: &Callee<'_>, given: &Given, call: Span) {
        let missing = callee
            .params
            .iter()
            .counted()
            .enumerate()
            .find(|(index, param)| {
                !given.contains_key(index)
                    && matches!(param.passing, Passing::InOrder | Passing::ByName)
            });
        if let Some((_, param)) = missing {
            self.type_error_with(call, |_, kept| TypeError::MissingArgument {
                function: kept.copy(callee.name),
                parameter: written_name(param, kept),
                signature: callee.signature(kept),
            });
        }
    }

    /// GRAMMAR.md §5: `label`'s default `at:` is `close`, a price, which a pane has no scale for.
    fn label_needs_at(&mut self, builtin: &Builtin, arguments: &Arguments<'a>) {
        let Arguments { callee, given, .. } = arguments;
        let has_at = callee
            .places
            .get("at")
            .is_some_and(|at| given.contains_key(at));
        if let Some(whole) = arguments.call
            && builtin.name == "label"
            && self.in_pane
            && !has_at
        {
            self.type_error(whole, TypeError::LabelNeedsAt);
        }
    }

    /// BUILTINS.md §14: the stop and the target each take a distance or a price, not both.
    fn distance_or_price(&mut self, callee: &Callee<'_>, given: &Given) {
        let given_at = |name: &str| callee.places.get(name).and_then(|at| given.get(at));
        for (distance, price) in [("stop", "stop_price"), ("take", "take_price")] {
            if given_at(distance).is_some()
                && let Some(both) = given_at(price)
            {
                let span = both.argument;
                self.type_error(span, TypeError::DistanceAndPrice { distance, price });
            }
        }
    }

    /// ADR 0020: `take:` or `trail:` in R needs a stop in the same call.
    fn risk_needs_stop(&mut self, callee: &Callee<'_>, given: &Given) {
        let has_stop = ["stop", "stop_price"].iter().any(|name| {
            callee
                .places
                .get(name)
                .is_some_and(|at| given.contains_key(at))
        });
        if has_stop {
            return;
        }
        for argument in given.values().counted() {
            if self.table.is(argument.ty, ValueType::Risk) {
                self.type_error(argument.value, TypeError::RiskWithoutStop);
            }
        }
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

/// Whether `value` is `na`, in brackets or not, with no `-` to make it a number.
fn is_plain_na(value: Option<Expr<'_>>) -> bool {
    value.and_then(bare_na) == Some(BareNa::Plain)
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
fn callee_name<'a>(
    operand: Operand,
    base: Option<Expr<'a>>,
    before: Option<&Suffix<'a>>,
) -> Option<&'a str> {
    if let Operand::Method { method, .. } = operand {
        return Some(method.name);
    }
    if let Some(Suffix::Field(field)) = before {
        return field.name().map(SyntaxToken::text);
    }
    let Some(Expr::Name(name)) = base else {
        return None;
    };
    name.name().map(SyntaxToken::text)
}

/// Why `.name` after a list is wrong, where it isn't the call of a method.
pub(super) fn not_a_method_call(name: &str, version: LanguageVersion) -> TypeError {
    if list_methods(version).any(|method| method == name) {
        return TypeError::MethodNotCalled;
    }
    TypeError::NoMethod {
        suggestion: list_method_for(name, version),
        version,
    }
}

/// The list method Pine's name `name` stands for, or one a few letters away.
fn list_method_for(name: &str, version: LanguageVersion) -> Option<&'static str> {
    match name {
        "get" => Some("at"),
        "length" | "len" | "count" => Some("size"),
        "unshift" | "append" | "add" => Some("push"),
        _ => closest(name, list_methods(version)),
    }
}

/// Which parameter the next argument in order is for. Each cursor only moves forward, so matching
/// a call's arguments looks at each parameter at most once.
#[derive(Default)]
struct Matcher<'a> {
    /// The place to look for the next parameter passed in order from.
    in_order: usize,
    /// The last parameter passed in order, which `min(a, b, …)` takes again.
    last_in_order: Option<usize>,
    /// Whether a value went to the one optional parameter, in order.
    took_optional: bool,
    /// The place to look for the next parameter passed by name from.
    by_name: usize,
    first_named: Option<&'a str>,
    /// Whether a value in order came after a named one.
    misplaced: bool,
}

impl Matcher<'_> {
    /// The next parameter passed in order, or the last again for `min(a, b, …)`, or the
    /// built-in's one optional parameter when it comes last.
    fn next_in_order(&mut self, callee: &Callee<'_>) -> Option<usize> {
        let found = callee
            .params
            .iter()
            .enumerate()
            .skip(self.in_order)
            .counted()
            .find(|(_, param)| param.passing == Passing::InOrder)
            .map(|(index, _)| index);
        if let Some(index) = found {
            self.in_order = index.saturating_add(1);
            self.last_in_order = Some(index);
            return Some(index);
        }
        self.in_order = callee.params.len();
        if callee.repeats_last {
            return self.last_in_order;
        }
        if !self.took_optional
            && let Some(optional) = callee.optional_in_order
        {
            self.took_optional = true;
            // It's the last parameter, so no other can take a value by name after it.
            self.by_name = callee.params.len();
            return Some(optional);
        }
        None
    }

    /// The next parameter passed by name, for a value given in order past the last in order.
    fn next_by_name(&mut self, callee: &Callee<'_>) -> Option<usize> {
        let found = callee
            .params
            .iter()
            .enumerate()
            .skip(self.by_name)
            .counted()
            .find(|(_, param)| param.passing != Passing::InOrder)
            .map(|(index, _)| index);
        self.by_name = found.map_or(callee.params.len(), |index| index.saturating_add(1));
        found
    }
}

/// The parameters Pine's argument name `name` may stand for, the likeliest first.
fn pine_argument(name: &str) -> &'static [&'static str] {
    match name {
        "linewidth" => &["width"],
        "linestyle" => &["dash"],
        "style" => &["kind", "shape", "dash"],
        "location" => &["place"],
        "transp" => &["opacity"],
        "source" => &["src"],
        _ => &[],
    }
}
