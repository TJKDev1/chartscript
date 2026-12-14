//! The walk that checks where each statement and call goes, in source order.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AstNode, BinaryExpr, BinaryOp, CallSuffix, ElseBranch, ElseExprBranch, Expr, FnDecl, ForStmt,
    IfExpr, IfStmt, IndexSuffix, InputDecl, InputDefault, NameExpr, PostfixExpr, Suffix, UnaryOp,
    WhenStmt,
};
use chartscript_syntax::{Children, NodeId, Span, SyntaxKind, SyntaxNode, SyntaxToken, SyntaxTree};

use super::{Placement, StatefulCall, StatefulKind};
use crate::builtins::{Builtin, BuiltinKind, Gap, ParamType, Role};
use crate::errors::{
    CheckError, CheckErrorKind, Enclosing, KeptErrors, Keyword, PlacementError, Skipped, Stateful,
};
use crate::history::{History, HistoryOf};
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::written::plain_name;

pub(super) struct Walker<'a> {
    tree: &'a SyntaxTree,
    names: &'a Names,
    history: &'a History,
    /// The places open now that limit what may go in them, outermost first.
    frames: Vec<Frame>,
    /// The place each node the walk hasn't reached yet opens, such as an `if`'s block.
    pending: BTreeMap<NodeId, Place>,
    /// What the walk found in each function's body, once it's left the body.
    functions: BTreeMap<DeclarationId, Function>,
    /// The function whose body the walk is in, and what it found there so far.
    current: Option<(Option<DeclarationId>, Function)>,
    /// The bare names `all` that a call passes where it takes `all`, as in `exit(all)`.
    allowed_constants: BTreeSet<NodeId>,
    stateful_calls: Vec<StatefulCall>,
    unrolled_loops: BTreeSet<NodeId>,
    /// An error about a stateful call that starts before this offset is left out: the error about
    /// the call around it already covers it, as moving that call moves its arguments too.
    quiet_until: u32,
    errors: KeptErrors,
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
#[derive(Clone, Debug)]
enum Bounds {
    /// Constants, given the parameters they read are (ADR 0006).
    Constant(Vec<DeclarationId>),
    NotConstant,
    /// A loop over a list.
    List,
}

/// Whether an expression is a constant: a literal, an input whose default isn't a series, or
/// arithmetic on them (BUILTINS.md §2).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Constness {
    /// A constant, given the parameters it reads are (ADR 0006).
    Constant(Vec<DeclarationId>),
    NotConstant,
}

/// What the walk found in a function's body.
#[derive(Clone, Debug, Default)]
struct Function {
    /// Its parameters in order, `None` for one the names pass didn't declare.
    params: Vec<Option<DeclarationId>>,
    stateful: bool,
    /// The parameters every call passes a constant, because they bound a `for` that holds a
    /// stateful call, directly or through the functions the body calls (ADR 0006).
    needs_constant: BTreeSet<DeclarationId>,
}

impl<'a> Walker<'a> {
    pub(super) fn new(tree: &'a SyntaxTree, names: &'a Names, history: &'a History) -> Self {
        Self {
            tree,
            names,
            history,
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

    /// Walks the tree in source order, with an explicit stack of the nodes open, and returns
    /// what it found.
    pub(super) fn run(mut self) -> Placement {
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
        let kind = node.kind();
        let broken = self
            .tree
            .broken_statements()
            .binary_search(&node.id())
            .is_ok();
        if kind == SyntaxKind::Error || broken {
            return false;
        }
        if let Some(place) = self.pending.remove(&node.id()) {
            self.frames.push(Frame {
                node: node.id(),
                place,
            });
        }
        if let Some(function) = FnDecl::cast(node) {
            self.enter_function(function);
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
        } else if let Some(binary) = BinaryExpr::cast(node) {
            self.open_logic(binary);
        } else if let Some(postfix) = PostfixExpr::cast(node) {
            self.check_postfix(postfix);
        } else if let Some(name) = NameExpr::cast(node) {
            self.check_reserved(name);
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
            && let Some((Some(id), function)) = self.current.take()
        {
            self.functions.insert(id, function);
        }
    }

    /// Opens the body of `function`.
    fn enter_function(&mut self, function: FnDecl<'a>) {
        let id = self.names.declared_by(function.syntax().id());
        let params = function
            .params()
            .map(|param| self.names.declared_by(param.syntax().id()))
            .collect();
        let found = Function {
            params,
            ..Function::default()
        };
        self.current = Some((id, found));
        self.frames.push(Frame {
            node: function.syntax().id(),
            place: Place::Function,
        });
    }

    /// Marks the blocks of an `if` statement, and the conditions of its `else if`s, which run only
    /// on some bars (ADR 0021).
    fn open_if(&mut self, statement: IfStmt<'a>) {
        for (at, branch) in statement.branches().enumerate() {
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
        for (at, branch) in expression.branches().enumerate() {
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
        for step in binary.steps() {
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
            let mut params = Vec::new();
            let mut constant = true;
            for bound in [statement.range_start(), statement.range_end()]
                .into_iter()
                .flatten()
            {
                match self.constness(bound) {
                    Constness::Constant(found) => params.extend(found),
                    Constness::NotConstant => constant = false,
                }
            }
            if constant {
                Bounds::Constant(params)
            } else {
                Bounds::NotConstant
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

    /// Checks that the `state` `node` is outside `if`, `when` and `for` blocks (GRAMMAR.md §5).
    /// One in a function makes the function stateful.
    fn check_state(&mut self, node: SyntaxNode<'a>) {
        if let Some((_, function)) = &mut self.current {
            function.stateful = true;
        }
        let found = self
            .in_scope()
            .iter()
            .find_map(|frame| block_keyword(&frame.place));
        if let Some(block) = found {
            let span = keyword_span(node, SyntaxKind::StateKw);
            self.push_error(span, PlacementError::StateInBlock { block });
        }
    }

    /// Checks the call and the reads of history in `postfix`.
    fn check_postfix(&mut self, postfix: PostfixExpr<'a>) {
        let first = postfix.suffixes().next();
        if let (Some(Expr::Name(name)), Some(Suffix::Call(call))) = (postfix.base(), first) {
            self.check_call(postfix, name, call);
        }
        for suffix in postfix.suffixes() {
            if let Suffix::Index(index) = suffix {
                self.check_read(postfix, index);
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
                    Role::Plain => {}
                    Role::Stateful => {
                        let kind = StatefulKind::Builtin(builtin);
                        self.place_stateful(span, call.syntax().id(), kind, postfix);
                    }
                    Role::Output(gap) => self.place_output(span, gap),
                    Role::Effect => self.place_effect(span),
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
        for (arg, param) in call.args().zip(signature.params) {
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
    /// function the call is in, that it passes a constant where one is needed, and, if the
    /// function is stateful, where the call is.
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
            .is_some_and(|(current, _)| *current == Some(id))
        {
            self.push_error(span, PlacementError::FunctionCallsItself);
            return;
        }
        let Some(function) = self.functions.get(&id) else {
            return;
        };
        let stateful = function.stateful;
        // Every parameter is passed in order (LANGUAGE.md §7). A named one has an error already.
        let needed: Vec<(Expr<'a>, DeclarationId)> = call
            .args()
            .map_while(|arg| arg.name().is_none().then(|| arg.value()))
            .zip(&function.params)
            .filter_map(|(value, declared)| {
                let param = (*declared)?;
                function
                    .needs_constant
                    .contains(&param)
                    .then_some((value?, param))
            })
            .collect();
        for (value, param) in needed {
            self.check_constant_argument(value, id, param);
        }
        if stateful {
            let kind = StatefulKind::Function(id);
            self.place_stateful(span, call.syntax().id(), kind, postfix);
        }
    }

    /// Checks that `value`, passed to the parameter `param` of the function `function`, is a
    /// constant (ADR 0006). One that reads the parameters of the function the call is in makes
    /// them need constants too.
    fn check_constant_argument(
        &mut self,
        value: Expr<'a>,
        function: DeclarationId,
        param: DeclarationId,
    ) {
        match self.constness(value) {
            Constness::Constant(params) => {
                if let Some((_, current)) = &mut self.current {
                    current.needs_constant.extend(params);
                }
            }
            Constness::NotConstant => {
                let name = |id| self.names.declaration(id).map(|found| found.name);
                let (Some(function_name), Some(parameter)) = (name(function), name(param)) else {
                    return;
                };
                let error = PlacementError::LoopBoundNotConstant {
                    function: function_name,
                    parameter,
                };
                self.push_error(value.syntax().span(), error);
            }
        }
    }

    /// Checks the read of history `index` in `postfix`: a computed value's is a stateful call
    /// (ADR 0003), and a parameter's makes the function stateful (ADR 0006).
    fn check_read(&mut self, postfix: PostfixExpr<'a>, index: IndexSuffix<'a>) {
        let node = index.syntax().id();
        let reads = self.history.reads();
        let Ok(at) = reads.binary_search_by_key(&node, |read| read.suffix) else {
            // A read with an error of its own.
            return;
        };
        let Some(read) = reads.get(at) else {
            return;
        };
        match read.of {
            HistoryOf::Computed if !self.is_bars_field(postfix, index) => {
                let start = postfix.syntax().span().start;
                let span = Span::new(start, index.syntax().span().end);
                let kind = StatefulKind::ComputedHistory;
                self.place_stateful(span, node, kind, postfix);
            }
            HistoryOf::Declaration(id) if self.is_parameter(id) => {
                if let Some((_, function)) = &mut self.current {
                    function.stateful = true;
                }
            }
            HistoryOf::Computed | HistoryOf::Declaration(_) | HistoryOf::Builtin(_) => {}
        }
    }

    /// Whether the read `index` in `postfix` reads a field of a `bars(…)` call, as in
    /// `bars(1d).close[1]`, which the engine supplies and isn't a stateful call (GRAMMAR.md §5).
    fn is_bars_field(&self, postfix: PostfixExpr<'a>, index: IndexSuffix<'a>) -> bool {
        let Some(Expr::Name(name)) = postfix.base() else {
            return false;
        };
        let resolution = self.names.resolution(name.syntax().id());
        if !matches!(resolution, Some(Resolution::Builtin(builtin)) if builtin.name == "bars") {
            return false;
        }
        let mut suffixes = postfix.suffixes();
        if !matches!(suffixes.next(), Some(Suffix::Call(_))) {
            return false;
        }
        for suffix in suffixes {
            match suffix {
                Suffix::Index(found) => return found.syntax().id() == index.syntax().id(),
                Suffix::Field(_) => {}
                Suffix::Call(_) | _ => return false,
            }
        }
        false
    }

    /// Whether the declaration `id` is a function's parameter.
    fn is_parameter(&self, id: DeclarationId) -> bool {
        self.names
            .declaration(id)
            .is_some_and(|declaration| declaration.kind == DeclarationKind::Parameter)
    }

    /// Records a stateful call `node` of `kind`, at `span`, and checks it runs on every bar
    /// (LANGUAGE.md §9). `postfix` is the expression it's in, whose arguments an error covers.
    fn place_stateful(
        &mut self,
        span: Span,
        node: NodeId,
        kind: StatefulKind,
        postfix: PostfixExpr<'a>,
    ) {
        self.stateful_calls.push(StatefulCall { node, kind });
        let mut skipped = None;
        let mut loops = Vec::new();
        let mut needed = Vec::new();
        for frame in self.in_scope() {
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
                    Bounds::Constant(params) => {
                        loops.push(*statement);
                        needed.extend(params.iter().copied());
                        continue;
                    }
                    Bounds::NotConstant => Skipped::LoopWithoutConstantBounds,
                    Bounds::List => Skipped::LoopOverList,
                },
            };
            skipped = skipped.or(Some(place));
        }
        if let Some((_, function)) = &mut self.current {
            function.stateful = true;
            function.needs_constant.extend(needed);
        }
        self.unrolled_loops.extend(loops);
        let call = match kind {
            StatefulKind::Builtin(_) | StatefulKind::Function(_) => Stateful::Call,
            StatefulKind::ComputedHistory => Stateful::ComputedHistory,
        };
        if let Some(place) = skipped
            && span.start >= self.quiet_until
        {
            self.push_error(span, PlacementError::StatefulCallSkipped { place, call });
            self.quiet_until = postfix.syntax().span().end;
        }
    }

    /// Checks that the output at `span` is at the top level of the script (BUILTINS.md §13).
    fn place_output(&mut self, span: Span, gap: Gap) {
        if self.current.is_some() {
            self.push_error(span, PlacementError::FunctionCallsOutput);
        } else if let Some(block) = self
            .frames
            .iter()
            .find_map(|frame| block_keyword(&frame.place))
        {
            self.push_error(span, PlacementError::OutputInBlock { block, gap });
        }
    }

    /// Checks that the effect at `span` is inside `when` (BUILTINS.md §14).
    fn place_effect(&mut self, span: Span) {
        if self.current.is_some() {
            self.push_error(span, PlacementError::FunctionCallsEffect);
            return;
        }
        let in_when = self
            .frames
            .iter()
            .any(|frame| matches!(frame.place, Place::Block(Keyword::When)));
        if !in_when {
            let block = self
                .frames
                .iter()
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
        if builtin.kind != BuiltinKind::Reserved || self.allowed_constants.remove(&node) {
            return;
        }
        let error = if builtin.name == "live" {
            PlacementError::HostColor
        } else {
            PlacementError::AllOutsideExit
        };
        self.push_error(name.syntax().span(), error);
    }

    /// Whether `expr` is a constant, and the parameters it reads if it is (BUILTINS.md §2,
    /// ADR 0006). A loop over a stack, so brackets nested to the limit need no deep native stack.
    fn constness(&self, expr: Expr<'a>) -> Constness {
        let mut params = Vec::new();
        let mut stack = Vec::from([expr]);
        while let Some(found) = stack.pop() {
            let constant = match found {
                Expr::Literal(_) => true,
                Expr::Paren(paren) => {
                    stack.extend(paren.expr());
                    true
                }
                Expr::Unary(unary) if unary.op() == Some(UnaryOp::Negate) => {
                    stack.extend(unary.operand());
                    true
                }
                Expr::Binary(binary) => {
                    stack.extend(binary.first());
                    stack.extend(binary.steps().filter_map(|step| step.operand));
                    binary
                        .steps()
                        .all(|step| step.op().is_some_and(is_arithmetic))
                }
                Expr::Name(name) => self.is_constant_name(name, &mut params),
                Expr::Unary(_)
                | Expr::IsNa(_)
                | Expr::If(_)
                | Expr::Postfix(_)
                | Expr::Text(_)
                | _ => false,
            };
            if !constant {
                return Constness::NotConstant;
            }
        }
        Constness::Constant(params)
    }

    /// Whether `name` is a constant: an input whose default isn't a series, or a parameter, which
    /// is added to `params`. A name with an error of its own counts as one, so it gets no second
    /// error.
    fn is_constant_name(&self, name: NameExpr<'a>, params: &mut Vec<DeclarationId>) -> bool {
        let id = match self.names.resolution(name.syntax().id()) {
            Some(Resolution::Declared(id)) => id,
            Some(Resolution::Builtin(_)) => return false,
            Some(Resolution::Unresolved) | None => return true,
        };
        let Some(declaration) = self.names.declaration(id) else {
            return true;
        };
        if declaration.skipped {
            return true;
        }
        match declaration.kind {
            DeclarationKind::Input => !self.is_series_input(declaration.node),
            DeclarationKind::Parameter => {
                params.push(id);
                true
            }
            DeclarationKind::Let
            | DeclarationKind::State
            | DeclarationKind::Function
            | DeclarationKind::LoopVariable
            | DeclarationKind::Library => false,
        }
    }

    /// Whether the input `node` has a series for its default, such as `close`, so it's a column
    /// the user picks and not a constant (BUILTINS.md §11).
    fn is_series_input(&self, node: NodeId) -> bool {
        let default = self
            .tree
            .node(node)
            .and_then(InputDecl::cast)
            .and_then(InputDecl::default)
            .and_then(InputDefault::value);
        let Some(name) = default.and_then(plain_name) else {
            return false;
        };
        matches!(
            self.names.resolution(name.syntax().id()),
            Some(Resolution::Builtin(builtin)) if builtin.kind == BuiltinKind::Value
        )
    }

    /// The outermost block or function open, for a statement that only goes at the top level.
    fn enclosing(&self) -> Option<Enclosing> {
        self.frames.iter().find_map(|frame| match frame.place {
            Place::Function => Some(Enclosing::Function),
            Place::Block(keyword) => Some(Enclosing::Block(keyword)),
            Place::Loop { .. } => Some(Enclosing::Block(Keyword::For)),
            Place::ElseIfCondition | Place::IfExpression | Place::RightOfAnd | Place::RightOfOr => {
                None
            }
        })
    }

    /// The places open in the function the walk is in, or in the script outside its functions.
    fn in_scope(&self) -> &[Frame] {
        let start = self
            .frames
            .iter()
            .rposition(|frame| matches!(frame.place, Place::Function))
            .map_or(0, |at| at.saturating_add(1));
        self.frames.get(start..).unwrap_or_default()
    }

    fn push_error(&mut self, span: Span, error: PlacementError) {
        self.errors.push(CheckError {
            span,
            kind: CheckErrorKind::Placement(error),
        });
    }

    /// Gives back what the walk found.
    fn finish(mut self) -> Placement {
        let (errors, more_errors) = self.errors.into_sorted();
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

/// Whether `op` is arithmetic, which keeps a constant a constant (BUILTINS.md §2).
const fn is_arithmetic(op: BinaryOp) -> bool {
    match op {
        BinaryOp::Add
        | BinaryOp::Subtract
        | BinaryOp::Multiply
        | BinaryOp::Divide
        | BinaryOp::Mod => true,
        BinaryOp::Or
        | BinaryOp::And
        | BinaryOp::Coalesce
        | BinaryOp::Equal
        | BinaryOp::NotEqual
        | BinaryOp::Less
        | BinaryOp::LessOrEqual
        | BinaryOp::Greater
        | BinaryOp::GreaterOrEqual
        | _ => false,
    }
}
