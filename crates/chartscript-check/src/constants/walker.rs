//! The walk that checks constants, in source order.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AstNode, CallSuffix, Expr, FnDecl, ForStmt, IndexSuffix, InputDecl, InputDefault, InputFrom,
    InputStep, InputTo, PostfixExpr, Suffix,
};
use chartscript_syntax::{Children, Span, SyntaxKind, SyntaxNode, SyntaxToken, SyntaxTree};

use super::fold::{Constness, FoldedValue, Folder, Rule, Value, is_nearly_whole, is_whole};
use super::{Constants, FoldedConstant, InputLimits};
use crate::builtins::{Builtin, Constancy, Param, ParamType, ValueType};
use crate::errors::{
    Bound, CheckError, CheckErrorKind, ConstantError, ConstantUse, HistoryError, InputPart,
    KeptErrors, NeedsConstant, Passed, shown, shown_percent,
};
use crate::history::{Depth, History};
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::placement::Placement;
use crate::types::{BuiltinParam, TypeKind, Types};

pub(super) struct Walker<'a> {
    tree: &'a SyntaxTree,
    names: &'a Names,
    types: &'a Types,
    history: &'a History,
    placement: &'a Placement,
    folder: Folder<'a>,
    /// What the walk found in each function's body, once it's left the body.
    functions: BTreeMap<DeclarationId, Function>,
    /// The function whose body the walk is in, and what it found there so far.
    current: Option<Function>,
    values: Vec<FoldedConstant>,
    /// Each input passed as something that counts, and what the walk found about it.
    inputs: BTreeMap<DeclarationId, CountedInput>,
    /// Each input passed as a share, and whether it has an error, so each input gets one at most.
    shares: BTreeMap<DeclarationId, Reported>,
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
#[derive(Clone, Debug)]
struct Need {
    /// The first reason found.
    why: NeedsConstant,
    /// The constant arguments the parameter is passed on as unchanged, in the order found, one
    /// for each range. A constant passed for it must suit each, so a parameter that's both `sma`'s
    /// and `hma`'s length takes from 2. There are at most a few ranges, so a parameter used as a
    /// length many times costs no more to check.
    uses: Vec<ConstantUse>,
}

impl Need {
    /// Adds `used` to the uses, unless one with the same range is there already.
    fn add(&mut self, used: ConstantUse) {
        let range = |found: ConstantUse| (found.limits(), found.is_share());
        if !self.uses.iter().any(|found| range(*found) == range(used)) {
            self.uses.push(used);
        }
    }
}

/// An input passed as a length, an offset, an index or a place.
#[derive(Clone, Copy, Debug)]
struct CountedInput {
    /// What every use takes.
    limits: InputLimits,
    /// Whether it has an error already, so each input gets one at most.
    reported: Reported,
}

/// Whether a check gave an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reported {
    Yes,
    No,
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
            functions: BTreeMap::new(),
            current: None,
            values: Vec::new(),
            inputs: BTreeMap::new(),
            shares: BTreeMap::new(),
            errors: KeptErrors::default(),
        }
    }

    /// Walks the tree in source order, with an explicit stack of the nodes open, and returns
    /// what it found.
    pub(super) fn run(mut self) -> Constants {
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
            if let Constness::Constant(value) = self.folder.fold(end, Rule::Constant) {
                self.require(&value.reads, NeedsConstant::LoopBound, &[]);
            }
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
            | Constancy::Share
            | Constancy::Place => Rule::Constant,
        };
        let folded = match self.folder.fold(value, rule) {
            Constness::Constant(folded) => folded,
            // A computed place is rounded down when the script runs (BUILTINS.md §12).
            Constness::NotConstant { .. } if param.constancy == Constancy::Place => return,
            Constness::NotConstant { assigned } => {
                let error = if rule == Rule::LiteralOrInput {
                    ConstantError::NotLiteralOrInput { builtin, param }
                } else {
                    ConstantError::NotConstant {
                        builtin,
                        param,
                        assigned,
                    }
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
        if folded.reads.is_empty() {
            self.check_constant(value, &folded, used, None);
        } else if param.constancy != Constancy::Place {
            // A place needn't be a constant, so it asks nothing of the parameters it reads.
            let passed_on = self.plain_parameter(value).is_some();
            let ranges: &[ConstantUse] = if passed_on { &[used] } else { &[] };
            self.require(&folded.reads, NeedsConstant::Argument(used), ranges);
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
            self.check_constant(value, &folded, used, None);
        }
    }

    /// Checks a call of the declaration `id`, if it's a function: that it passes a constant to
    /// each parameter that needs one, and one that suits each length or offset a parameter is
    /// passed on as unchanged (ADR 0006).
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
                Some((value?, param, need.clone()))
            })
            .collect();
        for (value, param, need) in needed {
            self.check_passed(value, id, param, &need);
        }
    }

    /// Checks `value`, passed to the parameter `param` of the function `function`, which needs a
    /// constant for `need`.
    fn check_passed(
        &mut self,
        value: Expr<'a>,
        function: DeclarationId,
        param: DeclarationId,
        need: &Need,
    ) {
        let name = |id| self.names.declaration(id).map(|found| found.name);
        let (Some(function_name), Some(parameter)) = (name(function), name(param)) else {
            return;
        };
        let folded = match self.folder.fold(value, Rule::Constant) {
            Constness::Constant(folded) => folded,
            Constness::NotConstant { .. } => {
                let error = ConstantError::ParameterNotConstant {
                    function: function_name,
                    parameter,
                    needs: need.why,
                };
                self.push_error(value.syntax().span(), error);
                return;
            }
        };
        self.record(value, &folded);
        if !folded.reads.is_empty() {
            let passed_on = self.plain_parameter(value).is_some();
            let ranges: &[ConstantUse] = if passed_on { &need.uses } else { &[] };
            self.require(&folded.reads, need.why, ranges);
            return;
        }
        for used in &need.uses {
            let through = Passed {
                function: function_name,
                parameter,
                at: used.at(),
            };
            if self.check_constant(value, &folded, *used, Some(through)) == Reported::Yes {
                return;
            }
        }
    }

    /// Makes the parameters in `reads`, and those the `let`s in it read, need constants from
    /// every call of the function the walk is in, for `why`. `uses` are the constant arguments a
    /// parameter passed on unchanged sets, which a constant passed for it must suit.
    fn require(
        &mut self,
        reads: &BTreeSet<DeclarationId>,
        why: NeedsConstant,
        uses: &[ConstantUse],
    ) {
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
            let need = function.needs.entry(id).or_insert(Need {
                why,
                uses: Vec::new(),
            });
            for used in uses {
                need.add(*used);
            }
        }
    }

    /// Checks the constant `value`, which `folded` is, where it's used as `used`, passed
    /// `through` a function's parameter or not. A plain input is checked at its declaration.
    fn check_constant(
        &mut self,
        value: Expr<'a>,
        folded: &FoldedValue,
        used: ConstantUse,
        through: Option<Passed>,
    ) -> Reported {
        if let Some(input) = self.plain_input(value) {
            let reported = if used.is_share() {
                self.check_share_input(input, used)
            } else {
                self.check_input(input, used)
            };
            if reported == Reported::Yes {
                return Reported::Yes;
            }
        }
        let Value::Number(number) = folded.value else {
            return Reported::No;
        };
        let error = match used {
            ConstantUse::Argument { builtin, param, .. } => {
                let Some(error) = argument_error(builtin, param, number, folded, through) else {
                    return Reported::No;
                };
                CheckErrorKind::Constant(error)
            }
            ConstantUse::Index { .. } => {
                let Some(error) = index_error(number) else {
                    return Reported::No;
                };
                CheckErrorKind::History(error)
            }
        };
        self.errors.push(CheckError {
            span: value.syntax().span(),
            kind: error,
        });
        Reported::Yes
    }

    /// Checks the input `id`, passed as `used`: its `from … to` fits, its default, `from`, `to`
    /// and `step` are whole numbers, and its default fits if it has no `from` or `to` there
    /// (BUILTINS.md §2). Each input gets one error at most.
    fn check_input(&mut self, id: DeclarationId, used: ConstantUse) -> Reported {
        let Some(limits) = used.limits() else {
            return Reported::No;
        };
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

    /// Checks the input `id`, passed as `used`, a share: its default, or its `from` and its `to`,
    /// are from 0% to 100% (BUILTINS.md §2). Each input is checked once, and gets one error at
    /// most.
    fn check_share_input(&mut self, id: DeclarationId, used: ConstantUse) -> Reported {
        if let Some(reported) = self.shares.get(&id) {
            return *reported;
        }
        let found = self.names.declaration(id).and_then(|declaration| {
            let input = self.tree.node(declaration.node).and_then(InputDecl::cast)?;
            Some((declaration.name, self.share_input_error(input, used)?))
        });
        let reported = match found {
            Some((name, error)) => {
                self.push_error(name, error);
                Reported::Yes
            }
            None => Reported::No,
        };
        self.shares.insert(id, reported);
        reported
    }

    /// The error in the input `input`, passed as `used`, a share, if it has one.
    fn share_input_error(&self, input: InputDecl<'a>, used: ConstantUse) -> Option<ConstantError> {
        let default = self.number_in(input.default().and_then(InputDefault::value));
        let least = match self.number_in(input.from().and_then(InputFrom::value)) {
            Some(from) => (InputPart::From, Some(from)),
            None => (InputPart::Default, default),
        };
        let most = match self.number_in(input.to().and_then(InputTo::value)) {
            Some(to) => (InputPart::To, Some(to)),
            None => (InputPart::Default, default),
        };
        if let (part, Some(written)) = least
            && written < 0.0
        {
            return Some(ConstantError::InputTooLow {
                used,
                part,
                value: shown_percent(written),
                least: Bound::Percent(0),
            });
        }
        if let (part, Some(written)) = most
            && written > 1.0
        {
            return Some(ConstantError::InputTooHigh {
                used,
                part,
                value: shown_percent(written),
                most: Bound::Percent(100),
            });
        }
        None
    }

    /// The number `part` of an input is, if it's one. A default, a bound and a step are written
    /// out, so none is `na` (LANGUAGE.md §6).
    fn number_in(&self, part: Option<Expr<'a>>) -> Option<f64> {
        match self.folder.fold(part?, Rule::Constant) {
            Constness::Constant(FoldedValue {
                value: Value::Number(number),
                ..
            }) => Some(number),
            Constness::Constant(_) | Constness::NotConstant { .. } => None,
        }
    }

    /// The error in the input `input`, passed as `used`, which takes `limits`, if it has one.
    fn input_error(
        &self,
        input: InputDecl<'a>,
        limits: InputLimits,
        used: ConstantUse,
    ) -> Option<ConstantError> {
        let number_in = |part| self.number_in(part);
        let default = number_in(input.default().and_then(InputDefault::value));
        let from = number_in(input.from().and_then(InputFrom::value));
        let to = number_in(input.to().and_then(InputTo::value));
        let step = number_in(input.step().and_then(InputStep::value));
        let parts = [
            (InputPart::Default, default),
            (InputPart::From, from),
            (InputPart::To, to),
            (InputPart::Step, step),
        ];
        let not_whole = parts.into_iter().find_map(|(part, written)| {
            let number = written?;
            (!is_whole(number)).then(|| ConstantError::InputNotWholeNumber {
                used,
                part,
                value: shown(number),
            })
        });
        // The settings window keeps the value between `from` and `to`, and the default is the
        // value without them.
        let least = from.map_or((InputPart::Default, default), |found| {
            (InputPart::From, Some(found))
        });
        let most = to.map_or((InputPart::Default, default), |found| {
            (InputPart::To, Some(found))
        });
        if let (Some(bound), (part, Some(written))) = (limits.from, least)
            && written < f64::from(bound)
        {
            return Some(ConstantError::InputTooLow {
                used,
                part,
                value: shown(written),
                least: Bound::Count(bound),
            });
        }
        if let (Some(bound), (part, Some(written))) = (limits.to, most)
            && written > f64::from(bound)
        {
            return Some(ConstantError::InputTooHigh {
                used,
                part,
                value: shown(written),
                most: Bound::Count(bound),
            });
        }
        not_whole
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

    /// The input `value` names, directly or through `let`s that hold it.
    fn plain_input(&self, value: Expr<'a>) -> Option<DeclarationId> {
        self.named(value, DeclarationKind::Input)
    }

    /// The parameter `value` names, directly or through `let`s that hold it.
    fn plain_parameter(&self, value: Expr<'a>) -> Option<DeclarationId> {
        self.named(value, DeclarationKind::Parameter)
    }

    fn named(&self, value: Expr<'a>, kind: DeclarationKind) -> Option<DeclarationId> {
        let id = self.folder.named(value)?;
        let declaration = self.names.declaration(id)?;
        (declaration.kind == kind).then_some(id)
    }

    /// Records the value of the constant `value`, which `folded` is, for the compiler.
    fn record(&mut self, value: Expr<'a>, folded: &FoldedValue) {
        self.values.push(FoldedConstant {
            node: value.syntax().id(),
            value: folded.for_compiler(),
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

/// The error in `value`, the constant `folded` passed to `builtin`'s `param`, passed `through` a
/// function's parameter or not, if it has one.
fn argument_error(
    builtin: &'static Builtin,
    param: &'static Param,
    value: f64,
    folded: &FoldedValue,
    through: Option<Passed>,
) -> Option<ConstantError> {
    let from = folded.from;
    if param.constancy == Constancy::Share && !value.is_nan() {
        return (!(0.0..=1.0).contains(&value)).then(|| ConstantError::OutOfRange {
            builtin,
            param,
            value: shown_percent(value),
            from,
            through,
        });
    }
    let Some(limits) = param.constancy.limits() else {
        return value.is_nan().then_some(ConstantError::IsNa {
            builtin,
            param,
            from,
            through,
        });
    };
    if out_of_range(value, limits) {
        return Some(ConstantError::OutOfRange {
            builtin,
            param,
            value: shown(value),
            from,
            through,
        });
    }
    // A place's `na` gives the type's empty value (BUILTINS.md §12).
    let not_whole = if value.is_nan() {
        param.constancy == Constancy::Offset
    } else {
        !is_whole(value)
    };
    not_whole.then(|| ConstantError::NotWholeNumber {
        builtin,
        param,
        value: (!is_nearly_whole(value)).then(|| shown(value)),
        from,
        through,
    })
}

/// The error in the constant index `value`, if it has one: it's a whole number, 0 or more, and
/// not `na` (LANGUAGE.md §3).
fn index_error(value: f64) -> Option<HistoryError> {
    if value.is_nan() {
        Some(HistoryError::NaIndex)
    } else if value < 0.0 {
        Some(HistoryError::NegativeIndex)
    } else if !is_whole(value) {
        Some(HistoryError::FractionalIndex)
    } else {
        None
    }
}

/// Whether `value` is below or past `limits`. A length's `na` counts no bars, so it's out of its
/// range.
fn out_of_range(value: f64, limits: InputLimits) -> bool {
    let below = limits.from.is_some_and(|least| value < f64::from(least));
    let above = limits.to.is_some_and(|most| value > f64::from(most));
    below || above || (value.is_nan() && limits.to.is_some())
}
