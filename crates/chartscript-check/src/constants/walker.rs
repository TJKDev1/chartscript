//! The walk that checks constants, in source order.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AssignStmt, AstNode, CallSuffix, Expr, FnDecl, ForStmt, IndexSuffix, InputDecl, InputDefault,
    InputFrom, InputStep, InputTo, LetDecl, NameExpr, PostfixExpr, Suffix,
};
use chartscript_syntax::{Children, Span, SyntaxKind, SyntaxNode, SyntaxToken, SyntaxTree};

use super::fold::{Constness, FoldedValue, Folder, Origin, Rule, Value, is_whole};
use super::{Constants, Folded, FoldedConstant, InputLimits};
use crate::builtins::{Builtin, Constancy, MAX_LENGTH, Param, ParamType, ValueType};
use crate::errors::{
    CheckError, CheckErrorKind, ConstantError, ConstantUse, HistoryError, InputPart, KeptErrors,
    Sets, ValueFrom, shown,
};
use crate::history::{Depth, History};
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::placement::Placement;
use crate::types::{BuiltinParam, TypeKind, Types};
use crate::written::plain_name;

pub(super) struct Walker<'a> {
    tree: &'a SyntaxTree,
    names: &'a Names,
    types: &'a Types,
    history: &'a History,
    placement: &'a Placement,
    folder: Folder<'a>,
    /// The `let`s some statement assigns after their declaration, which aren't constants.
    assigned: BTreeSet<DeclarationId>,
    /// What the walk found in each function's body, once it's left the body.
    functions: BTreeMap<DeclarationId, Function>,
    /// The function whose body the walk is in, and what it found there so far.
    current: Option<Function>,
    values: Vec<FoldedConstant>,
    /// Each input passed as something that counts, and what the walk found about it.
    inputs: BTreeMap<DeclarationId, CountedInput>,
    errors: KeptErrors,
}

/// What the walk found in a function's body.
#[derive(Clone, Debug, Default)]
struct Function {
    /// The function's declaration, `None` if the names pass didn't declare it.
    id: Option<DeclarationId>,
    /// Its parameters in order, `None` for one the names pass didn't declare.
    params: Vec<Option<DeclarationId>>,
    /// The parameters every call passes a constant for, and why (ADR 0006).
    needs: BTreeMap<DeclarationId, Need>,
    /// The `let`s whose parameters already need constants, so a `let` read many times passes its
    /// parameters on once.
    required_lets: BTreeSet<DeclarationId>,
}

/// Why a parameter needs a constant from every call.
#[derive(Clone, Copy, Debug)]
struct Need {
    /// The first reason found, or a loop's bounds once one is found, which a `let` can't be.
    sets: Sets,
    /// The length or offset the parameter is passed on as unchanged, whose range a constant
    /// passed for it must be in.
    range: Option<ConstantUse>,
}

/// An input passed as a length, an offset, an index or a place.
#[derive(Clone, Copy, Debug)]
struct CountedInput {
    limits: InputLimits,
    /// Whether it has an error already, so each input gets one at most.
    reported: Reported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reported {
    Yes,
    No,
}

/// What a constant counts, for the checks on its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Counts {
    /// A whole number from `from` to [`MAX_LENGTH`].
    Length { from: u32 },
    /// A whole number.
    Offset,
    /// A whole number, 0 or more, and an `na` gives the type's empty value.
    Place,
    /// A whole number, 0 or more, and not `na`.
    Index,
}

impl Counts {
    /// What the parameter `param` counts, if it's a constant that counts something.
    const fn of(param: &Param) -> Option<Self> {
        match param.constancy {
            Constancy::Length { from } => Some(Self::Length { from }),
            Constancy::Offset => Some(Self::Offset),
            Constancy::Place => Some(Self::Place),
            Constancy::Varies | Constancy::Constant | Constancy::LiteralOrInput => None,
        }
    }

    /// What a use of this kind takes.
    const fn limits(self) -> InputLimits {
        match self {
            Self::Length { from } => InputLimits {
                from: Some(from),
                to: Some(MAX_LENGTH),
            },
            Self::Offset => InputLimits {
                from: None,
                to: None,
            },
            Self::Place | Self::Index => InputLimits {
                from: Some(0),
                to: None,
            },
        }
    }
}

/// A function's parameter a call passes a value for: their names.
#[derive(Clone, Copy)]
struct Passed {
    function: Span,
    parameter: Span,
}

/// A value checked where it's used: the expression, its value, and where it's used.
#[derive(Clone, Copy)]
struct Checked<'a> {
    expr: Expr<'a>,
    value: f64,
    from: ValueFrom,
    counts: Counts,
    used: ConstantUse,
}

/// The value of `folded`, for the compiler.
fn folded(value: &FoldedValue) -> Folded {
    if !value.reads.is_empty() {
        return Folded::Parameters;
    }
    if value.origin == Origin::Settings {
        return Folded::Settings;
    }
    match value.value {
        Value::Number(number) if number.is_nan() => Folded::Na,
        Value::Number(number) => Folded::Number(number),
        Value::Unknown => Folded::Written,
    }
}

impl<'a> Walker<'a> {
    pub(super) fn new(
        tree: &'a SyntaxTree,
        names: &'a Names,
        types: &'a Types,
        history: &'a History,
        placement: &'a Placement,
    ) -> Self {
        Self {
            tree,
            names,
            types,
            history,
            placement,
            folder: Folder::new(tree, names),
            assigned: BTreeSet::new(),
            functions: BTreeMap::new(),
            current: None,
            values: Vec::new(),
            inputs: BTreeMap::new(),
            errors: KeptErrors::default(),
        }
    }

    /// Walks the tree in source order, with an explicit stack of the nodes open, and returns
    /// what it found.
    pub(super) fn run(mut self) -> Constants {
        self.assigned = self.assigned_names();
        let root = self.tree.root();
        let mut stack: Vec<(SyntaxNode<'a>, Children<'a>)> = Vec::from([(root, root.children())]);
        while let Some((entry, children)) = stack.last_mut() {
            let node = *entry;
            if let Some(child) = children.next() {
                if self.enter(child) {
                    stack.push((child, child.children()));
                }
            } else {
                stack.pop();
                self.leave(node);
            }
        }
        self.finish()
    }

    /// Every declaration a statement assigns, which a walk of its own finds before the main walk
    /// meets the reads above the assignment.
    fn assigned_names(&self) -> BTreeSet<DeclarationId> {
        let mut assigned = BTreeSet::new();
        let root = self.tree.root();
        let mut stack: Vec<Children<'a>> = Vec::from([root.children()]);
        while let Some(children) = stack.last_mut() {
            let Some(child) = children.next() else {
                stack.pop();
                continue;
            };
            if let Some(name) = AssignStmt::cast(child).and_then(assigned_name)
                && let Some(Resolution::Declared(id)) = self.names.resolution(name.syntax().id())
            {
                assigned.insert(id);
            }
            stack.push(child.children());
        }
        assigned
    }

    /// Handles `node` before its children, and says whether to walk into them.
    fn enter(&mut self, node: SyntaxNode<'a>) -> bool {
        let broken = self
            .tree
            .broken_statements()
            .binary_search(&node.id())
            .is_ok();
        if node.kind() == SyntaxKind::Error || broken {
            return false;
        }
        if let Some(function) = FnDecl::cast(node) {
            self.open_function(function);
        } else if let Some(statement) = ForStmt::cast(node) {
            self.check_loop(statement);
        } else if let Some(declaration) = LetDecl::cast(node) {
            self.note_let(declaration);
        } else if let Some(postfix) = PostfixExpr::cast(node) {
            self.check_postfix(postfix);
        }
        true
    }

    /// Handles `node` after its children: closes the function it is.
    fn leave(&mut self, node: SyntaxNode<'a>) {
        if node.kind() == SyntaxKind::FnDecl
            && let Some(function) = self.current.take()
            && let Some(id) = function.id
        {
            self.functions.insert(id, function);
        }
    }

    /// Opens the body of `function`.
    fn open_function(&mut self, function: FnDecl<'a>) {
        let params = function
            .params()
            .map(|param| self.names.declared_by(param.syntax().id()))
            .collect();
        self.current = Some(Function {
            id: self.names.declared_by(function.syntax().id()),
            params,
            ..Function::default()
        });
    }

    /// Makes the parameters that bound a `for` the compiler unrolls need constants (ADR 0006). A
    /// loop outside a function reads no parameters.
    fn check_loop(&mut self, statement: ForStmt<'a>) {
        let unrolled = self
            .placement
            .unrolled_loops()
            .binary_search(&statement.syntax().id())
            .is_ok();
        if !unrolled {
            return;
        }
        let ends = [statement.range_start(), statement.range_end()];
        for end in ends.into_iter().flatten() {
            if let Constness::Constant(value) = self.folder.fold(end, Rule::LoopBound) {
                self.require(&value.reads, Sets::LoopBound, None);
            }
        }
    }

    /// Notes the constant a `let` holds, if it holds one and nothing assigns it again.
    fn note_let(&mut self, declaration: LetDecl<'a>) {
        let Some(id) = self.names.declared_by(declaration.syntax().id()) else {
            return;
        };
        if self.assigned.contains(&id) {
            return;
        }
        if let Some(value) = declaration.value()
            && let Constness::Constant(folded) = self.folder.fold(value, Rule::Constant)
        {
            self.folder.hold(id, folded);
        }
    }

    /// Checks the calls and the indexes in `postfix`.
    fn check_postfix(&mut self, postfix: PostfixExpr<'a>) {
        let base = postfix.base();
        // The span of the name each call is of: the base, or a method's name after `.`.
        let mut callee = base.map(|found| found.syntax().span());
        for (at, suffix) in postfix.suffixes().enumerate() {
            match suffix {
                Suffix::Call(call) => {
                    if let (0, Some(Expr::Name(name))) = (at, base)
                        && let Some(Resolution::Declared(id)) =
                            self.names.resolution(name.syntax().id())
                    {
                        self.check_function_call(id, call);
                    } else if let Some(span) = callee {
                        self.check_arguments(call, span);
                    }
                    callee = None;
                }
                Suffix::Field(field) => callee = field.name().map(SyntaxToken::span),
                Suffix::Index(index) => {
                    self.check_index(index);
                    callee = None;
                }
                _ => callee = None,
            }
        }
    }

    /// Checks each argument of `call`, of the built-in or list method named at `callee`, that
    /// takes a constant.
    fn check_arguments(&mut self, call: CallSuffix<'a>, callee: Span) {
        for arg in call.args() {
            let Some(BuiltinParam { builtin, param }) = self.types.parameter(arg.syntax().id())
            else {
                continue;
            };
            // A value of the wrong type has its error from the type checker.
            if let Some(value) = arg.value()
                && self.has_type(value, param.ty)
            {
                self.check_argument(builtin, param, value, callee);
            }
        }
    }

    /// Checks `value`, passed to `builtin`'s parameter `param`, whose name is at `callee`.
    fn check_argument(
        &mut self,
        builtin: &'static Builtin,
        param: &'static Param,
        value: Expr<'a>,
        callee: Span,
    ) {
        let rule = match param.constancy {
            Constancy::Varies => return,
            Constancy::LiteralOrInput => Rule::LiteralOrInput,
            Constancy::Length { .. }
            | Constancy::Offset
            | Constancy::Constant
            | Constancy::Place => Rule::Constant,
        };
        let folded = match self.folder.fold(value, rule) {
            Constness::Constant(folded) => folded,
            // A computed place is rounded down when the script runs (BUILTINS.md §12).
            Constness::NotConstant if param.constancy == Constancy::Place => return,
            Constness::NotConstant => {
                let error = if rule == Rule::LiteralOrInput {
                    ConstantError::NotLiteralOrInput { builtin, param }
                } else {
                    ConstantError::NotConstant { builtin, param }
                };
                self.push_error(value.syntax().span(), error);
                return;
            }
        };
        self.record(value, &folded);
        let used = ConstantUse::Argument {
            builtin,
            param,
            at: callee,
        };
        let Some(counts) = Counts::of(param) else {
            self.require(&folded.reads, Sets::Argument(used), None);
            return;
        };
        if folded.reads.is_empty() {
            self.check_counted(value, &folded, counts, used);
        } else if counts != Counts::Place {
            // A place needn't be a constant, so it asks nothing of the parameters it reads.
            let plain = self.plain_parameter(value);
            let range = plain.is_some().then_some(used);
            self.require(&folded.reads, Sets::Argument(used), range);
        }
    }

    /// Checks the index of the read `index`, if it's a constant that isn't a number written out:
    /// a whole number, 0 or more, and not `na` (LANGUAGE.md §3). The history pass checks those
    /// written out, which it gives a depth.
    fn check_index(&mut self, index: IndexSuffix<'a>) {
        let node = index.syntax().id();
        let reads = self.history.reads();
        let computed = reads
            .binary_search_by_key(&node, |read| read.suffix)
            .ok()
            .and_then(|at| reads.get(at))
            .is_some_and(|read| read.depth == Depth::Computed);
        let number = ParamType::Value(ValueType::Number);
        let Some(value) = index
            .index()
            .filter(|found| computed && self.has_type(*found, number))
        else {
            return;
        };
        let Constness::Constant(folded) = self.folder.fold(value, Rule::Constant) else {
            return;
        };
        self.record(value, &folded);
        if folded.reads.is_empty() {
            let used = ConstantUse::Index {
                at: index.syntax().span(),
            };
            self.check_counted(value, &folded, Counts::Index, used);
        }
    }

    /// Checks a call of the declaration `id`, if it's a function: that it passes a constant to
    /// each parameter that needs one, and one in range to a parameter passed on as a length
    /// (ADR 0006).
    fn check_function_call(&mut self, id: DeclarationId, call: CallSuffix<'a>) {
        let Some(function) = self.functions.get(&id) else {
            return;
        };
        // Every parameter is passed in order (LANGUAGE.md §7). A named one has an error already.
        let needed: Vec<(Expr<'a>, DeclarationId, Need)> = call
            .args()
            .map_while(|arg| arg.name().is_none().then(|| arg.value()))
            .zip(&function.params)
            .filter_map(|(value, declared)| {
                let param = (*declared)?;
                let need = function.needs.get(&param)?;
                Some((value?, param, *need))
            })
            .collect();
        for (value, param, need) in needed {
            self.check_passed(value, id, param, need);
        }
    }

    /// Checks `value`, passed to the parameter `param` of the function `function`, which needs a
    /// constant for `need`.
    fn check_passed(
        &mut self,
        value: Expr<'a>,
        function: DeclarationId,
        param: DeclarationId,
        need: Need,
    ) {
        let rule = match need.sets {
            Sets::LoopBound => Rule::LoopBound,
            Sets::Argument(_) => Rule::Constant,
        };
        let name = |id| self.names.declaration(id).map(|found| found.name);
        let (Some(function_name), Some(parameter)) = (name(function), name(param)) else {
            return;
        };
        let passed = Passed {
            function: function_name,
            parameter,
        };
        let folded = match self.folder.fold(value, rule) {
            Constness::Constant(folded) => folded,
            Constness::NotConstant => {
                let error = ConstantError::ParameterNotConstant {
                    function: passed.function,
                    parameter: passed.parameter,
                    sets: need.sets,
                };
                self.push_error(value.syntax().span(), error);
                return;
            }
        };
        self.record(value, &folded);
        if !folded.reads.is_empty() {
            let range = need.range.filter(|_| self.plain_parameter(value).is_some());
            self.require(&folded.reads, need.sets, range);
        } else if let Some(used) = need.range {
            self.check_passed_value(value, &folded, passed, used);
        }
    }

    /// Checks the constant `value`, which `folded` is, passed for a parameter that sets the
    /// length or offset `used` unchanged.
    fn check_passed_value(
        &mut self,
        value: Expr<'a>,
        folded: &FoldedValue,
        passed: Passed,
        used: ConstantUse,
    ) {
        let ConstantUse::Argument { param: counted, .. } = used else {
            return;
        };
        let Some(counts) = Counts::of(counted) else {
            return;
        };
        if let Some(input) = self.plain_input(value)
            && self.check_input(input, counts, used) == Reported::Yes
        {
            return;
        }
        let Value::Number(number) = folded.value else {
            return;
        };
        let from = value_from(folded.origin);
        let error = if out_of_range(number, counts) {
            ConstantError::ParameterOutOfRange {
                function: passed.function,
                parameter: passed.parameter,
                sets: used,
                value: shown(number),
                from,
            }
        } else if !is_whole(number) {
            ConstantError::ParameterNotWholeNumber {
                function: passed.function,
                parameter: passed.parameter,
                sets: used,
                value: shown(number),
                from,
            }
        } else {
            return;
        };
        self.push_error(value.syntax().span(), error);
    }

    /// Makes the parameters in `reads`, and those the `let`s in it read, need constants from
    /// every call of the function the walk is in, for `sets`. `range` is the use a parameter
    /// passed on unchanged sets, whose range a constant passed for it must be in.
    fn require(&mut self, reads: &BTreeSet<DeclarationId>, sets: Sets, range: Option<ConstantUse>) {
        let Some(function) = &mut self.current else {
            return;
        };
        let mut pending: Vec<DeclarationId> = reads.iter().copied().collect();
        while let Some(id) = pending.pop() {
            let kind = self.names.declaration(id).map(|found| found.kind);
            if kind == Some(DeclarationKind::Let) {
                if function.required_lets.insert(id)
                    && let Some(held) = self.folder.held(id)
                {
                    pending.extend(held.reads.iter().copied());
                }
                continue;
            }
            let need = function
                .needs
                .entry(id)
                .or_insert(Need { sets, range: None });
            if sets == Sets::LoopBound {
                need.sets = Sets::LoopBound;
            }
            if need.range.is_none() {
                need.range = range;
            }
        }
    }

    /// Checks the constant `value`, which `folded` is, where it counts `counts` for `used`.
    fn check_counted(
        &mut self,
        value: Expr<'a>,
        folded: &FoldedValue,
        counts: Counts,
        used: ConstantUse,
    ) {
        if let Some(input) = self.plain_input(value)
            && self.check_input(input, counts, used) == Reported::Yes
        {
            return;
        }
        let Value::Number(number) = folded.value else {
            return;
        };
        let checked = Checked {
            expr: value,
            value: number,
            from: value_from(folded.origin),
            counts,
            used,
        };
        self.check_value(checked);
    }

    /// Checks a constant's value against what it counts.
    fn check_value(&mut self, checked: Checked<'a>) {
        let Checked {
            expr,
            value,
            from,
            counts,
            used,
        } = checked;
        let span = expr.syntax().span();
        let whole = is_whole(value);
        if let ConstantUse::Argument { builtin, param, .. } = used {
            let error = if out_of_range(value, counts) {
                ConstantError::OutOfRange {
                    builtin,
                    param,
                    value: shown(value),
                    from,
                }
            } else if !whole && !value.is_nan() || value.is_nan() && counts == Counts::Offset {
                ConstantError::NotWholeNumber {
                    builtin,
                    param,
                    value: shown(value),
                    from,
                }
            } else {
                return;
            };
            self.push_error(span, error);
            return;
        }
        let error = if value.is_nan() {
            HistoryError::NaIndex
        } else if value < 0.0 {
            HistoryError::NegativeIndex
        } else if !whole {
            HistoryError::FractionalIndex
        } else {
            return;
        };
        self.errors.push(CheckError {
            span,
            kind: CheckErrorKind::History(error),
        });
    }

    /// Checks the input `id`, passed as `used`, which counts `counts`: its `from … to` fits, and
    /// its default, `from`, `to` and `step` are whole numbers (BUILTINS.md §2). Each input gets
    /// one error at most.
    fn check_input(&mut self, id: DeclarationId, counts: Counts, used: ConstantUse) -> Reported {
        let limits = counts.limits();
        let entry = self.inputs.entry(id).or_insert(CountedInput {
            limits,
            reported: Reported::No,
        });
        entry.limits = InputLimits {
            from: entry.limits.from.max(limits.from),
            to: match (entry.limits.to, limits.to) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            },
        };
        if entry.reported == Reported::Yes {
            return Reported::Yes;
        }
        let number_input = self
            .types
            .of_declaration(id)
            .is_some_and(|ty| self.types.kind(ty) == TypeKind::Value(ValueType::Number));
        let Some(declaration) = self.names.declaration(id) else {
            return Reported::No;
        };
        let node = self.tree.node(declaration.node).and_then(InputDecl::cast);
        let Some(input) = node.filter(|_| number_input) else {
            return Reported::No;
        };
        let Some(error) = self.input_error(input, limits, used) else {
            return Reported::No;
        };
        self.push_error(declaration.name, error);
        if let Some(found) = self.inputs.get_mut(&id) {
            found.reported = Reported::Yes;
        }
        Reported::Yes
    }

    /// The error in the input `input`, passed as `used`, which takes `limits`, if it has one.
    fn input_error(
        &self,
        input: InputDecl<'a>,
        limits: InputLimits,
        used: ConstantUse,
    ) -> Option<ConstantError> {
        // A default, a bound and a step are written out, so none is `na` (LANGUAGE.md §6).
        let number_in = |part: Option<Expr<'a>>| match self.folder.fold(part?, Rule::LoopBound) {
            Constness::Constant(FoldedValue {
                value: Value::Number(number),
                ..
            }) => Some(number),
            Constness::Constant(_) | Constness::NotConstant => None,
        };
        let from = number_in(input.from().and_then(InputFrom::value));
        let to = number_in(input.to().and_then(InputTo::value));
        if let (Some(written), Some(least)) = (from, limits.from)
            && written < f64::from(least)
        {
            return Some(ConstantError::InputFromTooLow {
                used,
                from: shown(written),
            });
        }
        if let (Some(written), Some(most)) = (to, limits.to)
            && written > f64::from(most)
        {
            return Some(ConstantError::InputToTooHigh {
                used,
                to: shown(written),
            });
        }
        let parts = [
            (
                InputPart::Default,
                number_in(input.default().and_then(InputDefault::value)),
            ),
            (InputPart::From, from),
            (InputPart::To, to),
            (
                InputPart::Step,
                number_in(input.step().and_then(InputStep::value)),
            ),
        ];
        parts.into_iter().find_map(|(part, written)| {
            let number = written?;
            (!is_whole(number)).then(|| ConstantError::InputNotWholeNumber {
                used,
                part,
                value: shown(number),
            })
        })
    }

    /// Whether `value` has the type `ty` takes, as the type checker found it. One of another
    /// type, or of a type that has an error, gets no error here.
    fn has_type(&self, value: Expr<'a>, ty: ParamType) -> bool {
        let Some(found) = self.types.of_expression(value.syntax().id()) else {
            return false;
        };
        // Every parameter that takes a constant takes one type.
        match (self.types.kind(found), ty) {
            (TypeKind::Value(given), ParamType::Value(wanted)) => given == wanted,
            (TypeKind::Unknown, _) => false,
            _ => true,
        }
    }

    /// The input `value` is, in brackets or not, if it's a plain name of an input.
    fn plain_input(&self, value: Expr<'a>) -> Option<DeclarationId> {
        self.plain_declaration(value, DeclarationKind::Input)
    }

    /// The parameter `value` is, in brackets or not, if it's a plain name of a parameter.
    fn plain_parameter(&self, value: Expr<'a>) -> Option<DeclarationId> {
        self.plain_declaration(value, DeclarationKind::Parameter)
    }

    fn plain_declaration(&self, value: Expr<'a>, kind: DeclarationKind) -> Option<DeclarationId> {
        let name = plain_name(value)?;
        let Some(Resolution::Declared(id)) = self.names.resolution(name.syntax().id()) else {
            return None;
        };
        let declaration = self.names.declaration(id)?;
        (declaration.kind == kind && !declaration.skipped).then_some(id)
    }

    /// Records the value of the constant `value` for the compiler.
    fn record(&mut self, value: Expr<'a>, folded_value: &FoldedValue) {
        self.values.push(FoldedConstant {
            node: value.syntax().id(),
            value: folded(folded_value),
        });
    }

    fn push_error(&mut self, span: Span, error: ConstantError) {
        self.errors.push(CheckError {
            span,
            kind: CheckErrorKind::Constant(error),
        });
    }

    /// Gives back what the walk found.
    fn finish(mut self) -> Constants {
        let (errors, more_errors) = self.errors.into_sorted();
        self.values.sort_by_key(|value| value.node);
        self.values.dedup_by_key(|value| value.node);
        Constants {
            values: self.values,
            input_limits: self
                .inputs
                .into_iter()
                .map(|(id, input)| (id, input.limits))
                .collect(),
            errors,
            more_errors,
        }
    }
}

/// The name `statement` assigns: a field or an item is assigned through the name it's read
/// from.
fn assigned_name(statement: AssignStmt<'_>) -> Option<NameExpr<'_>> {
    let target = statement.target()?;
    let read_from = if let Expr::Postfix(postfix) = target {
        postfix.base()?
    } else {
        target
    };
    plain_name(read_from)
}

/// Whether `value` is below or past the range of what `counts`, or `na` where that's no value.
fn out_of_range(value: f64, counts: Counts) -> bool {
    match counts {
        Counts::Length { from } => {
            value.is_nan() || value < f64::from(from) || value > f64::from(MAX_LENGTH)
        }
        Counts::Place => value < 0.0,
        Counts::Offset | Counts::Index => false,
    }
}

/// What a message calls a value from `origin`.
const fn value_from(origin: Origin) -> ValueFrom {
    match origin {
        Origin::Literals => ValueFrom::Literals,
        Origin::Settings => ValueFrom::Settings,
    }
}
