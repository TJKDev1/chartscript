//! Views of expressions (GRAMMAR.md §4, "Expressions").

use super::{
    AstNode, child, children, nth_child, own_tokens, sides, token, token_of, view_enum, views,
};
use crate::token::SyntaxKind;
use crate::tree::{Element, SyntaxNode, SyntaxToken};

views! {
    /// A chain of operators of one precedence, such as `a + b - c` or `a and b`, or a comparison
    /// such as `a < b`: `or_expr`, `and_expr`, `comparison`, `coalesce`, `additive` or `term`.
    BinaryExpr;
    /// `-x` or `not x`: `unary` or `not_expr`.
    UnaryExpr;
    /// `x is na` or `x is not na`, in `comparison`.
    IsNaExpr;
    /// `if a then b else c`, with its `else if` branches flat.
    IfExpr;
    /// `if a then b`, or `else if a then b` after the first branch.
    IfExprBranch;
    /// `else c`.
    ElseExprBranch;
    /// A value followed by fields, indexes and calls: `postfix`, such as `pivots.push(high)`.
    PostfixExpr;
    /// `.name`.
    FieldSuffix;
    /// `[n]`.
    IndexSuffix;
    /// `(args)`.
    CallSuffix;
    /// `x` or `name: x`: `arg`.
    Arg;
    /// `(x)`.
    ParenExpr;
    /// A name used as a value, such as `close`.
    NameExpr;
    /// A number, unit, colour, `true`, `false` or `na`.
    Literal;
    /// `"RSI {r:1}"`: a text and its interpolations.
    Text;
    /// `{r:1}` in a text.
    Interpolation;
}

view_enum! {
    /// An expression: `expr`.
    Expr {
        /// `a + b`, `a < b`, …
        Binary(BinaryExpr),
        /// `-x`, `not x`
        Unary(UnaryExpr),
        /// `x is na`
        IsNa(IsNaExpr),
        /// `if a then b else c`
        If(IfExpr),
        /// `x.f(1)[2]`
        Postfix(PostfixExpr),
        /// `(x)`
        Paren(ParenExpr),
        /// `close`
        Name(NameExpr),
        /// `14`, `25%`, `#7c5cff`, `true`, `na`, …
        Literal(Literal),
        /// `"RSI"`
        Text(Text),
    }
}

view_enum! {
    /// A field, an index or a call after a value.
    Suffix {
        /// `.name`
        Field(FieldSuffix),
        /// `[n]`
        Index(IndexSuffix),
        /// `(args)`
        Call(CallSuffix),
    }
}

/// An operator of a [`BinaryExpr`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BinaryOp {
    /// `or`
    Or,
    /// `and`
    And,
    /// `==`
    Equal,
    /// `!=`
    NotEqual,
    /// `<`
    Less,
    /// `<=`
    LessOrEqual,
    /// `>`
    Greater,
    /// `>=`
    GreaterOrEqual,
    /// `??`
    Coalesce,
    /// `+`
    Add,
    /// `-`
    Subtract,
    /// `*`
    Multiply,
    /// `/`
    Divide,
    /// `mod`
    Mod,
}

/// Each binary operator and its token.
const BINARY_OPS: [(SyntaxKind, BinaryOp); 14] = [
    (SyntaxKind::OrKw, BinaryOp::Or),
    (SyntaxKind::AndKw, BinaryOp::And),
    (SyntaxKind::EqualsEquals, BinaryOp::Equal),
    (SyntaxKind::BangEquals, BinaryOp::NotEqual),
    (SyntaxKind::Less, BinaryOp::Less),
    (SyntaxKind::LessEquals, BinaryOp::LessOrEqual),
    (SyntaxKind::Greater, BinaryOp::Greater),
    (SyntaxKind::GreaterEquals, BinaryOp::GreaterOrEqual),
    (SyntaxKind::QuestionQuestion, BinaryOp::Coalesce),
    (SyntaxKind::Plus, BinaryOp::Add),
    (SyntaxKind::Minus, BinaryOp::Subtract),
    (SyntaxKind::Star, BinaryOp::Multiply),
    (SyntaxKind::Slash, BinaryOp::Divide),
    (SyntaxKind::ModKw, BinaryOp::Mod),
];

/// An operator of a chain and the operand after it: `+ b` in `a + b`.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub struct BinaryStep<'a> {
    /// The operator's token. A token such as `&&` that stands for an operator is an `Error` token
    /// here, with its own error.
    pub operator: SyntaxToken<'a>,
    /// The operand after it, missing at the end of a broken script as in `x = a +`.
    pub operand: Option<Expr<'a>>,
}

impl BinaryStep<'_> {
    /// The operator, if the token is one.
    #[must_use]
    pub fn op(&self) -> Option<BinaryOp> {
        let kind = self.operator.kind();
        BINARY_OPS
            .iter()
            .find(|(op_kind, _)| *op_kind == kind)
            .map(|(_, op)| *op)
    }
}

impl<'a> BinaryExpr<'a> {
    /// The first operand.
    #[must_use]
    pub fn first(self) -> Option<Expr<'a>> {
        match self.0.elements().find(is_significant)? {
            Element::Node(node) => Expr::cast(node),
            Element::Token(_) => None,
        }
    }

    /// Each operator after the first operand, with the operand after it. Folding them onto
    /// [`first`](Self::first) from the left gives the chain's value: `a - b - c` is
    /// `(a - b) - c` (GRAMMAR.md §4).
    pub fn steps(self) -> impl Iterator<Item = BinaryStep<'a>> + 'a {
        let mut elements = self.0.elements().filter(is_significant).peekable();
        core::iter::from_fn(move || {
            let operator = elements.find_map(|element| match element {
                Element::Token(token) => Some(token),
                Element::Node(_) => None,
            })?;
            let operand = match elements.peek() {
                Some(Element::Node(node)) => Expr::cast(*node),
                Some(Element::Token(_)) | None => None,
            };
            Some(BinaryStep { operator, operand })
        })
    }
}

/// Whether an element is a node or a token the parser read, not trivia.
fn is_significant(element: &Element<'_>) -> bool {
    match element {
        Element::Node(_) => true,
        Element::Token(token) => !token.kind().is_trivia(),
    }
}

/// The operator of a [`UnaryExpr`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UnaryOp {
    /// `-`
    Negate,
    /// `not`
    Not,
}

impl<'a> UnaryExpr<'a> {
    /// The operator's token.
    #[must_use]
    pub fn operator(self) -> Option<SyntaxToken<'a>> {
        own_tokens(self.0).next()
    }

    /// The operator, if the token is one.
    #[must_use]
    pub fn op(self) -> Option<UnaryOp> {
        let kind = self.operator()?.kind();
        if kind == SyntaxKind::Minus {
            Some(UnaryOp::Negate)
        } else if kind == SyntaxKind::NotKw {
            Some(UnaryOp::Not)
        } else {
            None
        }
    }

    /// The operand.
    #[must_use]
    pub fn operand(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> IsNaExpr<'a> {
    /// The value tested.
    #[must_use]
    pub fn operand(self) -> Option<Expr<'a>> {
        child(self.0)
    }

    /// Whether it's `is not na`.
    #[must_use]
    pub fn is_negated(self) -> bool {
        token(self.0, SyntaxKind::NotKw).is_some()
    }
}

impl<'a> IfExpr<'a> {
    /// The branches with a condition: the `if`, then each `else if`.
    pub fn branches(self) -> impl Iterator<Item = IfExprBranch<'a>> + 'a {
        children(self.0)
    }

    /// The `else` branch.
    #[must_use]
    pub fn else_branch(self) -> Option<ElseExprBranch<'a>> {
        child(self.0)
    }
}

impl<'a> IfExprBranch<'a> {
    /// The condition, before `then`.
    ///
    /// When `then` is missing, as in `if a b else c`, the parser reads on as if it were there
    /// (GRAMMAR.md §7, "Recovery"), so the condition is the first expression and the value the
    /// second.
    #[must_use]
    pub fn condition(self) -> Option<Expr<'a>> {
        sides(self.0, &[SyntaxKind::ThenKw]).map_or_else(|| nth_child(self.0, 0), |(c, _)| c)
    }

    /// The value after `then`.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        sides(self.0, &[SyntaxKind::ThenKw]).map_or_else(|| nth_child(self.0, 1), |(_, v)| v)
    }
}

impl<'a> ElseExprBranch<'a> {
    /// The value after `else`.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> PostfixExpr<'a> {
    /// The value the suffixes apply to.
    #[must_use]
    pub fn base(self) -> Option<Expr<'a>> {
        child(self.0)
    }

    /// The fields, indexes and calls, in order: each applies to the value before it.
    pub fn suffixes(self) -> impl Iterator<Item = Suffix<'a>> + 'a {
        children(self.0)
    }
}

impl<'a> FieldSuffix<'a> {
    /// The name after `.`.
    #[must_use]
    pub fn name(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Ident)
    }
}

impl<'a> IndexSuffix<'a> {
    /// The index between the brackets.
    #[must_use]
    pub fn index(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> CallSuffix<'a> {
    /// The arguments, in order.
    pub fn args(self) -> impl Iterator<Item = Arg<'a>> + 'a {
        children(self.0)
    }
}

impl<'a> Arg<'a> {
    /// The name before `:`, for a named argument.
    #[must_use]
    pub fn name(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Colon)?;
        token(self.0, SyntaxKind::Ident)
    }

    /// The value.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> ParenExpr<'a> {
    /// The expression between the brackets.
    #[must_use]
    pub fn expr(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> NameExpr<'a> {
    /// The name.
    #[must_use]
    pub fn name(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Ident)
    }
}

impl<'a> Literal<'a> {
    /// The literal's token: a `Number`, `Percent`, `Risk`, `Timeframe` or `Color`, or `true`,
    /// `false` or `na`.
    #[must_use]
    pub fn token(self) -> Option<SyntaxToken<'a>> {
        own_tokens(self.0).next()
    }
}

/// A part of a [`Text`].
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum TextPart<'a> {
    /// Characters, escapes, `{{` and `}}`, as written.
    Chunk(SyntaxToken<'a>),
    /// `{…}`
    Interpolation(Interpolation<'a>),
}

impl<'a> Text<'a> {
    /// The chunks and interpolations between the quotes, in order.
    pub fn parts(self) -> impl Iterator<Item = TextPart<'a>> + 'a {
        self.0.elements().filter_map(|element| match element {
            Element::Token(token) => {
                (token.kind() == SyntaxKind::TextChunk).then_some(TextPart::Chunk(token))
            }
            Element::Node(node) => Interpolation::cast(node).map(TextPart::Interpolation),
        })
    }
}

impl<'a> Interpolation<'a> {
    /// The expression.
    #[must_use]
    pub fn expr(self) -> Option<Expr<'a>> {
        child(self.0)
    }

    /// The decimals, such as `:1`, if they're written.
    #[must_use]
    pub fn decimals(self) -> Option<SyntaxToken<'a>> {
        token_of(self.0, &[SyntaxKind::InterpolationFormat])
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{BinaryOp, Expr, Suffix, TextPart, UnaryOp};
    use crate::ast::{AstNode, Item, LetDecl, Script, Stmt};
    use crate::testing::tree;
    use crate::tree::{SyntaxToken, SyntaxTree};

    /// The value of the script's first statement, `let v = …`.
    fn value(built: &SyntaxTree) -> Expr<'_> {
        let script = Script::cast(built.root()).unwrap();
        let Some(Item::Stmt(Stmt::Let(decl))) = script.items().next() else {
            panic!("a `let`");
        };
        LetDecl::value(decl).expect("a value")
    }

    /// `let v = code`, with `shape` as the value's shape.
    fn let_tree(code: &str, shape: &str) -> SyntaxTree {
        tree(
            &alloc::format!("let v = {code}"),
            &alloc::format!("(LetDecl let v = {shape})"),
        )
    }

    fn text<'a>(view: Option<impl AstNode<'a>>) -> Option<&'a str> {
        view.map(|found| found.syntax().text())
    }

    // GRAMMAR.md §4: a chain is flat, and its steps fold from the left (ADR 0015).
    #[test]
    fn a_chain_is_flat() {
        let built = let_tree(
            "a + b - c",
            "(BinaryExpr (NameExpr a) + (NameExpr b) - (NameExpr c))",
        );
        let Expr::Binary(chain) = value(&built) else {
            panic!("a chain");
        };
        assert_eq!(text(chain.first()), Some("a"), "the first operand");
        let steps: Vec<_> = chain
            .steps()
            .map(|step| (step.op(), text(step.operand)))
            .collect();
        assert_eq!(
            steps,
            [
                (Some(BinaryOp::Add), Some("b")),
                (Some(BinaryOp::Subtract), Some("c"))
            ],
            "two steps"
        );
    }

    // GRAMMAR.md §4: every binary operator.
    #[test]
    fn binary_operators() {
        let cases = [
            ("or", BinaryOp::Or),
            ("and", BinaryOp::And),
            ("==", BinaryOp::Equal),
            ("!=", BinaryOp::NotEqual),
            ("<", BinaryOp::Less),
            ("<=", BinaryOp::LessOrEqual),
            (">", BinaryOp::Greater),
            (">=", BinaryOp::GreaterOrEqual),
            ("??", BinaryOp::Coalesce),
            ("+", BinaryOp::Add),
            ("-", BinaryOp::Subtract),
            ("*", BinaryOp::Multiply),
            ("/", BinaryOp::Divide),
            ("mod", BinaryOp::Mod),
        ];
        for (operator, expected) in cases {
            let built = let_tree(
                &alloc::format!("a {operator} b"),
                &alloc::format!("(BinaryExpr (NameExpr a) {operator} (NameExpr b))"),
            );
            let Expr::Binary(chain) = value(&built) else {
                panic!("a chain");
            };
            let step = chain.steps().next().unwrap();
            assert_eq!(step.op(), Some(expected), "{operator}");
            assert_eq!(step.operator.text(), operator, "its token");
        }
    }

    // GRAMMAR.md §7, "Messages": `x = a +` at the end of the script has no operand after `+`,
    // and `&&` stands for `and` as an `Error` token.
    #[test]
    fn broken_chains() {
        let built = let_tree("a +", "(BinaryExpr (NameExpr a) +)");
        let Expr::Binary(chain) = value(&built) else {
            panic!("a chain");
        };
        let steps: Vec<_> = chain.steps().collect();
        assert_eq!(steps.len(), 1, "one step");
        assert!(steps[0].operand.is_none(), "no operand");
        let built_2 = let_tree("a && b", "(BinaryExpr (NameExpr a) && (NameExpr b))");
        let Expr::Binary(chain_2) = value(&built_2) else {
            panic!("a chain");
        };
        let step = chain_2.steps().next().unwrap();
        assert_eq!(step.op(), None, "`&&` isn't an operator");
        assert_eq!(text(step.operand), Some("b"), "the operand is still read");
        let built_3 = let_tree("+ b", "(BinaryExpr + (NameExpr b))");
        let Expr::Binary(chain_3) = value(&built_3) else {
            panic!("a chain");
        };
        assert!(chain_3.first().is_none(), "no first operand");
        let built_4 = let_tree("a + + b", "(BinaryExpr (NameExpr a) + + (NameExpr b))");
        let Expr::Binary(chain_4) = value(&built_4) else {
            panic!("a chain");
        };
        let operands: Vec<_> = chain_4.steps().map(|later| text(later.operand)).collect();
        assert_eq!(operands, [None, Some("b")], "the first `+` has none");
    }

    // GRAMMAR.md §4: `unary` and `not_expr`.
    #[test]
    fn unary_operators() {
        for (operator, expected) in [("-", UnaryOp::Negate), ("not", UnaryOp::Not)] {
            let built = let_tree(
                &alloc::format!("{operator} a"),
                &alloc::format!("(UnaryExpr {operator} (NameExpr a))"),
            );
            let Expr::Unary(unary) = value(&built) else {
                panic!("a unary operator");
            };
            assert_eq!(unary.op(), Some(expected), "{operator}");
            assert_eq!(unary.operator().unwrap().text(), operator, "its token");
            assert_eq!(text(unary.operand()), Some("a"), "the operand");
        }
        let built = let_tree("! a", "(UnaryExpr ! (NameExpr a))");
        let Expr::Unary(unary) = value(&built) else {
            panic!("a unary operator");
        };
        assert_eq!(unary.op(), None, "`!` isn't one");
    }

    // GRAMMAR.md §4: `comparison` with `is na` and `is not na`.
    #[test]
    fn is_na() {
        let built = let_tree("a is na", "(IsNaExpr (NameExpr a) is na)");
        let Expr::IsNa(test) = value(&built) else {
            panic!("an `is na`");
        };
        assert_eq!(text(test.operand()), Some("a"), "the operand");
        assert!(!test.is_negated(), "is na");
        let built_2 = let_tree("a is not na", "(IsNaExpr (NameExpr a) is not na)");
        let Expr::IsNa(test_2) = value(&built_2) else {
            panic!("an `is not na`");
        };
        assert!(test_2.is_negated(), "is not na");
    }

    // GRAMMAR.md §4: `if` expressions, their else-if chain flat (ADR 0015).
    #[test]
    fn if_expressions() {
        let built = let_tree(
            "if a then 1 else if b then 2 else 3",
            "(IfExpr (IfExprBranch if (NameExpr a) then (Literal 1)) \
             (IfExprBranch else if (NameExpr b) then (Literal 2)) \
             (ElseExprBranch else (Literal 3)))",
        );
        let Expr::If(chain) = value(&built) else {
            panic!("an `if`");
        };
        let branches: Vec<_> = chain
            .branches()
            .map(|branch| (text(branch.condition()), text(branch.value())))
            .collect();
        assert_eq!(
            branches,
            [(Some("a"), Some("1")), (Some("b"), Some("2"))],
            "two branches"
        );
        let otherwise = chain.else_branch().unwrap();
        assert_eq!(text(otherwise.value()), Some("3"), "the else value");
    }

    // GRAMMAR.md §7, "Recovery": `if a b else c` reads as if `then` were there, and
    // `if then b` has no condition.
    #[test]
    fn if_expressions_with_missing_parts() {
        let built = let_tree(
            "if a b else c",
            "(IfExpr (IfExprBranch if (NameExpr a) (NameExpr b)) (ElseExprBranch else (NameExpr c)))",
        );
        let Expr::If(chain) = value(&built) else {
            panic!("an `if`");
        };
        let branch = chain.branches().next().unwrap();
        assert_eq!(text(branch.condition()), Some("a"), "the condition");
        assert_eq!(text(branch.value()), Some("b"), "the value");
        let built_2 = let_tree("if then b", "(IfExpr (IfExprBranch if then (NameExpr b)))");
        let Expr::If(chain_2) = value(&built_2) else {
            panic!("an `if`");
        };
        let branch_2 = chain_2.branches().next().unwrap();
        assert!(branch_2.condition().is_none(), "no condition");
        assert_eq!(text(branch_2.value()), Some("b"), "the value");
        assert!(chain_2.else_branch().is_none(), "no else");
    }

    // GRAMMAR.md §4: `postfix`, flat, and `args`.
    #[test]
    fn postfix_chains() {
        let built = let_tree(
            "p.push(h, at: 1)[2]",
            "(PostfixExpr (NameExpr p) (FieldSuffix . push) \
             (CallSuffix '(' (Arg (NameExpr h)) , (Arg at : (Literal 1)) ')') \
             (IndexSuffix [ (Literal 2) ]))",
        );
        let Expr::Postfix(postfix) = value(&built) else {
            panic!("a postfix chain");
        };
        assert_eq!(text(postfix.base()), Some("p"), "the base");
        let suffixes: Vec<_> = postfix.suffixes().collect();
        assert_eq!(suffixes.len(), 3, "three suffixes");
        let Suffix::Field(field) = suffixes[0] else {
            panic!("a field");
        };
        assert_eq!(field.name().unwrap().text(), "push", "the field");
        let Suffix::Call(call) = suffixes[1] else {
            panic!("a call");
        };
        let args: Vec<_> = call
            .args()
            .map(|arg| (arg.name().map(SyntaxToken::text), text(arg.value())))
            .collect();
        assert_eq!(
            args,
            [(None, Some("h")), (Some("at"), Some("1"))],
            "a positional and a named argument"
        );
        let Suffix::Index(index) = suffixes[2] else {
            panic!("an index");
        };
        assert_eq!(text(index.index()), Some("2"), "the index");
    }

    // GRAMMAR.md §4: `primary`.
    #[test]
    fn primaries() {
        let built = let_tree("(a)", "(ParenExpr '(' (NameExpr a) ')')");
        let Expr::Paren(paren) = value(&built) else {
            panic!("brackets");
        };
        assert_eq!(text(paren.expr()), Some("a"), "inside");
        let built_2 = let_tree("a", "(NameExpr a)");
        let Expr::Name(name) = value(&built_2) else {
            panic!("a name");
        };
        assert_eq!(name.name().unwrap().text(), "a", "the name");
        for literal in ["14", "25%", "3R", "4h", "#7c5cff", "true", "false", "na"] {
            let literal_tree = let_tree(literal, &alloc::format!("(Literal {literal})"));
            let Expr::Literal(found) = value(&literal_tree) else {
                panic!("a literal");
            };
            assert_eq!(found.token().unwrap().text(), literal, "{literal}");
        }
    }

    // GRAMMAR.md §2, "Text": chunks and interpolations, with their decimals.
    #[test]
    fn texts() {
        let built = let_tree(
            "\"RSI {r:1} on {tf}\"",
            "(Text \" _ (Interpolation { (NameExpr r) :1 }) _ (Interpolation { (NameExpr tf) }) \")",
        );
        let Expr::Text(text_view) = value(&built) else {
            panic!("a text");
        };
        let parts: Vec<_> = text_view
            .parts()
            .map(|part| match part {
                TextPart::Chunk(chunk) => (chunk.text(), None, None),
                TextPart::Interpolation(interpolation) => (
                    "{}",
                    text(interpolation.expr()),
                    interpolation.decimals().map(SyntaxToken::text),
                ),
            })
            .collect();
        assert_eq!(
            parts,
            [
                ("RSI ", None, None),
                ("{}", Some("r"), Some(":1")),
                (" on ", None, None),
                ("{}", Some("tf"), None)
            ],
            "the parts"
        );
    }
}
