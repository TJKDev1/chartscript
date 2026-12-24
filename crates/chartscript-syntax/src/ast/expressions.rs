//! Views of expressions (GRAMMAR.md §4, "Expressions").

use alloc::string::String;
use core::str::Chars;

use super::{
    AstNode, child, children, op_of, own_tokens, sides, token, token_of, view_enum, views,
};
use crate::lexer::{digits_value, number_value};
use crate::token::SyntaxKind;
use crate::tree::{Element, SyntaxNode, SyntaxToken};
use crate::work::count_steps;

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
        op_of(&BINARY_OPS, self.operator.kind())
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

/// Each unary operator and its token.
const UNARY_OPS: [(SyntaxKind, UnaryOp); 2] = [
    (SyntaxKind::Minus, UnaryOp::Negate),
    (SyntaxKind::NotKw, UnaryOp::Not),
];

impl<'a> UnaryExpr<'a> {
    /// The operator's token.
    #[must_use]
    pub fn operator(self) -> Option<SyntaxToken<'a>> {
        own_tokens(self.0).next()
    }

    /// The operator, if the token is one.
    #[must_use]
    pub fn op(self) -> Option<UnaryOp> {
        op_of(&UNARY_OPS, self.operator()?.kind())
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
    /// (GRAMMAR.md §7, "Recovery"), so the condition is the first child node and the value the
    /// second. This is the one view that goes by order; the [module docs](super) say why it's
    /// safe.
    #[must_use]
    pub fn condition(self) -> Option<Expr<'a>> {
        sides(self.0, &[SyntaxKind::ThenKw]).map_or_else(|| self.nth_part(0), |(c, _)| c)
    }

    /// The value after `then`.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        sides(self.0, &[SyntaxKind::ThenKw]).map_or_else(|| self.nth_part(1), |(_, v)| v)
    }

    /// The `n`th child node, from 0, if it's an expression. Every child counts, an `Error` node
    /// included, so a condition the lexer couldn't read, as in `if 1.5h b`, is never taken for
    /// the value after it.
    fn nth_part(self, n: usize) -> Option<Expr<'a>> {
        self.0.children().nth(n).and_then(Expr::cast)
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
    /// The name before `:`, for a named argument, or before the `=` written for it, which is an
    /// error (GRAMMAR.md §7, "Messages").
    #[must_use]
    pub fn name(self) -> Option<SyntaxToken<'a>> {
        // Only a named argument has a `:` or `=` of its own. A positional one's value is a node, so
        // a bare `Ident` without one can only be left over from a broken argument, and it isn't a
        // name.
        token_of(self.0, &[SyntaxKind::Colon, SyntaxKind::Equals])?;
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

    /// The value of a `Number`, `Percent` or `Risk` literal: the 64-bit float nearest it, rounded
    /// once, so `0.1` is the float nearest 0.1, `25%` is 0.25 and `3R` is 3 (GRAMMAR.md §2).
    /// `None` for any other literal.
    #[must_use]
    pub fn number(self) -> Option<f64> {
        number_value(self.token()?.text())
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

    /// The characters the text holds, with its escapes, `{{` and `}}` read (GRAMMAR.md §2, "Text"),
    /// or `None` if it has a `{…}`, whose value the script works out.
    ///
    /// A text with a syntax error gives what comes before the first thing the lexer refused: `a` for
    /// `"a\qb"`. So check the tree for errors first.
    #[must_use]
    pub fn value(self) -> Option<String> {
        self.parts().map(TextPart::value).collect()
    }
}

impl TextPart<'_> {
    /// The characters a chunk holds, with its escapes, `{{` and `}}` read (GRAMMAR.md §2, "Text"), or `None` for
    /// a `{…}`. Check the tree for errors first, as for [`Text::value`].
    #[must_use]
    pub fn value(self) -> Option<String> {
        let Self::Chunk(chunk) = self else {
            return None;
        };
        count_steps(chunk.text().len());
        let mut value = String::new();
        let mut rest = chunk.text().chars();
        while let Some(character) = rest.next() {
            match character {
                '\\' => value.push(escaped(&mut rest)?),
                // The lexer takes a brace in a text only when it's doubled.
                '{' | '}' => {
                    value.push(character);
                    rest.next();
                }
                _ => value.push(character),
            }
        }
        Some(value)
    }
}

/// The character the escape at `rest` stands for, after its `\`.
fn escaped(rest: &mut Chars<'_>) -> Option<char> {
    match rest.next()? {
        'n' => Some('\n'),
        't' => Some('\t'),
        'u' => {
            let digits: String = rest
                .by_ref()
                .take_while(|digit| *digit != '}')
                .skip(1)
                .collect();
            u32::from_str_radix(&digits, 16)
                .ok()
                .and_then(char::from_u32)
        }
        itself => Some(itself),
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
        token(self.0, SyntaxKind::InterpolationFormat)
    }

    /// How many decimals [`decimals`](Self::decimals) asks for: 10 for `:1_0`. The lexer refuses more than 20.
    #[must_use]
    pub fn places(self) -> Option<u8> {
        let written = self.decimals()?.text().strip_prefix(':')?;
        u8::try_from(digits_value(written)).ok()
    }
}

#[cfg(test)]
mod tests {
    use alloc::format;
    use alloc::vec::Vec;

    use super::{
        BinaryExpr, BinaryOp, IfExpr, IsNaExpr, Literal, NameExpr, ParenExpr, PostfixExpr, Suffix,
        Text, TextPart, UnaryExpr, UnaryOp,
    };
    use crate::testing::{text, tree, value_as};
    use crate::tree::{SyntaxToken, SyntaxTree};

    /// `let v = code`, with `shape` as the value's shape.
    fn let_tree(code: &str, shape: &str) -> SyntaxTree {
        tree(
            &alloc::format!("let v = {code}"),
            &alloc::format!("(LetDecl let v = {shape})"),
        )
    }

    // GRAMMAR.md §2: a literal's value is the float nearest it, a percent a hundredth of it.
    #[test]
    fn literal_numbers() {
        let cases: [(&str, Option<f64>); 9] = [
            ("14", Some(14.0)),
            ("10_000", Some(10_000.0)),
            ("2.5e1", Some(25.0)),
            ("25%", Some(0.25)),
            ("0.1%", Some(0.001)),
            ("3R", Some(3.0)),
            ("4h", None),
            ("na", None),
            ("true", None),
        ];
        for (code, value) in cases {
            let built = let_tree(code, &alloc::format!("(Literal {code})"));
            let literal: Literal<'_> = value_as(&built);
            assert_eq!(literal.number(), value, "{code}");
        }
    }

    // GRAMMAR.md §4: a chain is flat, and its steps fold from the left (ADR 0015).
    #[test]
    fn a_chain_is_flat() {
        let built = let_tree(
            "a + b - c",
            "(BinaryExpr (NameExpr a) + (NameExpr b) - (NameExpr c))",
        );
        let chain: BinaryExpr<'_> = value_as(&built);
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
            let chain: BinaryExpr<'_> = value_as(&built);
            let step = chain.steps().next().unwrap();
            assert_eq!(step.op(), Some(expected), "{operator}");
            assert_eq!(step.operator.text(), operator, "its token");
        }
    }

    // GRAMMAR.md §7, "Messages": `x = a +` at the end of the script has no operand after `+`.
    #[test]
    fn a_chain_missing_its_last_operand() {
        let built = let_tree("a +", "(BinaryExpr (NameExpr a) +)");
        let chain: BinaryExpr<'_> = value_as(&built);
        let steps: Vec<_> = chain.steps().collect();
        assert_eq!(steps.len(), 1, "one step");
        assert!(steps[0].operand.is_none(), "no operand");
    }

    // GRAMMAR.md §7, "Messages": `&&` stands for `and` as an `Error` token.
    #[test]
    fn a_chain_with_a_wrong_operator() {
        let built = let_tree("a && b", "(BinaryExpr (NameExpr a) && (NameExpr b))");
        let chain: BinaryExpr<'_> = value_as(&built);
        let step = chain.steps().next().unwrap();
        assert_eq!(step.op(), None, "`&&` isn't an operator");
        assert_eq!(text(step.operand), Some("b"), "the operand is still read");
    }

    // ADR 0015: a missing part is `None`.
    #[test]
    fn a_chain_missing_its_first_operand() {
        let built = let_tree("+ b", "(BinaryExpr + (NameExpr b))");
        let chain: BinaryExpr<'_> = value_as(&built);
        assert!(chain.first().is_none(), "no first operand");
    }

    // ADR 0015: an operator with no operand after it, followed by another one.
    #[test]
    fn a_chain_with_two_operators_in_a_row() {
        let built = let_tree("a + + b", "(BinaryExpr (NameExpr a) + + (NameExpr b))");
        let chain: BinaryExpr<'_> = value_as(&built);
        let operands: Vec<_> = chain.steps().map(|step| text(step.operand)).collect();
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
            let unary: UnaryExpr<'_> = value_as(&built);
            assert_eq!(unary.op(), Some(expected), "{operator}");
            assert_eq!(unary.operator().unwrap().text(), operator, "its token");
            assert_eq!(text(unary.operand()), Some("a"), "the operand");
        }
        let built = let_tree("! a", "(UnaryExpr ! (NameExpr a))");
        let unary: UnaryExpr<'_> = value_as(&built);
        assert_eq!(unary.op(), None, "`!` isn't one");
    }

    // GRAMMAR.md §4: `comparison` with `is na`.
    #[test]
    fn is_na() {
        let built = let_tree("a is na", "(IsNaExpr (NameExpr a) is na)");
        let test: IsNaExpr<'_> = value_as(&built);
        assert_eq!(text(test.operand()), Some("a"), "the operand");
        assert!(!test.is_negated(), "is na");
    }

    // GRAMMAR.md §4: `comparison` with `is not na`.
    #[test]
    fn is_not_na() {
        let built = let_tree("a is not na", "(IsNaExpr (NameExpr a) is not na)");
        let test: IsNaExpr<'_> = value_as(&built);
        assert!(test.is_negated(), "is not na");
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
        let chain: IfExpr<'_> = value_as(&built);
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

    // GRAMMAR.md §7, "Recovery": `if a b else c` reads as if `then` were there.
    #[test]
    fn an_if_expression_without_then() {
        let built = let_tree(
            "if a b else c",
            "(IfExpr (IfExprBranch if (NameExpr a) (NameExpr b)) \
             (ElseExprBranch else (NameExpr c)))",
        );
        let chain: IfExpr<'_> = value_as(&built);
        let branch = chain.branches().next().unwrap();
        assert_eq!(text(branch.condition()), Some("a"), "the condition");
        assert_eq!(text(branch.value()), Some("b"), "the value");
    }

    // ADR 0015: with no `then` and one expression, that expression is the condition.
    #[test]
    fn an_if_expression_with_only_a_condition() {
        let built = let_tree("if a", "(IfExpr (IfExprBranch if (NameExpr a)))");
        let chain: IfExpr<'_> = value_as(&built);
        let branch = chain.branches().next().unwrap();
        assert_eq!(text(branch.condition()), Some("a"), "the condition");
        assert!(branch.value().is_none(), "no value");
    }

    // ADR 0015: a condition the lexer couldn't read is an `Error` node, which counts in the order,
    // so the value after it is never taken for the condition.
    #[test]
    fn an_if_expression_whose_condition_is_an_error() {
        let built =
            crate::parse("chartscript 1\nindicator \"t\"\nlet v = if 1.5h b else c").unwrap();
        let chain: IfExpr<'_> = value_as(&built);
        let branch = chain.branches().next().unwrap();
        assert!(branch.condition().is_none(), "no condition");
        assert_eq!(text(branch.value()), Some("b"), "the value");
    }

    // ADR 0015: `if then b` has no condition.
    #[test]
    fn an_if_expression_without_a_condition() {
        let built = let_tree("if then b", "(IfExpr (IfExprBranch if then (NameExpr b)))");
        let chain: IfExpr<'_> = value_as(&built);
        let branch = chain.branches().next().unwrap();
        assert!(branch.condition().is_none(), "no condition");
        assert_eq!(text(branch.value()), Some("b"), "the value");
        assert!(chain.else_branch().is_none(), "no else");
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
        let postfix: PostfixExpr<'_> = value_as(&built);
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

    // GRAMMAR.md §7, "Messages": `name = value` reads as a named argument, so the name is still
    // found.
    #[test]
    fn a_named_argument_written_with_equals() {
        let built = let_tree(
            "f(at = 1)",
            "(PostfixExpr (NameExpr f) (CallSuffix '(' (Arg at = (Literal 1)) ')'))",
        );
        let postfix: PostfixExpr<'_> = value_as(&built);
        let Some(Suffix::Call(call)) = postfix.suffixes().next() else {
            panic!("a call");
        };
        let arg = call.args().next().unwrap();
        assert_eq!(arg.name().map(SyntaxToken::text), Some("at"), "the name");
        assert_eq!(text(arg.value()), Some("1"), "the value");
    }

    // GRAMMAR.md §4: `primary`, an expression in brackets.
    #[test]
    fn brackets() {
        let built = let_tree("(a)", "(ParenExpr '(' (NameExpr a) ')')");
        let paren: ParenExpr<'_> = value_as(&built);
        assert_eq!(text(paren.expr()), Some("a"), "inside");
    }

    // GRAMMAR.md §4: `primary`, a name.
    #[test]
    fn names() {
        let built = let_tree("a", "(NameExpr a)");
        let name: NameExpr<'_> = value_as(&built);
        assert_eq!(name.name().unwrap().text(), "a", "the name");
    }

    // GRAMMAR.md §4: `primary`, each kind of literal.
    #[test]
    fn literals() {
        for literal in ["14", "25%", "3R", "4h", "#7c5cff", "true", "false", "na"] {
            let literal_tree = let_tree(literal, &alloc::format!("(Literal {literal})"));
            let found: Literal<'_> = value_as(&literal_tree);
            assert_eq!(found.token().unwrap().text(), literal, "{literal}");
        }
    }

    // GRAMMAR.md §2, "Text": what a text holds, with its escapes and doubled braces read.
    #[test]
    fn text_values() {
        let value = |code: &str| {
            let source = format!("chartscript 1\nindicator \"x\"\nlet v = {code}\n");
            let built = crate::parse(&source).unwrap();
            let text_view: Text<'_> = value_as(&built);
            text_view.value()
        };
        for (code, held) in [
            (r#""""#, ""),
            (r#""a b – é""#, "a b – é"),
            (r#""a{{b}}c""#, "a{b}c"),
            (r#""{{}}{{{{""#, "{}{{"),
            (r#""\"\\\n\t.""#, "\"\\\n\t."),
            (r#""\u{41}\u{1F600}b}}""#, "A\u{1F600}b}"),
        ] {
            assert_eq!(value(code).as_deref(), Some(held), "{code}");
        }
        // With an error, what comes before it.
        for (code, held) in [(r#""a\qb""#, "a"), (r#""\u{D800}b""#, "")] {
            assert_eq!(value(code).as_deref(), Some(held), "{code}");
        }
        for code in [r#""a {r}""#, r#""{r:2}""#] {
            assert_eq!(value(code), None, "{code}");
        }
    }

    // GRAMMAR.md §2, "Text": a chunk's characters, and none for a `{…}`, whose value a run works out.
    #[test]
    fn the_parts_of_a_text_have_values_of_their_own() {
        let built = let_tree(
            r#""a\n{{b}} {r:1}\u{e9}""#,
            r#"(Text " _ (Interpolation { (NameExpr r) :1 }) _ ")"#,
        );
        let text_view: Text<'_> = value_as(&built);
        let values: Vec<_> = text_view.parts().map(TextPart::value).collect();
        let held: Vec<_> = values.iter().map(Option::as_deref).collect();
        assert_eq!(held, [Some("a\n{b} "), None, Some("é")]);
        assert_eq!(text_view.value(), None);
    }

    // GRAMMAR.md §2, "Text": the decimals are digits, which can have `_` between them and zeros before them.
    #[test]
    fn the_places_of_an_interpolation() {
        for (format, places) in [
            ("", None),
            (":0", Some(0)),
            (":2", Some(2)),
            (":0_2", Some(2)),
            (":1_0", Some(10)),
            (":20", Some(20)),
        ] {
            let code = format!("\"{{r{format}}}\"");
            let shape = format!("(Text \" (Interpolation {{ (NameExpr r) {format} }}) \")")
                .replace("  ", " ");
            let built = let_tree(&code, &shape);
            let text_view: Text<'_> = value_as(&built);
            let found: Vec<_> = text_view
                .parts()
                .map(|part| match part {
                    TextPart::Interpolation(interpolation) => interpolation.places(),
                    TextPart::Chunk(_) => panic!("{code} has no characters"),
                })
                .collect();
            assert_eq!(found, [places], "{code}");
        }
    }

    // GRAMMAR.md §2, "Text": chunks and interpolations, with their decimals.
    #[test]
    fn texts() {
        let built = let_tree(
            "\"RSI {r:1} on {tf}\"",
            "(Text \" _ (Interpolation { (NameExpr r) :1 }) _ \
             (Interpolation { (NameExpr tf) }) \")",
        );
        let text_view: Text<'_> = value_as(&built);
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
