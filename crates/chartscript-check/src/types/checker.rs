//! The walk that checks types: the script's items and statements, in source order.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AssignOp, AssignStmt, AstNode, Block, Expr, FnBody, FnDecl, ForStmt, IfStmt, InputChoices,
    InputDecl, InputDefault, InputFrom, InputStep, InputTo, Item, Script, Stmt, UnaryOp,
};
use chartscript_syntax::{LanguageVersion, MAX_ERRORS, NodeId, Span, SyntaxKind, SyntaxTree};

use super::table::{Mismatch, TypeTable};
use super::{Type, Types};
use crate::builtins::{Builtin, BuiltinKind, ValueType, builtin};
use crate::errors::{CheckError, CheckErrorKind, Keyword, Operator, TypeError};
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};

/// A value's type, and whether it's a constant: a literal, an input with one as its default, or
/// arithmetic on them (BUILTINS.md §2). A fraction times a constant stays a fraction
/// (LANGUAGE.md §5).
#[derive(Clone, Copy, Debug)]
pub(super) struct Typed {
    pub(super) ty: Type,
    pub(super) constant: bool,
}

impl Typed {
    pub(super) const fn of(ty: Type) -> Self {
        Self {
            ty,
            constant: false,
        }
    }

    pub(super) const fn unknown() -> Self {
        Self::of(TypeTable::unknown())
    }
}

/// What the place an expression is in expects of it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Expect {
    /// The type it expects, which picks a constant over the script's own name (ADR 0004).
    pub(super) ty: Option<Type>,
    /// Whether a multiple of the stop may go here: `take:` and `trail:`, and an input's default
    /// and limits (ADR 0020).
    pub(super) risk: bool,
}

/// A function the script declares: its parameters' names and types, and what it returns.
#[derive(Clone, Debug)]
pub(super) struct Function<'a> {
    pub(super) params: Vec<(&'a str, Type)>,
    pub(super) result: Type,
}

/// The function whose body the walk is in.
#[derive(Clone, Copy, Debug)]
struct Body {
    result: Type,
    returned: bool,
}

pub(super) struct Checker<'a> {
    pub(super) tree: &'a SyntaxTree,
    pub(super) names: &'a Names,
    pub(super) version: LanguageVersion,
    pub(super) table: TypeTable,
    /// The type of each declaration the walk has reached, by its index.
    declarations: Vec<Option<Typed>>,
    pub(super) functions: BTreeMap<DeclarationId, Function<'a>>,
    expressions: Vec<(NodeId, Type)>,
    pub(super) constants: Vec<(NodeId, &'static Builtin)>,
    /// Each record the script builds, and the call that builds it. A variable in one, bound
    /// later, can make it larger, so `finish` checks each again.
    pub(super) records: Vec<(Type, Span)>,
    errors: Vec<CheckError>,
    body: Option<Body>,
}

impl<'a> Checker<'a> {
    pub(super) fn new(tree: &'a SyntaxTree, names: &'a Names) -> Self {
        Self {
            tree,
            names,
            version: tree.version().unwrap_or(LanguageVersion::NEWEST),
            table: TypeTable::new(),
            declarations: core::iter::repeat_n(None, names.declarations().len()).collect(),
            functions: BTreeMap::new(),
            expressions: Vec::new(),
            constants: Vec::new(),
            records: Vec::new(),
            errors: Vec::new(),
            body: None,
        }
    }

    pub(super) fn run(mut self) -> Types {
        if let Some(script) = Script::cast(self.tree.root()) {
            for item in script.items() {
                self.item(item);
            }
        }
        self.finish()
    }

    fn item(&mut self, item: Item<'a>) {
        if self.is_broken(item.syntax().id()) {
            return;
        }
        match item {
            Item::Fn(function) => self.function(function),
            Item::Input(input) => self.input(input),
            Item::Group(group) => {
                for input in group.inputs() {
                    if !self.is_broken(input.syntax().id()) {
                        self.input(input);
                    }
                }
            }
            Item::Stmt(statement) => self.statement(statement),
            _ => {}
        }
    }

    fn is_broken(&self, node: NodeId) -> bool {
        self.tree.broken_statements().binary_search(&node).is_ok()
    }

    fn statement(&mut self, statement: Stmt<'a>) {
        if self.is_broken(statement.syntax().id()) {
            return;
        }
        match statement {
            Stmt::Let(declaration) => {
                let typed = self.expr(declaration.value(), Expect::default());
                self.declare(declaration.syntax().id(), Typed::of(typed.ty));
            }
            Stmt::State(declaration) => {
                let typed = self.expr(declaration.value(), Expect::default());
                self.declare(declaration.syntax().id(), Typed::of(typed.ty));
            }
            Stmt::If(choice) => self.if_statement(choice),
            Stmt::When(event) => {
                self.condition(event.condition(), Keyword::When);
                self.block(event.block());
            }
            Stmt::For(looped) => self.for_statement(looped),
            Stmt::Return(returned) => self.return_statement(returned.value()),
            Stmt::Assign(assignment) => self.assignment(assignment),
            Stmt::Expr(call) => self.call_statement(call.expr()),
            _ => {}
        }
    }

    fn block(&mut self, block: Option<Block<'a>>) {
        for statement in block.iter().flat_map(|inner| inner.statements()) {
            self.statement(statement);
        }
    }

    fn if_statement(&mut self, statement: IfStmt<'a>) {
        for branch in statement.branches() {
            self.condition(branch.condition(), Keyword::If);
            self.block(branch.block());
        }
        if let Some(otherwise) = statement.else_branch() {
            self.block(otherwise.block());
        }
    }

    /// Checks a condition is a bool.
    pub(super) fn condition(&mut self, condition: Option<Expr<'a>>, keyword: Keyword) {
        let typed = self.expr(condition, Expect::default());
        if !self.accepts(typed.ty, ValueType::Bool) {
            let found = self.table.describe(typed.ty);
            let span = span_of(condition);
            self.type_error(span, TypeError::Condition { keyword, found });
        }
    }

    /// Whether `ty` is `value`, binding it to `value` if it isn't known yet.
    pub(super) fn accepts(&mut self, ty: Type, value: ValueType) -> bool {
        if self.table.is_var(ty) {
            return self.table.unify(ty, TypeTable::value(value)).is_ok();
        }
        self.table.is_unknown(ty) || self.table.is(ty, value)
    }

    fn for_statement(&mut self, statement: ForStmt<'a>) {
        let variable = if statement.range_operator().is_some() {
            for end in [statement.range_start(), statement.range_end()] {
                let typed = self.expr(end, Expect::default());
                if !self.accepts(typed.ty, ValueType::Number) {
                    let found = self.table.describe(typed.ty);
                    self.type_error(span_of(end), TypeError::RangeEnd { found });
                }
            }
            TypeTable::value(ValueType::Number)
        } else {
            self.list_items(statement.list())
        };
        self.declare(statement.syntax().id(), Typed::of(variable));
        self.block(statement.block());
    }

    /// The type of the items of the list `for` goes over.
    fn list_items(&mut self, list: Option<Expr<'a>>) -> Type {
        let typed = self.expr(list, Expect::default());
        if let Some(item) = self.item_of(typed.ty) {
            return item;
        }
        if !self.table.is_unknown(typed.ty) {
            let found = self.table.describe(typed.ty);
            self.type_error(span_of(list), TypeError::ForOver { found });
        }
        TypeTable::unknown()
    }

    /// The type of the items of the list `ty`, which becomes a list if it isn't known yet.
    pub(super) fn item_of(&mut self, ty: Type) -> Option<Type> {
        if self.table.is_var(ty) {
            let item = self.table.var(false);
            let list = self.table.list(item);
            self.table.unify(ty, list).ok()?;
        }
        if let super::table::Slot::List(item) = self.table.slot(ty) {
            Some(*item)
        } else {
            None
        }
    }

    fn return_statement(&mut self, value: Option<Expr<'a>>) {
        let Some(body) = self.body else {
            self.expr(value, Expect::default());
            return;
        };
        let expect = Expect {
            ty: Some(body.result),
            risk: false,
        };
        let typed = self.expr(value, expect);
        let returns = self.table.describe(body.result);
        if self.table.unify(body.result, typed.ty).is_err() {
            let found = self.table.describe(typed.ty);
            self.type_error(span_of(value), TypeError::Return { returns, found });
        }
        self.body = Some(Body {
            returned: true,
            ..body
        });
    }

    fn assignment(&mut self, statement: AssignStmt<'a>) {
        let value = statement.value();
        let Some(Expr::Name(target)) = statement.target() else {
            self.expr(value, Expect::default());
            return;
        };
        let Some(holds) = self.assignable(target.syntax().id()) else {
            self.expr(value, Expect::default());
            return;
        };
        let target_span = target.syntax().span();
        self.expressions.push((target.syntax().id(), holds));
        if self.item_is_list(holds) {
            self.type_error(target_span, TypeError::ListAssigned);
            self.expr(value, Expect::default());
            return;
        }
        let found = match statement.op() {
            Some(AssignOp::Assign) | None => {
                let expect = Expect {
                    ty: Some(holds),
                    risk: false,
                };
                self.expr(value, expect)
            }
            Some(op) => {
                let right = self.expr(value, Expect::default());
                let left = (Typed::of(holds), target_span);
                self.arithmetic(compound_operator(op), left, (right, span_of(value)))
            }
        };
        if self.table.unify(holds, found.ty).is_err() {
            let error = TypeError::Assignment {
                name: String::from(target.name().map_or("", |token| token.text())),
                holds: self.table.describe(holds),
                found: self.table.describe(found.ty),
            };
            self.type_error(span_of(value), error);
        }
    }

    /// The type of the `let` or `state` the name `node` assigns, if it's one the walk knows.
    fn assignable(&self, node: NodeId) -> Option<Type> {
        let Some(Resolution::Declared(id)) = self.names.resolution(node) else {
            return None;
        };
        let declaration = self.names.declaration(id)?;
        let variable = matches!(
            declaration.kind,
            DeclarationKind::Let | DeclarationKind::State
        );
        (variable && !declaration.skipped)
            .then(|| self.declared(id))
            .flatten()
            .map(|typed| typed.ty)
    }

    /// Whether `ty` is a list.
    pub(super) fn item_is_list(&self, ty: Type) -> bool {
        matches!(self.table.slot(ty), super::table::Slot::List(_))
    }

    /// A call on its own line: it must give no value (LANGUAGE.md §7).
    fn call_statement(&mut self, expr: Option<Expr<'a>>) {
        let Some(Expr::Postfix(call)) = expr else {
            self.expr(expr, Expect::default());
            return;
        };
        let typed = self.postfix(call, true);
        let found = self.table.slot(typed.ty);
        let silent = matches!(
            found,
            super::table::Slot::Nothing | super::table::Slot::Unknown
        );
        if !silent {
            self.type_error(call.syntax().span(), TypeError::UnusedValue);
        }
    }

    fn function(&mut self, function: FnDecl<'a>) {
        let node = function.syntax().id();
        let params: Vec<(&'a str, Type)> = function
            .params()
            .map(|param| {
                let ty = self.param_type(param.type_name());
                self.declare(param.syntax().id(), Typed::of(ty));
                (param.name().map_or("", |name| name.text()), ty)
            })
            .collect();
        let result = self.table.var(false);
        if let Some(id) = self.names.declared_by(node) {
            let declared = Function { params, result };
            self.functions.insert(id, declared);
        }
        self.declare(node, Typed::of(result));
        match function.body() {
            Some(FnBody::Expr(value)) => {
                let typed = self.expr(Some(value), Expect::default());
                if let Err(mismatch) = self.table.unify(result, typed.ty) {
                    self.too_large(mismatch, value.syntax().span());
                }
            }
            Some(FnBody::Block(block)) => self.function_block(block, result),
            Some(_) | None => {}
        }
    }

    fn function_block(&mut self, body: Block<'a>, result: Type) {
        let outer = self.body.replace(Body {
            result,
            returned: false,
        });
        self.block(Some(body));
        if self.body.is_some_and(|inner| !inner.returned)
            && let Err(mismatch) = self.table.unify(result, TypeTable::nothing())
        {
            // A function with no `return` gives no value, which can't fail to fit a new type.
            self.too_large(mismatch, body.syntax().span());
        }
        self.body = outer;
    }

    /// The type a parameter's `: name` names, or a new variable without one.
    fn param_type(&mut self, written: Option<chartscript_syntax::SyntaxToken<'a>>) -> Type {
        let Some(name) = written else {
            return self.table.var(false);
        };
        if let Some(ty) = type_named(name.text()) {
            return TypeTable::value(ty);
        }
        let suggestion = match name.text() {
            "float" | "int" | "series" | "simple" | "integer" | "double" => Some("number"),
            "string" | "str" => Some("text"),
            "boolean" => Some("bool"),
            "colour" => Some("color"),
            _ => None,
        };
        self.type_error(name.span(), TypeError::UnknownType { suggestion });
        TypeTable::unknown()
    }

    /// An input, which takes the type of its default (LANGUAGE.md §6).
    fn input(&mut self, input: InputDecl<'a>) {
        let default = input.default().and_then(InputDefault::value);
        let typed = self.expr(default, RISK_ALLOWED);
        let limits = [
            input.from().and_then(InputFrom::value),
            input.to().and_then(InputTo::value),
            input.step().and_then(InputStep::value),
        ];
        let choices = input.choices().into_iter().flat_map(InputChoices::values);
        for limit in limits.into_iter().flatten().chain(choices) {
            self.expr(Some(limit), RISK_ALLOWED);
        }
        let constant = default.is_some_and(is_literal);
        self.declare(
            input.syntax().id(),
            Typed {
                ty: typed.ty,
                constant,
            },
        );
    }

    /// The value type `ty` is, if it's one.
    pub(super) fn value_type(&self, ty: Type) -> Option<ValueType> {
        if let super::table::Slot::Value(value) = self.table.slot(ty) {
            Some(*value)
        } else {
            None
        }
    }

    /// Gives the declaration `node` makes its type.
    pub(super) fn declare(&mut self, node: NodeId, typed: Typed) {
        let Some(id) = self.names.declared_by(node) else {
            return;
        };
        let index = usize::try_from(id.get()).unwrap_or(usize::MAX);
        if let Some(slot) = self.declarations.get_mut(index) {
            *slot = Some(typed);
        }
    }

    /// The type of the declaration `id`, if the walk has reached it.
    pub(super) fn declared(&self, id: DeclarationId) -> Option<Typed> {
        let index = usize::try_from(id.get()).ok()?;
        self.declarations.get(index).copied().flatten()
    }

    pub(super) fn record_type(&mut self, node: NodeId, ty: Type) {
        self.expressions.push((node, ty));
    }

    pub(super) fn type_error(&mut self, span: Span, error: TypeError) {
        self.errors.push(CheckError {
            span,
            kind: CheckErrorKind::Type(error),
        });
    }

    /// Reports a mismatch from unifying two types where a record grew too large.
    pub(super) fn too_large(&mut self, mismatch: Mismatch, span: Span) -> bool {
        if mismatch == Mismatch::TooLarge {
            self.type_error(span, TypeError::RecordTooLarge);
            return true;
        }
        false
    }

    /// The checks that need every type: constants' names, and fields read before their record
    /// was known. Then the errors in source order, the first `MAX_ERRORS` of them.
    fn finish(mut self) -> Types {
        self.check_constant_names();
        for (record, span) in core::mem::take(&mut self.records) {
            if self.table.field_count(record).is_none() {
                self.type_error(span, TypeError::RecordTooLarge);
            }
        }
        let missing = core::mem::take(&mut self.table.missing_fields);
        for (span, field, ty) in missing {
            let found = self.table.describe(ty);
            let error = TypeError::NoField {
                field,
                found,
                suggestion: None,
            };
            self.type_error(span, error);
        }
        self.table.settle();
        self.errors.sort_by_key(|error| error.span.start);
        let more_errors = self.errors.len().saturating_sub(MAX_ERRORS);
        self.errors.truncate(MAX_ERRORS);
        self.expressions.sort_by_key(|(node, _)| *node);
        self.expressions.dedup_by_key(|(node, _)| *node);
        self.constants.sort_by_key(|(node, _)| *node);
        Types {
            table: self.table,
            expressions: self.expressions,
            declarations: self
                .declarations
                .into_iter()
                .map(|declared| declared.map(|typed| typed.ty))
                .collect(),
            constants: self.constants,
            errors: self.errors,
            more_errors,
        }
    }

    /// ADR 0004: a script may name its own value after a constant, unless the value is of the
    /// constant's type.
    fn check_constant_names(&mut self) {
        let source = self.tree.source();
        for (index, declaration) in self.names.declarations().iter().enumerate() {
            let named_value = matches!(
                declaration.kind,
                DeclarationKind::Let
                    | DeclarationKind::State
                    | DeclarationKind::Input
                    | DeclarationKind::Parameter
                    | DeclarationKind::LoopVariable
            );
            let Some(Some(typed)) = self.declarations.get(index).copied() else {
                continue;
            };
            let name = declaration.name.text(source);
            let Some(constant) = constant_named(name, self.version) else {
                continue;
            };
            let BuiltinKind::Constant(ty) = constant.kind else {
                continue;
            };
            if named_value && self.table.is(typed.ty, ty.value_type()) {
                let error = TypeError::ConstantName { builtin: constant };
                self.type_error(declaration.name, error);
            }
        }
    }
}

/// An input's default, limits and choices may hold a multiple of the stop (ADR 0020), and so may
/// an argument the checker can't match to a parameter yet (#15).
pub(super) const RISK_ALLOWED: Expect = Expect {
    ty: None,
    risk: true,
};

/// The constant named `name`, if there is one.
pub(super) fn constant_named(name: &str, version: LanguageVersion) -> Option<&'static Builtin> {
    builtin(name, version).filter(|found| matches!(found.kind, BuiltinKind::Constant(_)))
}

/// The value type a parameter's `: name` names (LANGUAGE.md §5).
fn type_named(name: &str) -> Option<ValueType> {
    let ty = match name {
        "number" => ValueType::Number,
        "bool" => ValueType::Bool,
        "text" => ValueType::Text,
        "color" => ValueType::Color,
        "dash" => ValueType::Dash,
        "kind" => ValueType::Kind,
        "shape" => ValueType::Shape,
        "place" => ValueType::Place,
        "side" => ValueType::Side,
        "timeframe" => ValueType::Timeframe,
        "fraction" => ValueType::Fraction,
        "risk" => ValueType::Risk,
        "symbol" => ValueType::Symbol,
        _ => return None,
    };
    Some(ty)
}

/// The operator a compound assignment applies: `+` for `+=`.
const fn compound_operator(op: AssignOp) -> Operator {
    match op {
        AssignOp::Subtract => Operator::Subtract,
        AssignOp::Multiply => Operator::Multiply,
        AssignOp::Divide => Operator::Divide,
        AssignOp::Add | AssignOp::Assign | _ => Operator::Add,
    }
}

/// The span of an expression, or an empty one at the start if it's missing.
pub(super) fn span_of(expr: Option<Expr<'_>>) -> Span {
    expr.map_or(Span::new(0, 0), |found| found.syntax().span())
}

/// Whether `expr` is a literal, or `-` before a number literal.
fn is_literal(expr: Expr<'_>) -> bool {
    match expr {
        Expr::Literal(literal) => literal
            .token()
            .is_some_and(|token| token.kind() != SyntaxKind::NaKw),
        Expr::Unary(unary) => {
            unary.op() == Some(UnaryOp::Negate) && unary.operand().is_some_and(is_literal)
        }
        Expr::Binary(_)
        | Expr::IsNa(_)
        | Expr::If(_)
        | Expr::Postfix(_)
        | Expr::Paren(_)
        | Expr::Name(_)
        | Expr::Text(_)
        | _ => false,
    }
}
