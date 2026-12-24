//! The walk that checks where each statement and call goes, in source order.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AssignStmt, AstNode, BinaryExpr, BinaryOp, CallSuffix, ElseBranch, ElseExprBranch, Expr,
    FnDecl, ForStmt, Header, IfExpr, IfStmt, IndexSuffix, NameExpr, PostfixExpr, Script, Suffix,
    WhenStmt,
};
use chartscript_syntax::{NodeId, Span, SyntaxKind, SyntaxNode, SyntaxToken, SyntaxTree};

use super::{Placement, StatefulCall, StatefulKind};
use crate::builtins::{Builtin, Gap, ParamType, ReservedUse, Role, Scripts};
use crate::constants::fold::{Constness, Folder, Rule, assigned_name};
use crate::errors::{
    CheckError, CheckErrorKind, Enclosing, KeptErrors, Keyword, PlacementError, Skipped,
};
use crate::history::{History, HistoryOf};
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::returns::EarlyReturns;
use crate::walk::{Visitor, is_skipped, is_written_out, walk};
use crate::work::{Counted as _, count_steps};

pub(super) struct Walker<'a> {
    tree: &'a SyntaxTree,
    /// The kind of script the header declares.
    script_kind: ScriptKind,
    /// The name the assignment the walk is in assigns, or reads the field it assigns from.
    assigned: Option<NodeId>,
    names: &'a Names,
    history: &'a History,
    returns: EarlyReturns<'a>,
    folder: Folder<'a>,
    /// The places open now that limit what may go in them, outermost first. A function is only
    /// declared at the top level (GRAMMAR.md §3), so in one these are its body and the places in it.
    frames: Vec<Frame>,
    /// The place each node the walk hasn't reached yet opens, such as an `if`'s block.
    pending: BTreeMap<NodeId, Place>,
    /// What the walk found in each function's body, once it's left the body.
    functions: BTreeMap<DeclarationId, Function>,
    /// The function whose body the walk is in, and what it found there so far.
    current: Option<Function>,
    /// The bare names `all` that a call passes where it takes `all`, as in `exit(all)`.
    allowed_constants: BTreeSet<NodeId>,
    stateful_calls: Vec<StatefulCall>,
    unrolled_loops: BTreeSet<NodeId>,
    /// An error about a stateful call that starts before this offset is left out: the error about
    /// the call around it already covers it, as moving that call moves its arguments too.
    quiet_until: u32,
    errors: KeptErrors,
}

/// The kind of script the header declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScriptKind {
    Indicator,
    Strategy,
    Library,
    /// No header, which is a syntax error, so nothing more is said.
    Unknown,
}

/// A place open in the walk, from the node that opens it.
#[derive(Clone, Debug)]
struct Frame {
    node: NodeId,
    place: Place,
}

/// A place that limits what may go in it.
#[derive(Clone, Debug)]
enum Place {
    /// A function's body.
    Function,
    /// An `if` or `else` block, as `If`, or a `when` block.
    Block(Keyword),
    /// A `for` block.
    Loop {
        /// The `ForStmt`.
        node: NodeId,
        bounds: Bounds,
    },
    /// The condition of an `else if` (ADR 0021).
    ElseIfCondition,
    /// A branch of an `if` expression, or the condition of its `else if`.
    IfExpression,
    /// The right side of `and`.
    RightOfAnd,
    /// The right side of `or`.
    RightOfOr,
}

/// A `for` loop's bounds.
#[derive(Clone, Copy, Debug)]
enum Bounds {
    /// A range whose ends are both constants, given that every call passes a constant for each
    /// parameter they read (ADR 0006). The constants pass checks the calls.
    ConstantRange,
    /// A range with an end that isn't a constant.
    Range,
    /// A loop over a list.
    List,
}

/// What the walk found in a function's body.
#[derive(Clone, Debug, Default)]
struct Function {
    /// The function's declaration, `None` if the names pass didn't declare it.
    id: Option<DeclarationId>,
    /// Its `FnDecl`.
    node: Option<NodeId>,
    stateful: bool,
}

impl<'a> Walker<'a> {
    pub(super) fn new(tree: &'a SyntaxTree, names: &'a Names, history: &'a History) -> Self {
        let script_kind = match Script::cast(tree.root()).and_then(Script::header) {
            Some(Header::Indicator(_)) => ScriptKind::Indicator,
            Some(Header::Strategy(_)) => ScriptKind::Strategy,
            Some(Header::Library(_)) => ScriptKind::Library,
            Some(_) | None => ScriptKind::Unknown,
        };
        Self {
            tree,
            script_kind,
            assigned: None,
            names,
            history,
            returns: EarlyReturns::of(tree),
            folder: Folder::new(tree, names),
            frames: Vec::new(),
            pending: BTreeMap::new(),
            functions: BTreeMap::new(),
            current: None,
            allowed_constants: BTreeSet::new(),
            stateful_calls: Vec::new(),
            unrolled_loops: BTreeSet::new(),
            quiet_until: 0,
            errors: KeptErrors::default(),
        }
    }

    /// Walks the tree in source order, and returns what it found.
    pub(super) fn run(mut self) -> Placement {
        walk(self.tree.root(), &mut self);
        self.finish()
    }
}

impl<'a> Visitor<'a> for Walker<'a> {
    fn enter(&mut self, node: SyntaxNode<'a>, _parent: SyntaxNode<'a>) -> bool {
        let kind = node.kind();
        if is_skipped(self.tree, node) || is_written_out(kind) {
            return false;
        }
        if let Some(place) = self.pending.remove(&node.id()) {
            self.frames.push(Frame {
                node: node.id(),
                place,
            });
        }
        if let Some(function) = FnDecl::cast(node) {
            self.open_function(function);
        } else if let Some(statement) = IfStmt::cast(node) {
            self.open_if(statement);
        } else if let Some(expression) = IfExpr::cast(node) {
            self.open_if_expression(expression);
        } else if let Some(statement) = WhenStmt::cast(node) {
            self.check_when(statement);
        } else if let Some(statement) = ForStmt::cast(node) {
            self.open_loop(statement);
        } else if kind == SyntaxKind::StateDecl {
            self.check_state(node);
        } else if let Some(statement) = AssignStmt::cast(node) {
            self.assigned = assigned_name(statement).map(|name| name.syntax().id());
        } else if let Some(binary) = BinaryExpr::cast(node) {
            self.open_logic(binary);
        } else if let Some(postfix) = PostfixExpr::cast(node) {
            self.check_postfix(postfix);
        } else if let Some(name) = NameExpr::cast(node) {
            self.check_reserved(name);
            self.check_strategy_only(name);
        }
        true
    }

    /// Handles `node` after its children: closes the place it opened, and the function it is.
    fn leave(&mut self, node: SyntaxNode<'a>) {
        if self
            .frames
            .last()
            .is_some_and(|frame| frame.node == node.id())
        {
            self.frames.pop();
        }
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
        self.current = Some(Function {
            id: self.names.declared_by(function.syntax().id()),
            node: Some(function.syntax().id()),
            ..Function::default()
        });
        self.frames.push(Frame {
            node: function.syntax().id(),
            place: Place::Function,
        });
    }

    /// Marks the blocks of an `if` statement, and the conditions of its `else if`s, which run only
    /// on some bars (ADR 0021).
    fn open_if(&mut self, statement: IfStmt<'a>) {
        for (at, branch) in statement.branches().counted().enumerate() {
            if at > 0
                && let Some(condition) = branch.condition()
            {
                self.pending
                    .insert(condition.syntax().id(), Place::ElseIfCondition);
            }
            if let Some(block) = branch.block() {
                self.pending
                    .insert(block.syntax().id(), Place::Block(Keyword::If));
            }
        }
        if let Some(block) = statement.else_branch().and_then(ElseBranch::block) {
            self.pending
                .insert(block.syntax().id(), Place::Block(Keyword::If));
        }
    }

    /// Marks the branches of an `if` expression, and the conditions of its `else if`s.
    fn open_if_expression(&mut self, expression: IfExpr<'a>) {
        for (at, branch) in expression.branches().counted().enumerate() {
            let condition = branch.condition().filter(|_| at > 0);
            for part in condition.into_iter().chain(branch.value()) {
                self.pending.insert(part.syntax().id(), Place::IfExpression);
            }
        }
        if let Some(value) = expression.else_branch().and_then(ElseExprBranch::value) {
            self.pending
                .insert(value.syntax().id(), Place::IfExpression);
        }
    }

    /// Marks the right side of each `and` and `or` in `binary`.
    fn open_logic(&mut self, binary: BinaryExpr<'a>) {
        for step in binary.steps().counted() {
            let place = match step.op() {
                Some(BinaryOp::And) => Place::RightOfAnd,
                Some(BinaryOp::Or) => Place::RightOfOr,
                Some(
                    BinaryOp::Coalesce
                    | BinaryOp::Equal
                    | BinaryOp::NotEqual
                    | BinaryOp::Less
                    | BinaryOp::LessOrEqual
                    | BinaryOp::Greater
                    | BinaryOp::GreaterOrEqual
                    | BinaryOp::Add
                    | BinaryOp::Subtract
                    | BinaryOp::Multiply
                    | BinaryOp::Divide
                    | BinaryOp::Mod
                    | _,
                )
                | None => continue,
            };
            if let Some(operand) = step.operand {
                self.pending.insert(operand.syntax().id(), place);
            }
        }
    }

    /// Works out the bounds of a `for`, and marks its block.
    fn open_loop(&mut self, statement: ForStmt<'a>) {
        let bounds = if statement.range_operator().is_some() {
            let ends = [statement.range_start(), statement.range_end()];
            let constant = ends.into_iter().flatten().all(|end| {
                matches!(
                    self.folder.fold(end, Rule::Constant),
                    Constness::Constant(_)
                )
            });
            if constant {
                Bounds::ConstantRange
            } else {
                Bounds::Range
            }
        } else {
            Bounds::List
        };
        if let Some(block) = statement.block() {
            let place = Place::Loop {
                node: statement.syntax().id(),
                bounds,
            };
            self.pending.insert(block.syntax().id(), place);
        }
    }

    /// Checks that `statement` is at the top level (GRAMMAR.md §5), and marks its block.
    fn check_when(&mut self, statement: WhenStmt<'a>) {
        if let Some(inside) = self.enclosing() {
            let span = keyword_span(statement.syntax(), SyntaxKind::WhenKw);
            self.push_error(span, PlacementError::WhenNotAtTopLevel { inside });
        }
        if let Some(block) = statement.block() {
            self.pending
                .insert(block.syntax().id(), Place::Block(Keyword::When));
        }
    }

    /// Checks that the `state` `node` is outside `if`, `when` and `for` blocks, and not after an
    /// early `return` (GRAMMAR.md §5). One in a function makes the function stateful.
    fn check_state(&mut self, node: SyntaxNode<'a>) {
        if let Some(function) = &mut self.current {
            function.stateful = true;
        }
        let found = self
            .frames
            .iter()
            .counted()
            .find_map(|frame| block_keyword(&frame.place));
        // The early `return` comes first: moving this out of its own block would still leave it
        // after the `return`.
        let error = match (self.returned_before(node.id()), found) {
            (Some(block), _) => PlacementError::StateAfterReturn { block },
            (None, Some(block)) => PlacementError::StateInBlock { block },
            (None, None) => return,
        };
        self.push_error(keyword_span(node, SyntaxKind::StateKw), error);
    }

    /// Checks the call and the reads of history in `postfix`.
    fn check_postfix(&mut self, postfix: PostfixExpr<'a>) {
        let first = postfix.suffixes().next();
        if let (Some(Expr::Name(name)), Some(Suffix::Call(call))) = (postfix.base(), first) {
            self.check_call(postfix, name, call);
        }
        // Looked up once, because an expression may have as many suffixes as fit in a script.
        let bars_field_read = self.bars_field_read(postfix);
        for suffix in postfix.suffixes().counted() {
            if let Suffix::Index(index) = suffix {
                self.check_read(postfix, index, bars_field_read);
            }
        }
    }

    /// Checks the call `call` of the name `name`, which `postfix` starts with.
    fn check_call(&mut self, postfix: PostfixExpr<'a>, name: NameExpr<'a>, call: CallSuffix<'a>) {
        let span = name.syntax().span();
        match self.names.resolution(name.syntax().id()) {
            Some(Resolution::Builtin(builtin)) => {
                self.allow_constants(builtin, call);
                match builtin.role {
                    // A reserved name's error is at the name, from `check_reserved`.
                    Role::Plain | Role::Reserved(_) => {}
                    Role::Stateful => {
                        let kind = StatefulKind::Builtin(builtin);
                        self.check_stateful_call(span, call.syntax().id(), kind, postfix);
                    }
                    Role::Output(gap) => self.check_output(span, gap),
                    Role::Effect => {
                        // An order in an indicator or a library has `check_strategy_only`'s error
                        // at its name. Moving it into `when` wouldn't help, so it gets no second
                        // one.
                        if self.strategy_only_error(builtin).is_none() {
                            self.check_effect(span);
                        }
                    }
                }
            }
            Some(Resolution::Declared(id)) => self.check_function_call(postfix, span, id, call),
            Some(Resolution::Unresolved) | None => {}
        }
    }

    /// Notes each bare name `call` passes where `builtin` takes that constant written as itself,
    /// such as `all` in `exit(all)`.
    fn allow_constants(&mut self, builtin: &'static Builtin, call: CallSuffix<'a>) {
        let Some(signature) = builtin.signature else {
            return;
        };
        for (arg, param) in call.args().zip(signature.params).counted() {
            if arg.name().is_some() {
                break;
            }
            if let ParamType::Constant(_) = param.ty
                && let Some(Expr::Name(name)) = arg.value()
            {
                self.allowed_constants.insert(name.syntax().id());
            }
        }
    }

    /// Checks a call at `span` of the declaration `id`, if it's a function: that it isn't the
    /// function the call is in and, if the function is stateful, where the call is.
    fn check_function_call(
        &mut self,
        postfix: PostfixExpr<'a>,
        span: Span,
        id: DeclarationId,
        call: CallSuffix<'a>,
    ) {
        if self
            .current
            .as_ref()
            .is_some_and(|current| current.id == Some(id))
        {
            self.push_error(span, PlacementError::FunctionCallsItself);
            return;
        }
        let stateful = self
            .functions
            .get(&id)
            .is_some_and(|function| function.stateful);
        if stateful {
            let kind = StatefulKind::Function(id);
            self.check_stateful_call(span, call.syntax().id(), kind, postfix);
        }
    }

    /// Checks the read of history `index` in `postfix`: a computed value's is a stateful call
    /// (ADR 0003), and that of a parameter, a `let` or a `state` in a function makes the function
    /// stateful, because each call keeps its own copy of that history (ADR 0006). `bars_field_read` is
    /// the `[…]` in `postfix` that reads a field of a `bars(…)` call, if it has one.
    fn check_read(
        &mut self,
        postfix: PostfixExpr<'a>,
        index: IndexSuffix<'a>,
        bars_field_read: Option<NodeId>,
    ) {
        let node = index.syntax().id();
        let reads = self.history.reads();
        count_steps(1);
        let Ok(at) = reads.binary_search_by_key(&node, |read| read.suffix) else {
            // A read with an error of its own.
            return;
        };
        let Some(read) = reads.get(at) else {
            return;
        };
        match read.of {
            HistoryOf::Computed if bars_field_read != Some(node) => {
                let start = postfix.syntax().span().start;
                let span = Span::new(start, index.syntax().span().end);
                let kind = StatefulKind::ComputedHistory;
                self.check_stateful_call(span, node, kind, postfix);
            }
            HistoryOf::Declaration(id) if self.is_kept_per_call(id) => {
                if let Some(function) = &mut self.current {
                    function.stateful = true;
                }
            }
            HistoryOf::Computed | HistoryOf::Declaration(_) | HistoryOf::Builtin(_) => {}
        }
    }

    /// The `[…]` in `postfix` that reads a field of a `bars(…)` call, as in `bars(1d).close[1]`,
    /// which the engine supplies and isn't a stateful call (GRAMMAR.md §5).
    fn bars_field_read(&self, postfix: PostfixExpr<'a>) -> Option<NodeId> {
        let Some(Expr::Name(name)) = postfix.base() else {
            return None;
        };
        let resolution = self.names.resolution(name.syntax().id());
        if !matches!(resolution, Some(Resolution::Builtin(builtin)) if builtin.name == "bars") {
            return None;
        }
        let mut suffixes = postfix.suffixes().counted();
        let Some(Suffix::Call(_)) = suffixes.next() else {
            return None;
        };
        match suffixes.find(|suffix| !matches!(suffix, Suffix::Field(_))) {
            Some(Suffix::Index(index)) => Some(index.syntax().id()),
            _ => None,
        }
    }

    /// Whether the declaration `id`, read in a function, is the function's own, so each call of it
    /// keeps its own history: a parameter, a `let` or a `state`. A function can't see the script's
    /// `let` and `state` (LANGUAGE.md §9), and an input's history is the script's.
    fn is_kept_per_call(&self, id: DeclarationId) -> bool {
        self.names.declaration(id).is_some_and(|declaration| {
            matches!(
                declaration.kind,
                DeclarationKind::Parameter | DeclarationKind::Let | DeclarationKind::State
            )
        })
    }

    /// Records a stateful call `node` of `kind`, at `span`, and checks it runs on every bar
    /// (LANGUAGE.md §9). `postfix` is the expression it's in, whose arguments an error covers.
    fn check_stateful_call(
        &mut self,
        span: Span,
        node: NodeId,
        kind: StatefulKind,
        postfix: PostfixExpr<'a>,
    ) {
        self.stateful_calls.push(StatefulCall { node, kind });
        let mut skipped = self.returned_before(node).map(Skipped::AfterReturn);
        for frame in self.frames.iter().counted() {
            let place = match &frame.place {
                Place::Function => continue,
                Place::Block(keyword) => Skipped::Block(*keyword),
                Place::ElseIfCondition => Skipped::ElseIfCondition,
                Place::IfExpression => Skipped::IfExpression,
                Place::RightOfAnd => Skipped::RightOfAnd,
                Place::RightOfOr => Skipped::RightOfOr,
                Place::Loop {
                    node: statement,
                    bounds,
                } => match bounds {
                    Bounds::ConstantRange => {
                        self.unrolled_loops.insert(*statement);
                        if !self.returns.any_in(*statement) {
                            continue;
                        }
                        Skipped::LoopWithReturn
                    }
                    Bounds::Range => Skipped::LoopWithoutConstantBounds,
                    Bounds::List => Skipped::LoopOverList,
                },
            };
            skipped = skipped.or(Some(place));
        }
        if let Some(function) = &mut self.current {
            function.stateful = true;
        }
        if let Some(place) = skipped
            && span.start >= self.quiet_until
        {
            self.push_error(
                span,
                PlacementError::StatefulCallNotEveryBar { place, kind },
            );
            self.quiet_until = postfix.syntax().span().end;
        }
    }

    /// The keyword of the outermost block around the early `return` that `node` comes after, in the
    /// function the walk is in, if there is one (ADR 0026).
    fn returned_before(&self, node: NodeId) -> Option<Keyword> {
        self.returns
            .block_before(self.current.as_ref()?.node?, node)
    }

    /// Checks that the output at `span` is at the top level of the script (BUILTINS.md §13).
    fn check_output(&mut self, span: Span, gap: Gap) {
        if self.current.is_some() {
            self.push_error(span, PlacementError::FunctionCallsOutput);
            return;
        }
        let found = self
            .frames
            .iter()
            .counted()
            .find_map(|frame| block_keyword(&frame.place));
        if let Some(block) = found {
            self.push_error(span, PlacementError::OutputInBlock { block, gap });
        }
    }

    /// Checks that the effect at `span` is inside `when` (BUILTINS.md §14).
    fn check_effect(&mut self, span: Span) {
        if self.current.is_some() {
            self.push_error(span, PlacementError::FunctionCallsEffect);
            return;
        }
        let in_when = self
            .frames
            .iter()
            .counted()
            .any(|frame| matches!(frame.place, Place::Block(Keyword::When)));
        if !in_when {
            let block = self
                .frames
                .iter()
                .counted()
                .find_map(|frame| block_keyword(&frame.place));
            self.push_error(span, PlacementError::EffectOutsideWhen { block });
        }
    }

    /// Checks a name that means a reserved built-in: `all` goes only where a call takes it, as in
    /// `exit(all)`, and `live` nowhere (BUILTINS.md §3).
    fn check_reserved(&mut self, name: NameExpr<'a>) {
        let node = name.syntax().id();
        let Some(Resolution::Builtin(builtin)) = self.names.resolution(node) else {
            return;
        };
        let Role::Reserved(reserved_use) = builtin.role else {
            return;
        };
        let error = match reserved_use {
            ReservedUse::InExit if self.allowed_constants.remove(&node) => return,
            ReservedUse::InExit => PlacementError::AllOutsideExit,
            ReservedUse::HostOnly => PlacementError::HostColorUsed,
        };
        self.push_error(name.syntax().span(), error);
    }

    /// Checks a name that means a built-in for strategies only, such as `enter` or `position`, is
    /// in a strategy (BUILTINS.md §14 and §15). One that's assigned has the names pass's error, in
    /// a strategy too.
    fn check_strategy_only(&mut self, name: NameExpr<'a>) {
        let node = name.syntax().id();
        if let Some(Resolution::Builtin(builtin)) = self.names.resolution(node)
            && self.assigned != Some(node)
            && let Some(error) = self.strategy_only_error(builtin)
        {
            self.push_error(name.syntax().span(), error);
        }
    }

    /// The error for using `builtin` in this kind of script, if it's for strategies only. A script
    /// with no header has a syntax error already, so it gets none.
    fn strategy_only_error(&self, builtin: &'static Builtin) -> Option<PlacementError> {
        match (builtin.scripts, self.script_kind) {
            (Scripts::All, _)
            | (Scripts::StrategiesOnly, ScriptKind::Strategy | ScriptKind::Unknown) => None,
            (Scripts::StrategiesOnly, ScriptKind::Indicator) => {
                Some(PlacementError::StrategyOnlyInIndicator)
            }
            (Scripts::StrategiesOnly, ScriptKind::Library) => {
                Some(PlacementError::StrategyOnlyInLibrary { builtin })
            }
        }
    }

    /// The outermost block or function open, for a statement that only goes at the top level.
    fn enclosing(&self) -> Option<Enclosing> {
        self.frames
            .iter()
            .counted()
            .find_map(|frame| match frame.place {
                Place::Function => Some(Enclosing::Function),
                Place::Block(keyword) => Some(Enclosing::Block(keyword)),
                Place::Loop { .. } => Some(Enclosing::Block(Keyword::For)),
                Place::ElseIfCondition
                | Place::IfExpression
                | Place::RightOfAnd
                | Place::RightOfOr => None,
            })
    }

    fn push_error(&mut self, span: Span, error: PlacementError) {
        self.errors
            .push(CheckError::new(span, CheckErrorKind::Placement(error)));
    }

    /// Gives back what the walk found.
    fn finish(mut self) -> Placement {
        let (errors, more_errors) = self.errors.into_sorted();
        count_steps(self.stateful_calls.len());
        self.stateful_calls.sort_by_key(|call| call.node);
        Placement {
            stateful_calls: self.stateful_calls,
            stateful_functions: self
                .functions
                .into_iter()
                .filter(|(_, function)| function.stateful)
                .map(|(id, _)| id)
                .collect(),
            unrolled_loops: self.unrolled_loops.into_iter().collect(),
            errors,
            more_errors,
        }
    }
}

/// The keyword of the block `place` is, if it's a block.
const fn block_keyword(place: &Place) -> Option<Keyword> {
    match place {
        Place::Block(keyword) => Some(*keyword),
        Place::Loop { .. } => Some(Keyword::For),
        Place::Function
        | Place::ElseIfCondition
        | Place::IfExpression
        | Place::RightOfAnd
        | Place::RightOfOr => None,
    }
}

/// The span of the keyword of kind `keyword` that starts `node`, or the node's if it has none.
fn keyword_span(node: SyntaxNode<'_>, keyword: SyntaxKind) -> Span {
    node.tokens()
        .find(|token| token.kind() == keyword)
        .map_or_else(|| node.span(), SyntaxToken::span)
}
