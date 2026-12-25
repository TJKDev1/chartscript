//! The walk that checks types: the script's items and statements, in source order.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AssignOp, AssignStmt, AstNode, Block, Expr, FnBody, FnDecl, ForStmt, Header, IfStmt,
    InputChoices, InputDecl, InputDefault, InputFrom, InputStep, InputTo, Item, Placement,
    PostfixExpr, Script, Stmt, Suffix, TextPart, UnaryOp,
};
use chartscript_syntax::{LanguageVersion, NodeId, Span, SyntaxKind, SyntaxToken, SyntaxTree};

use super::calls::{Callee, builtin_param_name, not_a_method_call};
use super::expressions::{BinaryOperator, Spanned};
use super::settings::{RecordHistory, has_history, record_history};
use super::table::{Mismatch, Slot, TypeTable};
use super::{BuiltinParam, Type, Types};
use crate::builtins::{Builtin, BuiltinKind, Param, TYPE_KEYWORDS, ValueType, builtin};
use crate::errors::{
    CheckError, CheckErrorKind, InputPart, KeptErrors, Keyword, Operator, TypeError, TypeName,
    WrittenAs,
};
use crate::kept::Kept;
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::walk::is_broken;
use crate::work::{Counted as _, count_steps};
use crate::written::{is_literal, plain_name};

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

/// A function the script declares: its parameters, which every call shares, and what it returns.
pub(super) struct Function<'a> {
    pub(super) callee: Rc<Callee<'a>>,
    pub(super) result: Type,
}

/// The function whose body the walk is in.
#[derive(Clone, Copy, Debug)]
struct Body {
    result: Type,
    returned: bool,
}

/// A rule that only a value's type decides. A type that isn't known yet follows it, because an assignment or a call
/// further down can still make it anything. So `finish` checks the rule again once the whole script is read, and once
/// more after [`settle`](Checker::settle).
#[derive(Clone, Copy, Debug)]
pub(super) enum Rule {
    /// A record's field holds no list.
    NoListInRecord,
    /// A list, whose items are of type `items`, holds no lists.
    NoListInList { items: Type },
    /// The item that `method` gives such a list is no setting, and no record with one (ADR 0005).
    NoSettingAsItem { method: &'static str, items: Type },
    /// The same for the items of a new list, whatever says what they are.
    NoSettingInList,
    /// The `parameter` of the built-in `function` keeps the value's history, which a list has none of.
    NoListAsSeries {
        function: &'static str,
        parameter: &'static str,
    },
    /// A list isn't assigned after its declaration.
    NoListAssigned,
    /// `{…}` in text prints it: a number, text, a bool or a timeframe.
    Prints,
    /// `==` and `!=` compare it: anything but a record or a list.
    Compares(Operator),
    /// The parameter `param` of `builtin` takes it: a value of any of `types`.
    OneOf {
        builtin: &'static Builtin,
        param: &'static Param,
        types: &'static [ValueType],
    },
    /// It's called, which no value can be. If it's a field that a list doesn't have, that's an error of its own.
    Called,
}

/// Whether a value follows a [`Rule`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Follows,
    Breaks,
    /// Its type isn't known yet, or that of one of its fields.
    Open,
}

/// Where a call is: on its own line, where it may give no value, or where its value is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Statement,
    Value,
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
    /// Each argument matched to a built-in's parameter, by its `Arg` node.
    pub(super) parameters: Vec<(NodeId, BuiltinParam)>,
    /// Each record the script builds, and the call that builds it. A variable in one, bound or
    /// settled later, can make it larger, so `finish` checks each again.
    pub(super) records: Vec<(Type, Span)>,
    /// The rules to check again once the whole script is read, and once more after [`settle`](Self::settle), each with a
    /// value's type and place.
    undecided: Vec<(Rule, Type, Span)>,
    /// The type of the items of each `list(…)`, and the call.
    pub(super) new_lists: Vec<(Type, Span)>,
    /// The type of the items of each list that was given a wrong one, which has its error.
    refused_items: Vec<Type>,
    /// The argument that fixed the type of each parameter with no written type, by the
    /// parameter's type.
    pub(super) fixed_by: BTreeMap<Type, Span>,
    pub(super) errors: KeptErrors,
    body: Option<Body>,
    /// The lists that the `for`s around the walk go over by name.
    looped_over: BTreeSet<DeclarationId>,
    /// Whether the script starts `in pane`, where a `label` needs `at:`.
    pub(super) in_pane: bool,
}

impl<'a> Checker<'a> {
    pub(super) fn new(tree: &'a SyntaxTree, names: &'a Names) -> Self {
        Self {
            tree,
            names,
            version: tree.rules_version(),
            table: TypeTable::new(),
            declarations: core::iter::repeat_n(None, names.declarations().len()).collect(),
            functions: BTreeMap::new(),
            expressions: Vec::new(),
            constants: Vec::new(),
            parameters: Vec::new(),
            records: Vec::new(),
            undecided: Vec::new(),
            new_lists: Vec::new(),
            refused_items: Vec::new(),
            fixed_by: BTreeMap::new(),
            errors: KeptErrors::default(),
            body: None,
            looped_over: BTreeSet::new(),
            in_pane: false,
        }
    }

    pub(super) fn run(mut self) -> Types {
        if let Some(script) = Script::cast(self.tree.root()) {
            let placement = match script.header() {
                Some(Header::Indicator(header)) => header.placement(),
                Some(Header::Strategy(header)) => header.placement(),
                Some(_) | None => None,
            };
            self.in_pane = placement
                .and_then(Placement::target)
                .is_some_and(|target| target.text() == "pane");
            if let Some(header) = script.header() {
                self.header(header);
            }
            for item in script.items().counted() {
                self.item(item);
            }
        }
        self.check_text_lengths();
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
                for input in group.inputs().counted() {
                    if !self.is_broken(input.syntax().id()) {
                        self.input(input);
                    }
                }
            }
            Item::Stmt(statement) => self.statement(statement),
            _ => {}
        }
    }

    pub(super) fn is_broken(&self, node: NodeId) -> bool {
        is_broken(self.tree, node)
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
        for statement in block.iter().flat_map(|inner| inner.statements()).counted() {
            self.statement(statement);
        }
    }

    fn if_statement(&mut self, statement: IfStmt<'a>) {
        for branch in statement.branches().counted() {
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
            self.type_error_with(span_of(condition), |table, kept| {
                let found = table.describe(typed.ty, kept);
                TypeError::ConditionNotBool { keyword, found }
            });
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
            self.range_end(statement.range_start());
            self.range_end(statement.range_end());
            TypeTable::value(ValueType::Number)
        } else {
            self.list_items(statement.list())
        };
        self.declare(statement.syntax().id(), Typed::of(variable));
        let list = statement
            .list()
            .and_then(|value| self.declared_by_name(value));
        // If a `for` around this one goes over the same list, it's that one's to take out again.
        let added = list.filter(|(id, _)| self.looped_over.insert(*id));
        self.block(statement.block());
        if let Some((id, _)) = added {
            self.looped_over.remove(&id);
        }
    }

    /// Checks that `method`, called on `list`, may change it, for a method that changes a list (GRAMMAR.md §5,
    /// ADR 0017).
    pub(super) fn check_list_change(&mut self, list: Option<Expr<'a>>, method: SyntaxToken<'a>) {
        let Some((id, name)) = list.and_then(|value| self.declared_by_name(value)) else {
            self.type_error(method.span(), TypeError::ListNotDeclared);
            return;
        };
        match self
            .names
            .declaration(id)
            .map(|declaration| declaration.kind)
        {
            Some(DeclarationKind::Let | DeclarationKind::State) => {
                if self.looped_over.contains(&id) {
                    self.type_error(name, TypeError::ListChangedInItsLoop);
                }
            }
            Some(DeclarationKind::Parameter) => {
                self.type_error(name, TypeError::ListParameterChanged);
            }
            Some(
                DeclarationKind::Input
                | DeclarationKind::Function
                | DeclarationKind::LoopVariable
                | DeclarationKind::Library,
            )
            | None => self.type_error(method.span(), TypeError::ListNotDeclared),
        }
    }

    /// The declaration that `value` names, in brackets or not, and the name.
    fn declared_by_name(&self, value: Expr<'a>) -> Option<(DeclarationId, Span)> {
        let name = plain_name(value)?.syntax();
        match self.names.resolution(name.id())? {
            Resolution::Declared(id) => Some((id, name.span())),
            Resolution::Builtin(_) | Resolution::Unresolved => None,
        }
    }

    /// Checks an end of the range `for` goes over is a number.
    fn range_end(&mut self, end: Option<Expr<'a>>) {
        let typed = self.expr(end, Expect::default());
        if !self.accepts(typed.ty, ValueType::Number) {
            self.type_error_with(span_of(end), |table, kept| {
                let found = table.describe(typed.ty, kept);
                TypeError::RangeEndNotNumber { found }
            });
        }
    }

    /// The type of the items of the list `for` goes over.
    fn list_items(&mut self, list: Option<Expr<'a>>) -> Type {
        let typed = self.expr(list, Expect::default());
        if let Some(item) = self.item_of(typed.ty) {
            return item;
        }
        if !self.table.is_unknown(typed.ty) {
            self.type_error_with(span_of(list), |table, kept| {
                let found = table.describe(typed.ty, kept);
                TypeError::ForOverNonList { found }
            });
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
        if let Slot::List(item) = self.table.slot(ty) {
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
        if self.table.unify(body.result, typed.ty).is_err() {
            self.type_error_with(span_of(value), |table, kept| TypeError::ReturnTypeDiffers {
                returns: table.describe(body.result, kept),
                found: table.describe(typed.ty, kept),
            });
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
        if self.breaks_now(Rule::NoListAssigned, holds, target_span) {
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
                let left = Spanned {
                    typed: Typed::of(holds),
                    span: target_span,
                };
                let right = Spanned {
                    typed: self.expr(value, Expect::default()),
                    span: span_of(value),
                };
                self.arithmetic(compound_operator(op), left, right)
            }
        };
        if self.table.unify(holds, found.ty).is_err() {
            self.type_error_with(span_of(value), |table, kept| TypeError::AssignedType {
                name: kept.copy(target.name().map_or("", |token| token.text())),
                holds: table.describe(holds, kept),
                found: table.describe(found.ty, kept),
            });
        } else {
            self.breaks(Rule::NoListAssigned, holds, target_span);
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

    /// Reports the value of type `ty` at `span` if it breaks `rule`, and says whether it does. If its type isn't known
    /// yet, `finish` looks at it again.
    ///
    /// Where another check of the same value can fail, use [`breaks_now`](Self::breaks_now) before it and this after
    /// it, so that one mistake gives one error.
    pub(super) fn breaks(&mut self, rule: Rule, ty: Type, span: Span) -> bool {
        if self.verdict(rule, ty) == Verdict::Open {
            self.undecided.push((rule, ty, span));
        }
        self.breaks_now(rule, ty, span)
    }

    /// The same, but a type that isn't known yet isn't looked at again.
    pub(super) fn breaks_now(&mut self, rule: Rule, ty: Type, span: Span) -> bool {
        let breaks = self.verdict(rule, ty) == Verdict::Breaks;
        if breaks {
            self.report_broken(rule, ty, span);
        }
        breaks
    }

    /// Whether a value of type `ty` follows `rule`. One of an unknown type does, because it has an error already.
    fn verdict(&self, rule: Rule, ty: Type) -> Verdict {
        let slot = self.table.slot(ty);
        let follows = match (rule, slot) {
            (_, Slot::Var { .. }) => return Verdict::Open,
            (_, Slot::Unknown) => true,
            (
                Rule::NoListInRecord
                | Rule::NoListInList { .. }
                | Rule::NoListAsSeries { .. }
                | Rule::NoListAssigned,
                _,
            ) => !matches!(slot, Slot::List(_)),
            (Rule::NoSettingAsItem { .. } | Rule::NoSettingInList, Slot::Value(value)) => {
                has_history(*value)
            }
            (Rule::NoSettingAsItem { .. } | Rule::NoSettingInList, Slot::Record(_)) => {
                match record_history(&self.table, ty) {
                    RecordHistory::Kept { is_open: true, .. } => return Verdict::Open,
                    RecordHistory::Kept { .. } | RecordHistory::TooLarge => true,
                    RecordHistory::Setting(_) => false,
                }
            }
            // A list there breaks a rule of its own.
            (Rule::NoSettingAsItem { .. } | Rule::NoSettingInList, _) => true,
            (Rule::Prints, _) => matches!(
                slot,
                Slot::Value(
                    ValueType::Number | ValueType::Text | ValueType::Bool | ValueType::Timeframe
                )
            ),
            (Rule::Compares(_), _) => !matches!(slot, Slot::Record(_) | Slot::List(_)),
            (Rule::OneOf { types, .. }, Slot::Value(value)) => types.contains(value),
            (Rule::OneOf { .. } | Rule::Called, _) => false,
        };
        if follows {
            Verdict::Follows
        } else {
            Verdict::Breaks
        }
    }

    fn report_broken(&mut self, rule: Rule, ty: Type, span: Span) {
        self.type_error_with(span, |table, kept| match rule {
            Rule::NoListInRecord => TypeError::ListInRecord,
            Rule::NoListInList { .. } => TypeError::ListInList,
            Rule::NoListAsSeries {
                function,
                parameter,
            } => TypeError::ListAsSeries {
                function: kept.copy(function),
                parameter: kept.copy(parameter),
            },
            Rule::NoListAssigned => TypeError::ListAssigned,
            Rule::NoSettingAsItem { method, .. } => match setting_in(table, ty) {
                (None, found) => TypeError::SettingInList { method, found },
                (Some(field), found) => TypeError::RecordWithSettingInList {
                    method,
                    field: kept.copy(&field),
                    found,
                },
            },
            Rule::NoSettingInList => match setting_in(table, ty) {
                (None, found) => TypeError::ListOfSettings { found },
                (Some(field), found) => TypeError::ListOfRecordsWithSetting {
                    field: kept.copy(&field),
                    found,
                },
            },
            Rule::OneOf {
                builtin,
                param,
                types,
            } => TypeError::ArgumentType {
                function: kept.copy(builtin.name),
                parameter: builtin_param_name(param, kept),
                expected: TypeName::OneOf(types),
                found: table.describe(ty, kept),
            },
            Rule::Called => TypeError::NotCallable {
                found: table.describe(ty, kept),
            },
            Rule::Prints => TypeError::NotPrintable {
                found: table.describe(ty, kept),
            },
            Rule::Compares(operator) => TypeError::NotComparable {
                operator,
                found: table.describe(ty, kept),
            },
        });
    }

    /// Checks what [`breaks`](Self::breaks) couldn't decide, now that everything the script says is known. A rule on a
    /// type that nothing says waits for [`settle`](Self::settle). Then the items of each new list, which can turn out
    /// to be lists or settings without a `push` or a `set` that says so, as when an item that was read is used as one.
    fn check_undecided(&mut self) {
        let refused = core::mem::take(&mut self.refused_items);
        // Two lists that a script uses as one share the type of their items.
        let mut checked: BTreeSet<Type> = refused
            .into_iter()
            .map(|items| self.table.find(items))
            .counted()
            .collect();
        for (rule, ty, span) in core::mem::take(&mut self.undecided).into_iter().counted() {
            if self.verdict(rule, ty) == Verdict::Open {
                match rule {
                    // No type makes this right, so it needn't be known.
                    Rule::Called => self.report_broken(rule, ty, span),
                    Rule::Prints | Rule::Compares(_) | Rule::OneOf { .. } => {
                        self.undecided.push((rule, ty, span));
                    }
                    // Settling makes no list and no setting. A setting read from an item is an error of its new list,
                    // below.
                    Rule::NoListInRecord
                    | Rule::NoListInList { .. }
                    | Rule::NoSettingAsItem { .. }
                    | Rule::NoSettingInList
                    | Rule::NoListAsSeries { .. }
                    | Rule::NoListAssigned => {}
                }
            } else if self.breaks_now(rule, ty, span)
                && let Rule::NoListInList { items } | Rule::NoSettingAsItem { items, .. } = rule
            {
                checked.insert(self.table.find(items));
            }
        }
        for (items, span) in core::mem::take(&mut self.new_lists).into_iter().counted() {
            // Its first list says it for all that share the type.
            if checked.insert(self.table.find(items)) {
                let _ = self.breaks_now(Rule::NoListInList { items }, items, span)
                    || self.breaks_now(Rule::NoSettingInList, items, span)
                    || self.reads_wrong_field(items, span);
            }
        }
    }

    /// Reports the new list at `span` if nothing says what its items are, of type `items`, but the script reads a field
    /// of them that no item can have: a setting or a list.
    fn reads_wrong_field(&mut self, items: Type, span: Span) -> bool {
        if !self.table.is_var(items) {
            return false;
        }
        let rule = match record_history(&self.table, items) {
            RecordHistory::Setting(_) => Rule::NoSettingInList,
            RecordHistory::Kept {
                holds_list: true, ..
            } => Rule::NoListInRecord,
            RecordHistory::Kept { .. } | RecordHistory::TooLarge => return false,
        };
        self.report_broken(rule, items, span);
        true
    }

    /// Settles the types that nothing in the script says, each as a number or a record of numbers and records, and
    /// checks what depends on them: the rules still undecided, and the size of the records that hold one.
    fn settle(&mut self) {
        if let Some(span) = self.table.settle() {
            self.type_error(span, TypeError::RecordTooLarge);
        }
        self.check_record_sizes();
        for (rule, ty, span) in core::mem::take(&mut self.undecided).into_iter().counted() {
            self.breaks_now(rule, ty, span);
        }
    }

    /// Reports each record that's too large, and keeps the others to check again.
    fn check_record_sizes(&mut self) {
        let mut fitting = Vec::new();
        for (record, span) in core::mem::take(&mut self.records).into_iter().counted() {
            if self.table.field_count(record).is_some() {
                fitting.push((record, span));
            } else {
                self.type_error(span, TypeError::RecordTooLarge);
            }
        }
        self.records = fitting;
    }

    /// What a value of type `ty` gives that had to have a history. A setting has none, which is an error of its own, so
    /// what comes of it isn't known.
    pub(super) fn with_history(&self, ty: Type) -> Type {
        match self.table.slot(ty) {
            Slot::Value(value) if !has_history(*value) => TypeTable::unknown(),
            Slot::Value(_)
            | Slot::Record(_)
            | Slot::List(_)
            | Slot::Nothing
            | Slot::Unknown
            | Slot::Var { .. }
            | Slot::Link(_) => ty,
        }
    }

    /// Checks `typed`, an item that `method` gives a list whose items are of type `items`. A wrong one doesn't say what
    /// the list holds.
    pub(super) fn check_item(
        &mut self,
        typed: Typed,
        items: Type,
        span: Span,
        method: &'static str,
    ) {
        let rules = [
            Rule::NoListInList { items },
            Rule::NoSettingAsItem { method, items },
        ];
        if rules
            .iter()
            .any(|rule| self.breaks_now(*rule, typed.ty, span))
        {
            self.refused_items.push(items);
            return;
        }
        if let Err(mismatch) = self.table.unify(items, typed.ty) {
            self.refused_items.push(items);
            if !self.report_if_too_large(mismatch, span) {
                self.type_error_with(span, |table, kept| TypeError::ListItemType {
                    holds: table.describe(items, kept),
                    found: table.describe(typed.ty, kept),
                });
            }
            return;
        }
        for rule in rules {
            if self.breaks(rule, typed.ty, span) {
                self.refused_items.push(items);
                return;
            }
        }
    }

    /// A call on its own line: it must give no value (LANGUAGE.md §7).
    fn call_statement(&mut self, expr: Option<Expr<'a>>) {
        let Some(Expr::Postfix(call)) = expr else {
            self.expr(expr, Expect::default());
            return;
        };
        let typed = self.postfix(call, Place::Statement);
        let silent = matches!(self.table.slot(typed.ty), Slot::Nothing | Slot::Unknown);
        if !silent {
            self.type_error(call.syntax().span(), TypeError::UnusedValue);
        }
    }

    fn function(&mut self, function: FnDecl<'a>) {
        let node = function.syntax().id();
        let name = function.name();
        let params: Vec<(&'a str, Type)> = function
            .params()
            .counted()
            .map(|param| {
                let ty = self.param_type(param.type_name());
                self.declare(param.syntax().id(), Typed::of(ty));
                (param.name().map_or("", |token| token.text()), ty)
            })
            .collect();
        let result = self.table.var(false);
        if let Some(id) = self.names.declared_by(node) {
            let callee = Callee::declared(name.map_or("", |token| token.text()), &params);
            let declared = Function {
                callee: Rc::new(callee),
                result,
            };
            self.functions.insert(id, declared);
        }
        self.declare(node, Typed::of(result));
        match function.body() {
            Some(FnBody::Expr(value)) => {
                let typed = self.expr(Some(value), Expect::default());
                if let Err(mismatch) = self.table.unify(result, typed.ty) {
                    self.report_if_too_large(mismatch, value.syntax().span());
                }
            }
            Some(FnBody::Block(block)) => {
                let span = name.map_or_else(|| function.syntax().span(), SyntaxToken::span);
                self.function_block(block, result, span);
            }
            Some(_) | None => {}
        }
    }

    /// A function's body in braces. `name` is the function's name, where an error for a `return`
    /// missing on some path points.
    fn function_block(&mut self, body: Block<'a>, result: Type, name: Span) {
        let outer = self.body.replace(Body {
            result,
            returned: false,
        });
        self.block(Some(body));
        let returned = self.body.is_some_and(|inner| inner.returned);
        if !returned {
            // A function with no `return` gives no value. If a statement in it was skipped, that
            // one may be the `return`, so its calls get no error (GRAMMAR.md §7).
            let gives = if self.holds_skipped(body) {
                TypeTable::unknown()
            } else {
                TypeTable::nothing()
            };
            // Neither can fail to fit a new type.
            if let Err(mismatch) = self.table.unify(result, gives) {
                self.report_if_too_large(mismatch, body.syntax().span());
            }
        }
        // LANGUAGE.md §5: a function that returns a value returns one on every path.
        if returned && !self.always_returns(body) {
            self.type_error(name, TypeError::NotEveryPathReturns);
        }
        self.body = outer;
    }

    /// Whether `block` holds a statement the walk skipped, at any depth: one with a syntax error,
    /// or a line that reads as no statement.
    fn holds_skipped(&self, block: Block<'a>) -> bool {
        let id = block.syntax().id();
        let end = usize::try_from(id.get())
            .ok()
            .and_then(|index| self.tree.nodes().get(index))
            .map_or(0, |node| node.subtree_end);
        // Both are in pre-order, so the first one after the block's own node is inside it or none
        // is.
        let broken = self.tree.broken_statements();
        let next = broken.partition_point(|statement| *statement <= id);
        broken
            .get(next)
            .is_some_and(|statement| statement.get() < end)
    }

    /// Whether every path through `block` ends in a `return`: a `return`, or an `if` with an
    /// `else` whose every branch always returns. A statement with a syntax error, or a line that
    /// reads as no statement, counts as one that returns, so it gives no second error.
    fn always_returns(&self, block: Block<'a>) -> bool {
        block.syntax().children().counted().any(|child| {
            if self.is_broken(child.id()) {
                return true;
            }
            let Some(Stmt::If(choice)) = Stmt::cast(child) else {
                return child.kind() == SyntaxKind::ReturnStmt;
            };
            let returns = |inner: Option<Block<'a>>| inner.is_some_and(|b| self.always_returns(b));
            choice
                .branches()
                .counted()
                .all(|branch| returns(branch.block()))
                && choice
                    .else_branch()
                    .is_some_and(|otherwise| returns(otherwise.block()))
        })
    }

    /// The type a parameter's `: name` names, or a new variable without one.
    fn param_type(&mut self, written: Option<SyntaxToken<'a>>) -> Type {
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

    fn input(&mut self, input: InputDecl<'a>) {
        let default = input.default().and_then(InputDefault::value);
        let typed = if default.is_some_and(|written| is_written_out(written, self.version)) {
            self.expr(default, RISK_ALLOWED)
        } else {
            // Its parts aren't checked, so the one mistake gives one error. A default that's an
            // unknown name has one already.
            if default.is_some_and(|value| !self.is_unresolved(value)) {
                self.type_error(span_of(default), TypeError::InputDefaultNotWrittenOut);
            }
            Typed::unknown()
        };
        let bounds = [
            (InputPart::From, input.from().and_then(InputFrom::value)),
            (InputPart::To, input.to().and_then(InputTo::value)),
            (InputPart::Step, input.step().and_then(InputStep::value)),
        ];
        let choices = input.choices().into_iter().flat_map(InputChoices::values);
        let mut parts = bounds
            .into_iter()
            .filter_map(|(part, value)| Some((part, value?)))
            .chain(choices.map(|choice| (InputPart::Choice, choice)))
            .counted();
        if default.is_some_and(is_bar_field) {
            if let Some((_, first)) = parts.next() {
                self.type_error(first.syntax().span(), TypeError::InputFieldHasNoLimits);
            }
        } else {
            // An input with no range or choices gets one error, at the first.
            let mut reported = false;
            for (part, value) in parts {
                self.input_limit(typed.ty, part, value, &mut reported);
            }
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

    /// Whether `value` is a name that means nothing.
    fn is_unresolved(&self, value: Expr<'a>) -> bool {
        let Expr::Name(name) = value else {
            return false;
        };
        self.names.resolution(name.syntax().id()) == Some(Resolution::Unresolved)
    }

    /// Checks an input's bound, step or choice is written out and has the type of its default,
    /// `input`. A number, a fraction or a risk input has a range, and a number, a text or a risk
    /// input choices. A part with an error gets no type, so no later pass gives it a second one.
    fn input_limit(&mut self, input: Type, part: InputPart, value: Expr<'a>, reported: &mut bool) {
        if self.table.is_unknown(input) {
            return;
        }
        let span = value.syntax().span();
        let input_type = self.value_type(input);
        let allowed = match part {
            // Every input has a default, which gives its type.
            InputPart::Default => true,
            InputPart::Choice => matches!(
                input_type,
                Some(ValueType::Number | ValueType::Text | ValueType::Risk)
            ),
            InputPart::From | InputPart::To | InputPart::Step => matches!(
                input_type,
                Some(ValueType::Number | ValueType::Fraction | ValueType::Risk)
            ),
        };
        match input_type {
            Some(expected) if allowed && !is_written_part(value) => {
                let error = TypeError::InputPartNotWrittenOut {
                    part,
                    input: expected,
                };
                self.type_error(span, error);
            }
            Some(expected) if allowed => {
                let typed = self.expr(Some(value), RISK_ALLOWED);
                if !self.accepts(typed.ty, expected) {
                    let written = if is_number_literal(value) {
                        WrittenAs::Number
                    } else {
                        WrittenAs::Other
                    };
                    self.type_error_with(span, |table, kept| TypeError::InputLimitType {
                        part,
                        input: expected,
                        found: table.describe(typed.ty, kept),
                        written,
                    });
                }
            }
            Some(_) | None if *reported => {}
            Some(has_none) => {
                *reported = true;
                let error = if part == InputPart::Choice {
                    TypeError::InputHasNoChoices { input: has_none }
                } else {
                    TypeError::InputHasNoRange { input: has_none }
                };
                self.type_error(span, error);
            }
            None => {}
        }
    }

    /// The value type `ty` is, if it's one.
    pub(super) fn value_type(&self, ty: Type) -> Option<ValueType> {
        if let Slot::Value(value) = self.table.slot(ty) {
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
        if let Some(slot) = self.declarations.get_mut(id.index()) {
            *slot = Some(typed);
        }
    }

    /// The type of the declaration `id`, if the walk has reached it.
    pub(super) fn declared(&self, id: DeclarationId) -> Option<Typed> {
        self.declarations.get(id.index()).copied().flatten()
    }

    pub(super) fn note_expression_type(&mut self, node: NodeId, ty: Type) {
        self.expressions.push((node, ty));
    }

    /// Keeps `error` at `span` if it's among the first `MAX_ERRORS` in source order so far, and
    /// counts it otherwise.
    pub(super) fn type_error(&mut self, span: Span, kind: TypeError) {
        self.errors
            .push(CheckError::new(span, CheckErrorKind::Type(kind)));
    }

    /// Keeps the error `kind` makes at `span`, or counts it without making it. An error that names
    /// a type or quotes the script needs this one, for the [`Kept`] it gives.
    pub(super) fn type_error_with(
        &mut self,
        span: Span,
        kind: impl FnOnce(&TypeTable, &Kept) -> TypeError,
    ) {
        let table = &self.table;
        self.errors.push_with(span, |kept| {
            CheckError::new(span, CheckErrorKind::Type(kind(table, kept)))
        });
    }

    /// Reports a mismatch from unifying two types where a record grew too large.
    pub(super) fn report_if_too_large(&mut self, mismatch: Mismatch, span: Span) -> bool {
        if mismatch == Mismatch::TooLarge {
            self.type_error(span, TypeError::RecordTooLarge);
            return true;
        }
        false
    }

    /// The checks that need the whole script: constants' names, the size of records, the rules that a
    /// value whose type wasn't known yet may break, and fields read before their record was known. Then
    /// it settles the types that nothing says, and sorts the errors.
    fn finish(mut self) -> Types {
        self.check_constant_names();
        self.check_record_sizes();
        self.check_undecided();
        for (span, field, ty) in self.table.missing_fields() {
            self.errors.push_with(span, |kept| {
                let error = if let Slot::List(_) = self.table.slot(ty) {
                    not_a_method_call(field, self.version)
                } else {
                    TypeError::NoField {
                        field: kept.copy(field),
                        found: self.table.describe(ty, kept),
                        suggestion: None,
                    }
                };
                CheckError::new(span, CheckErrorKind::Type(error))
            });
        }
        self.settle();
        let (errors, more_errors) = self.errors.into_sorted();
        count_steps(
            self.expressions
                .len()
                .saturating_add(self.constants.len())
                .saturating_add(self.parameters.len()),
        );
        self.expressions.sort_by_key(|(node, _)| *node);
        self.expressions.dedup_by_key(|(node, _)| *node);
        self.constants.sort_by_key(|(node, _)| *node);
        self.parameters.sort_by_key(|(node, _)| *node);
        Types {
            table: self.table,
            expressions: self.expressions,
            declarations: self
                .declarations
                .into_iter()
                .map(|declared| declared.map(|typed| typed.ty))
                .collect(),
            constants: self.constants,
            parameters: self.parameters,
            errors,
            more_errors,
        }
    }

    /// ADR 0004: a script may name its own value after a constant, unless the value is of the
    /// constant's type.
    fn check_constant_names(&mut self) {
        let source = self.tree.source();
        for (index, declaration) in self.names.declarations().iter().counted().enumerate() {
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

/// The setting that a value of type `ty` is, or the first field of a record that's one: its names and its type.
fn setting_in(table: &TypeTable, ty: Type) -> (Option<String>, ValueType) {
    if let Slot::Value(value) = table.slot(ty) {
        return (None, *value);
    }
    match record_history(table, ty) {
        RecordHistory::Setting(setting) => (Some(setting.path.join(".")), setting.found),
        // Only a value that breaks the rule gets here.
        RecordHistory::Kept { .. } | RecordHistory::TooLarge => (None, ValueType::Dash),
    }
}

/// An input's default, limits and choices may hold a multiple of the stop (ADR 0020).
const RISK_ALLOWED: Expect = Expect {
    ty: None,
    risk: true,
};

/// The constant named `name`, if there is one.
pub(super) fn constant_named(name: &str, version: LanguageVersion) -> Option<&'static Builtin> {
    builtin(name, version).filter(|found| matches!(found.kind, BuiltinKind::Constant(_)))
}

/// The value type a parameter's `: name` names (LANGUAGE.md §5). A parameter can't be a `risk`,
/// because a multiple of the stop only goes in `take:` and `trail:` (ADR 0020).
pub(super) fn type_named(name: &str) -> Option<ValueType> {
    TYPE_KEYWORDS
        .iter()
        .find(|(keyword, ty)| *keyword == name && *ty != ValueType::Risk)
        .map(|(_, ty)| *ty)
}

/// The operator a compound assignment applies: `+` for `+=`.
const fn compound_operator(op: AssignOp) -> BinaryOperator {
    match op {
        AssignOp::Subtract => BinaryOperator::Subtract,
        AssignOp::Multiply => BinaryOperator::Multiply,
        AssignOp::Divide => BinaryOperator::Divide,
        // `=` never reaches here; the caller handles it above.
        AssignOp::Add | AssignOp::Assign | _ => BinaryOperator::Add,
    }
}

/// The span of an expression, or an empty one at the start if it's missing.
pub(super) fn span_of(expr: Option<Expr<'_>>) -> Span {
    expr.map_or(Span::new(0, 0), |found| found.syntax().span())
}

/// Whether an input's default is written out (LANGUAGE.md §6): a literal or text, a negative
/// number, a built-in constant, a bar field such as `close`, or `symbol("…")`.
fn is_written_out(default: Expr<'_>, version: LanguageVersion) -> bool {
    if is_written_part(default) || is_bar_field(default) {
        return true;
    }
    match default {
        Expr::Name(name) => name.name().is_some_and(|token| {
            builtin(token.text(), version)
                .is_some_and(|found| matches!(found.kind, BuiltinKind::Constant(_)))
        }),
        Expr::Postfix(call) => is_symbol_call(call),
        Expr::Binary(_)
        | Expr::Unary(_)
        | Expr::IsNa(_)
        | Expr::If(_)
        | Expr::Paren(_)
        | Expr::Literal(_)
        | Expr::Text(_)
        | _ => false,
    }
}

/// Whether an input's bound, step or choice, or a header's option, is written out (LANGUAGE.md §2
/// and §6): a literal, a negative number, or text without a `{…}`.
pub(super) fn is_written_part(value: Expr<'_>) -> bool {
    match value {
        Expr::Text(text) => text
            .parts()
            .counted()
            .all(|part| matches!(part, TextPart::Chunk(_))),
        Expr::Binary(_)
        | Expr::Unary(_)
        | Expr::IsNa(_)
        | Expr::If(_)
        | Expr::Postfix(_)
        | Expr::Paren(_)
        | Expr::Name(_)
        | Expr::Literal(_)
        | _ => is_literal(value),
    }
}

/// Whether an input's `default` is a bar field, which lets the user pick another one.
fn is_bar_field(default: Expr<'_>) -> bool {
    let Expr::Name(name) = default else {
        return false;
    };
    name.name()
        .is_some_and(|token| BAR_FIELDS.contains(&token.text()))
}

/// The bar fields an input may take as its default, which let the user pick a column.
const BAR_FIELDS: [&str; 8] = [
    "open", "high", "low", "close", "volume", "hl2", "hlc3", "ohlc4",
];

/// Whether `call` is `symbol("…")`.
fn is_symbol_call(call: PostfixExpr<'_>) -> bool {
    let named_symbol = matches!(call.base(), Some(Expr::Name(name))
        if name.name().is_some_and(|token| token.text() == "symbol"));
    let suffixes: Vec<_> = call.suffixes().collect();
    let one_call = matches!(suffixes.as_slice(), [Suffix::Call(_)]);
    named_symbol && one_call
}

/// Whether `expr` is a number, a fraction or a multiple of R written out, or `-` before one.
fn is_number_literal(expr: Expr<'_>) -> bool {
    let token = match expr {
        Expr::Literal(literal) => literal.token(),
        Expr::Unary(unary) if unary.op() == Some(UnaryOp::Negate) => {
            return unary.operand().is_some_and(is_number_literal);
        }
        Expr::Binary(_)
        | Expr::Unary(_)
        | Expr::IsNa(_)
        | Expr::If(_)
        | Expr::Postfix(_)
        | Expr::Paren(_)
        | Expr::Name(_)
        | Expr::Text(_)
        | _ => None,
    };
    token.is_some_and(|found| found.kind() == SyntaxKind::Number)
}
