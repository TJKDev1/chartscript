//! The walk that checks constants, in source order.

use alloc::collections::btree_map::Entry;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AstNode, CallSuffix, Expr, FnDecl, ForStmt, IndexSuffix, InputChoices, InputDecl, InputDefault,
    InputFrom, InputStep, InputTo, PostfixExpr, Suffix,
};
use chartscript_syntax::{Span, SyntaxKind, SyntaxNode, SyntaxToken, SyntaxTree};

use super::fold::{Constness, FoldedValue, Folder, Rule, Value};
use super::inputs::Contradiction;
use super::value::{Range, check_argument_value, check_index_value};
use super::{Constants, FoldedConstant};
use crate::builtins::{Builtin, Constancy, Param, ParamType, ValueType};
use crate::errors::{
    CheckError, CheckErrorKind, ConstantError, ConstantUse, InputPart, KeptErrors, NeedsConstant,
    Passed, shown_number, shown_percent,
};
use crate::history::{Depth, History};
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::placement::Placement;
use crate::types::{BuiltinParam, Type, TypeKind, Types};
use crate::walk::{Visitor, is_skipped, walk};
use crate::work::{Counted as _, count_steps};
use crate::written::literal_text;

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
    /// Each input passed as a constant that has a range, and what the walk found about it.
    inputs: BTreeMap<DeclarationId, PassedInput>,
    /// The title of each output so far, with the output and where its name is.
    titles: BTreeMap<String, (&'static Builtin, Span)>,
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
        if !self
            .uses
            .iter()
            .counted()
            .any(|found| found.range() == used.range())
        {
            self.uses.push(used);
        }
    }
}

/// An input passed as a length, an offset, an index, a place or a share.
#[derive(Clone, Copy, Debug)]
struct PassedInput {
    /// What every use takes.
    range: Range,
    numbers: InputNumbers,
    /// Whether it has an error already, so each input gets one at most.
    reported: Reported,
}

/// The numbers written in an input: its default, its range and its step.
#[derive(Clone, Copy, Debug)]
struct InputNumbers {
    default: Option<f64>,
    from: Option<f64>,
    to: Option<f64>,
    step: Option<f64>,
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
            titles: BTreeMap::new(),
            errors: KeptErrors::default(),
        }
    }

    /// Walks the tree in source order, and returns what it found.
    pub(super) fn run(mut self) -> Constants {
        walk(self.tree.root(), &mut self);
        self.finish()
    }
}

impl<'a> Visitor<'a> for Walker<'a> {
    fn enter(&mut self, node: SyntaxNode<'a>, _parent: SyntaxNode<'a>) -> bool {
        if is_skipped(self.tree, node) {
            return false;
        }
        if let Some(function) = FnDecl::cast(node) {
            self.open_function(function);
        } else if let Some(statement) = ForStmt::cast(node) {
            self.check_loop(statement);
        } else if let Some(postfix) = PostfixExpr::cast(node) {
            self.check_postfix(postfix);
        } else if let Some(input) = InputDecl::cast(node) {
            self.check_contradiction(input);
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
}

impl<'a> Walker<'a> {
    /// Opens the body of `function`.
    fn open_function(&mut self, function: FnDecl<'a>) {
        let params = function
            .params()
            .counted()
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
        for (at, suffix) in postfix.suffixes().counted().enumerate() {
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
        for arg in call.args().counted() {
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
            Constancy::Title => return self.check_title(builtin, value, callee),
            Constancy::LiteralOrInput => Rule::LiteralOrInput,
            Constancy::Length { .. }
            | Constancy::Offset
            | Constancy::Constant
            | Constancy::Share
            | Constancy::Opacity
            | Constancy::Place => Rule::Constant,
        };
        let folded = match self.folder.fold(value, rule) {
            Constness::Constant(folded) => folded,
            // A computed place is rounded down when the script runs (BUILTINS.md §12), and a computed
            // opacity kept from 0% to 100% (§13).
            Constness::NotConstant { .. } if param.constancy.may_vary() => return,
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
        } else if !param.constancy.may_vary() {
            // What may vary needn't be a constant, so it asks nothing of the parameters it reads.
            let passed_on = self.plain_parameter(value).is_some();
            let ranges: &[ConstantUse] = if passed_on { &[used] } else { &[] };
            self.require(&folded.reads, NeedsConstant::Argument(used), ranges);
        }
    }

    /// Checks `value`, the title of the output `builtin`, whose name is at `callee`: a text written
    /// out, which no output above has (BUILTINS.md §13). A function can't call an output, which has its
    /// error from the placement rules, so its title isn't checked.
    fn check_title(&mut self, builtin: &'static Builtin, value: Expr<'a>, callee: Span) {
        if self.current.is_some() {
            return;
        }
        let span = value.syntax().span();
        let Some(title) = literal_text(value) else {
            self.push_error(span, ConstantError::TitleNotWritten { builtin });
            return;
        };
        match self.titles.entry(title) {
            Entry::Vacant(free) => {
                free.insert((builtin, callee));
            }
            Entry::Occupied(taken) => {
                let (first, at) = *taken.get();
                self.push_error(span, ConstantError::TitleTaken { first, at });
            }
        }
    }

    /// Checks the index of the read `index`, if it's a constant that isn't a number written out:
    /// a whole number, 0 or more, and not `na` (LANGUAGE.md §3). The history pass checks those
    /// written out, which it gives a depth.
    fn check_index(&mut self, index: IndexSuffix<'a>) {
        let node = index.syntax().id();
        let reads = self.history.reads();
        count_steps(1);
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
    /// each parameter that needs one, and one that suits each constant argument the parameter is
    /// passed on to unchanged (ADR 0006).
    fn check_function_call(&mut self, id: DeclarationId, call: CallSuffix<'a>) {
        let Some(function) = self.functions.get(&id) else {
            return;
        };
        // Every parameter is passed in order (LANGUAGE.md §7). A named one has an error already.
        let needed: Vec<(Expr<'a>, DeclarationId, Need)> = call
            .args()
            .counted()
            .map_while(|arg| arg.name().is_none().then(|| arg.value()))
            .zip(&function.params)
            .filter_map(|(value, declared)| {
                let param = (*declared)?;
                let need = function.needs.get(&param)?;
                Some((value?, param, need.clone()))
            })
            .collect();
        for (value, param, need) in needed.into_iter().counted() {
            self.check_passed(value, id, param, &need);
        }
    }

    /// Checks `value`, passed to the parameter `param` of the function `function`, which needs a
    /// constant for `need`. A value of another type than the parameter takes has its error from the
    /// type checker, so it gets none here.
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
        let given = self.types.of_expression(value.syntax().id());
        if self.differ(given, self.types.of_declaration(param)) {
            return;
        }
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
            let through = Passed::new(function_name, parameter, used.at());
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
        let mut pending: Vec<DeclarationId> = reads.iter().counted().copied().collect();
        while let Some(id) = pending.pop() {
            count_steps(1);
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
        if let Some(input) = self.plain_input(value)
            && self.check_input(input, used) == Reported::Yes
        {
            return Reported::Yes;
        }
        let Value::Number(number) = folded.value else {
            return Reported::No;
        };
        let error = match used {
            ConstantUse::Argument { builtin, param, .. } => {
                check_argument_value(builtin, param, number, folded.from, through)
                    .map(CheckErrorKind::Constant)
            }
            ConstantUse::Index { .. } => check_index_value(number).map(CheckErrorKind::History),
        };
        let Some(kind) = error else {
            return Reported::No;
        };
        self.errors
            .push(CheckError::new(value.syntax().span(), kind));
        Reported::Yes
    }

    /// Reports how `input` contradicts itself, if it does (LANGUAGE.md §6). A part that isn't written
    /// out, that this input can't have or that isn't of the default's type has its error from the type
    /// checker. Then its type isn't the default's here, and there's no second error.
    fn check_contradiction(&mut self, input: InputDecl<'a>) {
        let Some(id) = self.names.declared_by(input.syntax().id()) else {
            return;
        };
        let parts = [
            input.from().and_then(InputFrom::value),
            input.to().and_then(InputTo::value),
            input.step().and_then(InputStep::value),
        ];
        let choices = input.choices().into_iter().flat_map(InputChoices::values);
        let kind = |ty: Option<Type>| ty.map(|found| self.types.kind(found));
        let default = kind(self.types.of_declaration(id));
        let one_type = parts
            .into_iter()
            .flatten()
            .chain(choices)
            .counted()
            .all(|part| kind(self.types.of_expression(part.syntax().id())) == default);
        if let (Some(TypeKind::Value(unit)), Some(found), Some(name), true) = (
            default,
            self.folder.contradiction(id),
            input.name(),
            one_type,
        ) {
            self.push_error(name.span(), contradiction_error(found, unit, input));
        }
    }

    /// Checks the input `id`, passed as `used`: its `from … to` and its default fit, and what must
    /// be a whole number is one (BUILTINS.md §2). Each input gets one error at most.
    fn check_input(&mut self, id: DeclarationId, used: ConstantUse) -> Reported {
        let (Some(range), Some(declaration)) = (used.range(), self.names.declaration(id)) else {
            return Reported::No;
        };
        // An input of another type has its error from the type checker, or from its default.
        let ty = self.types.of_declaration(id).map(|ty| self.types.kind(ty));
        let node = self.tree.node(declaration.node).and_then(InputDecl::cast);
        let Some(input) = node.filter(|_| ty == Some(TypeKind::Value(range.value_type()))) else {
            return Reported::No;
        };
        // One that contradicts itself has an error already.
        if self.folder.contradiction(id).is_some() {
            return Reported::Yes;
        }
        let name = declaration.name;
        // Read once, because a number may be as long as the script.
        let numbers = match self.inputs.get(&id) {
            Some(known) => known.numbers,
            None => self.numbers_of(input),
        };
        let entry = self.inputs.entry(id).or_insert(PassedInput {
            range,
            numbers,
            reported: Reported::No,
        });
        entry.range = entry.range.and(range);
        if entry.reported == Reported::Yes {
            return Reported::Yes;
        }
        let Some(error) = Self::input_error(numbers, range, used) else {
            return Reported::No;
        };
        self.push_error(name, error);
        if let Some(found) = self.inputs.get_mut(&id) {
            found.reported = Reported::Yes;
        }
        Reported::Yes
    }

    /// The numbers written in `input`.
    fn numbers_of(&self, input: InputDecl<'a>) -> InputNumbers {
        let number_in = |part: Option<Expr<'a>>| part.and_then(|value| self.folder.number(value));
        InputNumbers {
            default: number_in(input.default().and_then(InputDefault::value)),
            from: number_in(input.from().and_then(InputFrom::value)),
            to: number_in(input.to().and_then(InputTo::value)),
            step: number_in(input.step().and_then(InputStep::value)),
        }
    }

    /// The error in an input of `numbers`, passed as `used`, which takes `range`, if it has one.
    fn input_error(
        numbers: InputNumbers,
        range: Range,
        used: ConstantUse,
    ) -> Option<ConstantError> {
        let InputNumbers {
            default,
            from,
            to,
            step,
        } = numbers;
        let too_low = |part, written: Option<f64>| {
            let (number, least) = written.zip(range.least())?;
            (number < least.value()).then(|| ConstantError::InputTooLow {
                used,
                part,
                value: range.shown(number),
                least,
            })
        };
        let too_high = |part, written: Option<f64>| {
            let (number, most) = written.zip(range.most())?;
            (number > most.value()).then(|| ConstantError::InputTooHigh {
                used,
                part,
                value: range.shown(number),
                most,
            })
        };
        let not_whole = |part, written: Option<f64>| {
            let number = written.filter(|number| range.misses_whole(*number))?;
            Some(ConstantError::InputNotWholeNumber {
                used,
                part,
                value: range.shown(number),
            })
        };
        // The settings window keeps the value between `from` and `to`, so a bound that doesn't fit
        // comes first. Moving it may be the whole fix.
        too_low(InputPart::From, from)
            .or_else(|| too_high(InputPart::To, to))
            .or_else(|| too_low(InputPart::Default, default))
            .or_else(|| too_high(InputPart::Default, default))
            .or_else(|| not_whole(InputPart::Default, default))
            .or_else(|| not_whole(InputPart::From, from))
            .or_else(|| not_whole(InputPart::To, to))
            .or_else(|| not_whole(InputPart::Step, step))
    }

    /// Whether `a` and `b` are both known and aren't the same type.
    fn differ(&self, a: Option<Type>, b: Option<Type>) -> bool {
        let known = |ty: Option<Type>| {
            ty.map(|found| self.types.kind(found))
                .filter(|kind| *kind != TypeKind::Unknown)
        };
        known(a)
            .zip(known(b))
            .is_some_and(|(left, right)| left != right)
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
        self.errors
            .push(CheckError::new(span, CheckErrorKind::Constant(error)));
    }

    /// Gives back what the walk found.
    fn finish(mut self) -> Constants {
        let (errors, more_errors) = self.errors.into_sorted();
        count_steps(self.values.len());
        self.values.sort_by_key(|value| value.node);
        self.values.dedup_by_key(|value| value.node);
        Constants {
            values: self.values,
            input_limits: self
                .inputs
                .into_iter()
                .filter_map(|(id, input)| match input.range {
                    Range::Whole(limits) => Some((id, limits)),
                    Range::Share => None,
                })
                .collect(),
            errors,
            more_errors,
        }
    }
}

/// The error for `input`, whose values are of the type `unit`, contradicting itself as `found`.
fn contradiction_error(
    found: Contradiction,
    unit: ValueType,
    input: InputDecl<'_>,
) -> ConstantError {
    let written = |value| {
        if unit == ValueType::Fraction {
            shown_percent(value)
        } else if unit == ValueType::Risk {
            alloc::format!("{}R", shown_number(value))
        } else {
            shown_number(value)
        }
    };
    match found {
        Contradiction::Reversed { from, to } => ConstantError::InputRangeReversed {
            from: written(from),
            to: written(to),
            from_written: span_of(input.from().and_then(InputFrom::value)),
            to_written: span_of(input.to().and_then(InputTo::value)),
        },
        Contradiction::Step(step) => ConstantError::InputStepNotAboveZero {
            step: written(step),
            example: written(if unit == ValueType::Fraction {
                0.01
            } else {
                1.0
            }),
        },
        Contradiction::DefaultOutside { default, from, to } => ConstantError::InputDefaultOutside {
            default: written(default),
            from: written(from),
            to: written(to),
        },
        Contradiction::NotAChoice => ConstantError::InputDefaultNotAChoice {
            default: span_of(input.default().and_then(InputDefault::value)),
        },
    }
}

/// The source of `value`, or an empty span at the start if it's missing.
fn span_of(value: Option<Expr<'_>>) -> Span {
    value.map_or(Span::new(0, 0), |found| found.syntax().span())
}
