//! Views of statements and blocks (GRAMMAR.md §4, "Statements").

use super::expressions::Expr;
use super::{child, children, op_of, own_tokens, sides, token, token_of, view_enum, views};
use crate::token::SyntaxKind;
use crate::tree::{SyntaxNode, SyntaxToken};

views! {
    /// `let fast = ema(close, 12)`: `let_decl`.
    LetDecl;
    /// `state count = 0`: `state_decl`.
    StateDecl;
    /// `if a { … } else if b { … } else { … }`: `if_stmt`, with its `else if` branches flat.
    IfStmt;
    /// `if a { … }`, or `else if a { … }` after the first branch.
    IfBranch;
    /// `else { … }`.
    ElseBranch;
    /// `when crossed on close { … }`: `when_stmt`.
    WhenStmt;
    /// `on close`: `when_timing`.
    WhenTiming;
    /// `for i in 0..length { … }` or `for p in pivots { … }`: `for_stmt`.
    ForStmt;
    /// `return value`: `return_stmt`.
    ReturnStmt;
    /// `total += x`: a `name_stmt` with an `assign_op`.
    AssignStmt;
    /// `plot(r, "RSI")`: a `name_stmt` without one, a call.
    ExprStmt;
    /// `{ … }`: `block`.
    Block;
}

view_enum! {
    /// A statement: `statement`.
    Stmt {
        /// `let …`
        Let(LetDecl),
        /// `state …`
        State(StateDecl),
        /// `if … { … }`
        If(IfStmt),
        /// `when … { … }`
        When(WhenStmt),
        /// `for … { … }`
        For(ForStmt),
        /// `return …`
        Return(ReturnStmt),
        /// `name = …`, `name += …`, …
        Assign(AssignStmt),
        /// A call.
        Expr(ExprStmt),
    }
}

impl<'a> LetDecl<'a> {
    /// The name declared.
    #[must_use]
    pub fn name(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Ident)
    }

    /// The value after `=`.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        sides(self.0, &[SyntaxKind::Equals]).and_then(|(_, value)| value)
    }
}

impl<'a> StateDecl<'a> {
    /// The name declared.
    #[must_use]
    pub fn name(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Ident)
    }

    /// The initial value after `=`.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        sides(self.0, &[SyntaxKind::Equals]).and_then(|(_, value)| value)
    }
}

impl<'a> IfStmt<'a> {
    /// The branches with a condition: the `if`, then each `else if`.
    pub fn branches(self) -> impl Iterator<Item = IfBranch<'a>> + 'a {
        children(self.0)
    }

    /// The `else` branch at the end, if there is one.
    #[must_use]
    pub fn else_branch(self) -> Option<ElseBranch<'a>> {
        child(self.0)
    }
}

impl<'a> IfBranch<'a> {
    /// The condition.
    #[must_use]
    pub fn condition(self) -> Option<Expr<'a>> {
        child(self.0)
    }

    /// The block run when the condition holds.
    #[must_use]
    pub fn block(self) -> Option<Block<'a>> {
        child(self.0)
    }
}

impl<'a> ElseBranch<'a> {
    /// The block.
    #[must_use]
    pub fn block(self) -> Option<Block<'a>> {
        child(self.0)
    }
}

impl<'a> WhenStmt<'a> {
    /// The condition whose change fires the block.
    #[must_use]
    pub fn condition(self) -> Option<Expr<'a>> {
        child(self.0)
    }

    /// `on …`, if it's written.
    #[must_use]
    pub fn timing(self) -> Option<WhenTiming<'a>> {
        child(self.0)
    }

    /// The block.
    #[must_use]
    pub fn block(self) -> Option<Block<'a>> {
        child(self.0)
    }
}

/// When a `when` fires: `when_timing` (GRAMMAR.md §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Timing {
    /// `on tick`
    Tick,
    /// `on close`
    Close,
    /// `on every bar`
    EveryBar,
    /// `on every tick`
    EveryTick,
}

impl WhenTiming<'_> {
    /// The timing, if the words after `on` name one.
    #[must_use]
    pub fn timing(self) -> Option<Timing> {
        let mut words = own_tokens(self.0)
            .skip_while(|token| token.kind() == SyntaxKind::OnKw)
            .map(SyntaxToken::text);
        match (words.next(), words.next(), words.next()) {
            (Some("tick"), None, None) => Some(Timing::Tick),
            (Some("close"), None, None) => Some(Timing::Close),
            (Some("every"), Some("bar"), None) => Some(Timing::EveryBar),
            (Some("every"), Some("tick"), None) => Some(Timing::EveryTick),
            _ => None,
        }
    }
}

/// The operators of a range, `..` and `..=`.
const RANGE_OPERATORS: [SyntaxKind; 2] = [SyntaxKind::DotDot, SyntaxKind::DotDotEquals];

impl<'a> ForStmt<'a> {
    /// The name each round binds.
    #[must_use]
    pub fn variable(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Ident)
    }

    /// The list looped over, for a loop with no `..` or `..=`.
    #[must_use]
    pub fn list(self) -> Option<Expr<'a>> {
        if self.range_operator().is_some() {
            return None;
        }
        child(self.0)
    }

    /// The start of the range, before `..` or `..=`.
    #[must_use]
    pub fn range_start(self) -> Option<Expr<'a>> {
        sides(self.0, &RANGE_OPERATORS).and_then(|(start, _)| start)
    }

    /// `..` or `..=`, if the loop is over a range.
    #[must_use]
    pub fn range_operator(self) -> Option<SyntaxToken<'a>> {
        token_of(self.0, &RANGE_OPERATORS)
    }

    /// The end of the range, after `..` or `..=`.
    #[must_use]
    pub fn range_end(self) -> Option<Expr<'a>> {
        sides(self.0, &RANGE_OPERATORS).and_then(|(_, end)| end)
    }

    /// The block run each round.
    #[must_use]
    pub fn block(self) -> Option<Block<'a>> {
        child(self.0)
    }
}

impl<'a> ReturnStmt<'a> {
    /// The value returned.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

/// An assignment's operator: `assign_op` (GRAMMAR.md §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum AssignOp {
    /// `=`
    Assign,
    /// `+=`
    Add,
    /// `-=`
    Subtract,
    /// `*=`
    Multiply,
    /// `/=`
    Divide,
}

/// Each assignment operator and its token.
const ASSIGN_OPS: [(SyntaxKind, AssignOp); 5] = [
    (SyntaxKind::Equals, AssignOp::Assign),
    (SyntaxKind::PlusEquals, AssignOp::Add),
    (SyntaxKind::MinusEquals, AssignOp::Subtract),
    (SyntaxKind::StarEquals, AssignOp::Multiply),
    (SyntaxKind::SlashEquals, AssignOp::Divide),
];

/// The tokens of the assignment operators.
fn assign_kinds() -> [SyntaxKind; 5] {
    ASSIGN_OPS.map(|(kind, _)| kind)
}

impl<'a> AssignStmt<'a> {
    /// What's assigned to: a name, or a field or item of one (`postfix`).
    #[must_use]
    pub fn target(self) -> Option<Expr<'a>> {
        sides(self.0, &assign_kinds()).and_then(|(target, _)| target)
    }

    /// The operator's token.
    #[must_use]
    pub fn operator(self) -> Option<SyntaxToken<'a>> {
        token_of(self.0, &assign_kinds())
    }

    /// The operator.
    #[must_use]
    pub fn op(self) -> Option<AssignOp> {
        op_of(&ASSIGN_OPS, self.operator()?.kind())
    }

    /// The value after the operator.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        sides(self.0, &assign_kinds()).and_then(|(_, value)| value)
    }
}

impl<'a> ExprStmt<'a> {
    /// The call.
    #[must_use]
    pub fn expr(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> Block<'a> {
    /// The statements, in order.
    pub fn statements(self) -> impl Iterator<Item = Stmt<'a>> + 'a {
        children(self.0)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{AssignOp, Stmt, Timing};
    use crate::ast::{AstNode, Expr, Item, Script};
    use crate::testing::{text, tree};
    use crate::tree::SyntaxTree;

    /// The first statement of the script.
    fn statement(built: &SyntaxTree) -> Stmt<'_> {
        let script = Script::cast(built.root()).unwrap();
        match script.items().next() {
            Some(Item::Stmt(statement)) => statement,
            other => panic!("a statement, not {other:?}"),
        }
    }

    // GRAMMAR.md §4: `let_decl`.
    #[test]
    fn a_let() {
        let built = tree("let a = 1", "(LetDecl let a = (Literal 1))");
        let Stmt::Let(decl) = statement(&built) else {
            panic!("a `let`");
        };
        assert_eq!(decl.name().unwrap().text(), "a", "the name");
        assert_eq!(text(decl.value()), Some("1"), "the value");
    }

    // GRAMMAR.md §4: `state_decl`.
    #[test]
    fn a_state() {
        let built = tree("state n = 0", "(StateDecl state n = (Literal 0))");
        let Stmt::State(decl) = statement(&built) else {
            panic!("a `state`");
        };
        assert_eq!(decl.name().unwrap().text(), "n", "the name");
        assert_eq!(text(decl.value()), Some("0"), "the value");
    }

    // ADR 0015: a missing part is `None`.
    #[test]
    fn a_declaration_without_a_value() {
        let built = tree("let a =", "(LetDecl let a =)");
        let Stmt::Let(decl) = statement(&built) else {
            panic!("a `let`");
        };
        assert!(decl.value().is_none(), "no value");
    }

    // ADR 0015: the value is the expression after `=`, never one before it.
    #[test]
    fn a_declaration_value_comes_after_the_equals() {
        let built = tree(
            "let (a) =",
            "(LetDecl let (ParenExpr '(' (NameExpr a) ')') =)",
        );
        let Stmt::Let(decl) = statement(&built) else {
            panic!("a `let`");
        };
        assert!(decl.value().is_none(), "nothing after `=`");
        let built_state = tree(
            "state (a) =",
            "(StateDecl state (ParenExpr '(' (NameExpr a) ')') =)",
        );
        let Stmt::State(state) = statement(&built_state) else {
            panic!("a `state`");
        };
        assert!(state.value().is_none(), "nothing after `=` either");
        let built_missing = tree("let a 1", "(LetDecl let a (Literal 1))");
        let Stmt::Let(no_equals) = statement(&built_missing) else {
            panic!("a `let`");
        };
        assert!(no_equals.value().is_none(), "no `=` to find the value by");
    }

    // GRAMMAR.md §4: `if_stmt`, its else-if chain flat (ADR 0015).
    #[test]
    fn an_if_chain() {
        let built = tree(
            "if a { } else if b { x() } else { }",
            "(IfStmt (IfBranch if (NameExpr a) (Block { })) \
             (IfBranch else if (NameExpr b) (Block { (ExprStmt (PostfixExpr (NameExpr x) \
             (CallSuffix '(' ')'))) })) (ElseBranch else (Block { })))",
        );
        let Stmt::If(chain) = statement(&built) else {
            panic!("an `if`");
        };
        let branches: Vec<_> = chain.branches().collect();
        assert_eq!(branches.len(), 2, "two conditions");
        assert_eq!(text(branches[1].condition()), Some("b"), "the second");
        let block = branches[1].block().unwrap();
        assert_eq!(block.statements().count(), 1, "its block");
        assert_eq!(text(branches[0].block()), Some("{ }"), "the first block");
        let otherwise = chain.else_branch().unwrap();
        assert_eq!(text(otherwise.block()), Some("{ }"), "the else block");
    }

    #[test]
    fn an_if_without_else() {
        let built = tree(
            "if a { }",
            "(IfStmt (IfBranch if (NameExpr a) (Block { })))",
        );
        let Stmt::If(chain) = statement(&built) else {
            panic!("an `if`");
        };
        assert!(chain.else_branch().is_none(), "no else");
    }

    // GRAMMAR.md §4: `when_stmt` and each `when_timing`.
    #[test]
    fn when_and_its_timings() {
        let cases = [
            ("on tick", Some(Timing::Tick)),
            ("on close", Some(Timing::Close)),
            ("on every bar", Some(Timing::EveryBar)),
            ("on every tick", Some(Timing::EveryTick)),
            ("on every", None),
            ("on bar", None),
            ("on close tick", None),
            ("on every bar tick", None),
        ];
        for (words, expected) in cases {
            let source = alloc::format!("when a {words} {{ }}");
            let shape =
                alloc::format!("(WhenStmt when (NameExpr a) (WhenTiming {words}) (Block {{ }}))");
            let built = tree(&source, &shape);
            let Stmt::When(when) = statement(&built) else {
                panic!("a `when`");
            };
            assert_eq!(when.timing().unwrap().timing(), expected, "{words}");
            assert_eq!(text(when.condition()), Some("a"), "the condition");
            assert_eq!(text(when.block()), Some("{ }"), "the block");
        }
        let built = tree("when a { }", "(WhenStmt when (NameExpr a) (Block { }))");
        let Stmt::When(when) = statement(&built) else {
            panic!("a `when`");
        };
        assert!(when.timing().is_none(), "no timing");
    }

    // GRAMMAR.md §4: `for_stmt` over a range.
    #[test]
    fn a_for_over_a_range() {
        let built = tree(
            "for i in 0..=n { }",
            "(ForStmt for i in (Literal 0) ..= (NameExpr n) (Block { }))",
        );
        let Stmt::For(range) = statement(&built) else {
            panic!("a `for`");
        };
        assert_eq!(range.variable().unwrap().text(), "i", "the variable");
        assert_eq!(text(range.range_start()), Some("0"), "the start");
        assert_eq!(range.range_operator().unwrap().text(), "..=", "inclusive");
        assert_eq!(text(range.range_end()), Some("n"), "the end");
        assert!(range.list().is_none(), "not a list");
        assert_eq!(text(range.block()), Some("{ }"), "the block");
    }

    // GRAMMAR.md §4: `for_stmt` over a list.
    #[test]
    fn a_for_over_a_list() {
        let built = tree(
            "for p in ps { }",
            "(ForStmt for p in (NameExpr ps) (Block { }))",
        );
        let Stmt::For(list) = statement(&built) else {
            panic!("a `for`");
        };
        assert_eq!(text(list.list()), Some("ps"), "the list");
        assert!(list.range_operator().is_none(), "no range");
        assert!(list.range_start().is_none(), "no start");
        assert!(list.range_end().is_none(), "no end");
    }

    // ADR 0015: a range with no start has none, not its end.
    #[test]
    fn a_range_without_a_start() {
        let built = tree(
            "for i in ..10 { }",
            "(ForStmt for i in .. (Literal 10) (Block { }))",
        );
        let Stmt::For(range) = statement(&built) else {
            panic!("a `for`");
        };
        assert!(range.range_start().is_none(), "no start");
        assert!(range.list().is_none(), "not a list either");
        assert_eq!(text(range.range_end()), Some("10"), "the end");
    }

    // GRAMMAR.md §4: `return_stmt`.
    #[test]
    fn a_return() {
        let built = tree("return 1", "(ReturnStmt return (Literal 1))");
        let Stmt::Return(ret) = statement(&built) else {
            panic!("a `return`");
        };
        assert_eq!(text(ret.value()), Some("1"), "the value");
    }

    // GRAMMAR.md §4: `name_stmt` without an `assign_op`, a call.
    #[test]
    fn a_call_statement() {
        let built = tree(
            "f()",
            "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix '(' ')')))",
        );
        let Stmt::Expr(call) = statement(&built) else {
            panic!("a call");
        };
        assert!(matches!(call.expr(), Some(Expr::Postfix(_))), "the call");
    }

    // GRAMMAR.md §4: `name_stmt` with each `assign_op`.
    #[test]
    fn assignments() {
        let cases = [
            ("=", AssignOp::Assign),
            ("+=", AssignOp::Add),
            ("-=", AssignOp::Subtract),
            ("*=", AssignOp::Multiply),
            ("/=", AssignOp::Divide),
        ];
        for (operator, expected) in cases {
            let source = alloc::format!("x {operator} y");
            let shape = alloc::format!("(AssignStmt (NameExpr x) {operator} (NameExpr y))");
            let built = tree(&source, &shape);
            let Stmt::Assign(assign) = statement(&built) else {
                panic!("an assignment");
            };
            assert_eq!(assign.op(), Some(expected), "{operator}");
            assert_eq!(assign.operator().unwrap().text(), operator, "its token");
            assert_eq!(text(assign.target()), Some("x"), "the target");
            assert_eq!(text(assign.value()), Some("y"), "the value");
        }
    }

    // ADR 0015: a missing part is `None`.
    #[test]
    fn an_assignment_without_a_value() {
        let built = tree("x =", "(AssignStmt (NameExpr x) =)");
        let Stmt::Assign(assign) = statement(&built) else {
            panic!("an assignment");
        };
        assert_eq!(text(assign.target()), Some("x"), "the target");
        assert!(assign.value().is_none(), "no value");
    }

    // ADR 0015: with no operator there's nothing to tell the target from the value.
    #[test]
    fn an_assignment_without_an_operator() {
        let built = tree("x", "(AssignStmt (NameExpr x))");
        let Stmt::Assign(assign) = statement(&built) else {
            panic!("an assignment");
        };
        assert!(assign.op().is_none(), "no operator");
        assert!(
            assign.target().is_none(),
            "no operator to find the target by"
        );
    }
}
