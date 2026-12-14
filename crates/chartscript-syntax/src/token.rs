//! Tokens and the kinds of token (GRAMMAR.md §2).

use crate::span::Span;

/// A token: what it is, and the bytes of source it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Token {
    /// What the token is.
    pub kind: SyntaxKind,
    /// The bytes it covers. The span is empty for a closing bracket the lexer added
    /// (GRAMMAR.md §7) and for the end of a text that has no closing `"`.
    pub span: Span,
}

/// The kind of a token or of a syntax tree node: one enum names both (ADR 0015).
///
/// The trivia kinds, which the parser skips, are [`Bom`](Self::Bom),
/// [`Whitespace`](Self::Whitespace), [`Comment`](Self::Comment) and [`LineEnd`](Self::LineEnd).
/// The node kinds come after the tokens, from [`Script`](Self::Script) on, and
/// [`is_node`](Self::is_node) tells them apart. [`Error`](Self::Error) is both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SyntaxKind {
    /// A byte order mark (U+FEFF) at the very start of the source.
    Bom,
    /// Spaces and tabs.
    Whitespace,
    /// `//` and the rest of its line, without the line end.
    Comment,
    /// An LF or CRLF that doesn't end a statement.
    LineEnd,
    /// The grammar's `NL`: an LF or CRLF that ends a statement. Of a run of line ends, blank lines
    /// and comment-only lines, only the first is one (GRAMMAR.md §2).
    Newline,
    /// Source the lexer couldn't read, such as `1.5h` or a `)` with no `(`. An error says why.
    ///
    /// It's a node kind too: a node of tokens the parser couldn't fit into the grammar, such as
    /// the rest of a script after the parser stopped because of a bug (ADR 0015, "Limits").
    Error,

    /// A name, such as `fast_len`. After `.` every word is one, keywords included.
    Ident,
    /// A number, such as `14`, `0.5`, `10_000` or `1.5e3`.
    Number,
    /// A fraction, such as `25%`.
    Percent,
    /// A multiple of the risk, such as `3R`.
    Risk,
    /// A timeframe, such as `4h` or `1mo`.
    Timeframe,
    /// A hex colour, such as `#7c5cff` or `#7c5cff80`.
    Color,
    /// A library's version after `version`, such as `1.0` or `1.0.2`.
    Version,
    /// The versions a `use` accepts, such as `1.x` or `1.2.3`.
    VersionRange,
    /// The language version on the version line, such as the `1` of `chartscript 1`.
    LanguageVersion,

    /// The `"` that opens a text.
    TextStart,
    /// Characters, escapes, `{{` and `}}` between the quotes and interpolations of a text.
    TextChunk,
    /// The `{` that starts an interpolation in a text. Its expression's tokens follow.
    InterpolationOpen,
    /// The `:` and digits that set an interpolation's decimals, such as `:2` in `{close:2}`.
    InterpolationFormat,
    /// The `}` that ends an interpolation.
    InterpolationClose,
    /// The `"` that closes a text.
    TextEnd,

    /// `chartscript`, as the first word of a script. Elsewhere it's an [`Ident`](Self::Ident).
    ChartscriptKw,
    /// `indicator`
    IndicatorKw,
    /// `strategy`
    StrategyKw,
    /// `library`
    LibraryKw,
    /// `version`
    VersionKw,
    /// `input`
    InputKw,
    /// `group`
    GroupKw,
    /// `let`
    LetKw,
    /// `state`
    StateKw,
    /// `fn`
    FnKw,
    /// `export`
    ExportKw,
    /// `return`
    ReturnKw,
    /// `use`
    UseKw,
    /// `as`
    AsKw,
    /// `if`
    IfKw,
    /// `then`
    ThenKw,
    /// `else`
    ElseKw,
    /// `when`
    WhenKw,
    /// `on`
    OnKw,
    /// `for`
    ForKw,
    /// `in`
    InKw,
    /// `and`
    AndKw,
    /// `or`
    OrKw,
    /// `not`
    NotKw,
    /// `is`
    IsKw,
    /// `mod`
    ModKw,
    /// `na`
    NaKw,
    /// `true`
    TrueKw,
    /// `false`
    FalseKw,

    /// `(`
    OpenParen,
    /// `)`
    CloseParen,
    /// `[`
    OpenBracket,
    /// `]`
    CloseBracket,
    /// `{` outside text.
    OpenBrace,
    /// `}` outside text.
    CloseBrace,
    /// `,`
    Comma,
    /// `:`
    Colon,
    /// `.`
    Dot,
    /// `=`
    Equals,
    /// `+=`
    PlusEquals,
    /// `-=`
    MinusEquals,
    /// `*=`
    StarEquals,
    /// `/=`
    SlashEquals,
    /// `==`
    EqualsEquals,
    /// `!=`
    BangEquals,
    /// `<`
    Less,
    /// `<=`
    LessEquals,
    /// `>`
    Greater,
    /// `>=`
    GreaterEquals,
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `??`
    QuestionQuestion,
    /// `..`
    DotDot,
    /// `..=`
    DotDotEquals,

    /// The whole script, the root of every tree. Its children are the version line, the header,
    /// the `use` lines and the top-level items (GRAMMAR.md §3).
    Script,
    /// `chartscript 1`: the version line.
    VersionLine,
    /// `indicator "RSI" in pane`: a script's header.
    IndicatorHeader,
    /// `strategy "Cross" on chart, capital: 10_000`: a strategy's header, with its options as
    /// [`Arg`](Self::Arg)s.
    StrategyHeader,
    /// `library "levels" version 1.0`: a library's header.
    LibraryHeader,
    /// `on chart` or `in pane`, in a header.
    Placement,
    /// `use "levels" 1.x as lv`.
    UseDecl,
    /// `fn name(params) = expr` or `fn name(params) { … }`, with `export` before it in a library.
    FnDecl,
    /// The parameters of a function, with their brackets: `(a, b: number)`.
    ParamList,
    /// One parameter: `b: number`.
    Param,
    /// `input length = 14 from 1 to 100 "Length"`.
    InputDecl,
    /// `= 14`, an input's default.
    InputDefault,
    /// `from 1`, an input's lower bound.
    InputFrom,
    /// `to 100`, an input's upper bound.
    InputTo,
    /// `step 5`, an input's step.
    InputStep,
    /// `from ["a", "b"]`, an input's choices.
    InputChoices,
    /// `group "Bands" { … }`: inputs grouped under a label.
    GroupDecl,
    /// `let fast = ema(close, 12)`.
    LetDecl,
    /// `state count = 0`.
    StateDecl,
    /// An `if` statement with all its `else if` and `else` branches, flat: one
    /// [`IfBranch`](Self::IfBranch) per condition, then an optional
    /// [`ElseBranch`](Self::ElseBranch) (ADR 0015).
    IfStmt,
    /// `if a { … }`, or `else if a { … }` after the first branch.
    IfBranch,
    /// `else { … }`, the last branch of an `if` statement.
    ElseBranch,
    /// `when crossed on close { … }`.
    WhenStmt,
    /// `on tick`, `on close`, `on every bar` or `on every tick`, after a `when`'s condition.
    WhenTiming,
    /// `for i in 0..length { … }` or `for p in pivots { … }`.
    ForStmt,
    /// `return value`.
    ReturnStmt,
    /// `total += x`: an assignment.
    AssignStmt,
    /// `plot(r, "RSI")`: a call as a statement.
    ExprStmt,
    /// `{ … }`: the statements of a block.
    Block,
    /// A chain of operators of one precedence, flat: `a + b - c` is one node with three operands
    /// and two operators (ADR 0015). A comparison is one with a single operator.
    BinaryExpr,
    /// `-x` or `not x`.
    UnaryExpr,
    /// `x is na` or `x is not na`.
    IsNaExpr,
    /// An `if` expression with all its `else if` branches, flat: one
    /// [`IfExprBranch`](Self::IfExprBranch) per condition, then an
    /// [`ElseExprBranch`](Self::ElseExprBranch).
    IfExpr,
    /// `if a then b`, or `else if a then b` after the first branch.
    IfExprBranch,
    /// `else c`, the last branch of an `if` expression.
    ElseExprBranch,
    /// A value followed by fields, indexes and calls, flat: `pivots.push(high)` is one node with a
    /// [`NameExpr`](Self::NameExpr) and two suffixes. The parser reads them in a loop, and a `.`
    /// adds no nesting level (GRAMMAR.md §7), so a nested node per suffix would let the tree grow
    /// deeper than the language allows.
    PostfixExpr,
    /// `.name`, a field or method.
    FieldSuffix,
    /// `[n]`: history, or a list's item.
    IndexSuffix,
    /// `(args)`: a call's arguments, with their brackets.
    CallSuffix,
    /// One argument, `x` or `name: x`, in a call or a strategy's header.
    Arg,
    /// `(x)`.
    ParenExpr,
    /// A name used as a value, such as `close`.
    NameExpr,
    /// A number, unit, colour, `true`, `false` or `na`.
    Literal,
    /// A text, from its opening `"` to its closing one, with its interpolations.
    Text,
    /// `{r:1}` in a text: an expression and its decimals.
    Interpolation,
}

/// The reserved words of GRAMMAR.md §2, which can't be names.
const KEYWORDS: [(SyntaxKind, &str); 28] = [
    (SyntaxKind::IndicatorKw, "indicator"),
    (SyntaxKind::StrategyKw, "strategy"),
    (SyntaxKind::LibraryKw, "library"),
    (SyntaxKind::VersionKw, "version"),
    (SyntaxKind::InputKw, "input"),
    (SyntaxKind::GroupKw, "group"),
    (SyntaxKind::LetKw, "let"),
    (SyntaxKind::StateKw, "state"),
    (SyntaxKind::FnKw, "fn"),
    (SyntaxKind::ExportKw, "export"),
    (SyntaxKind::ReturnKw, "return"),
    (SyntaxKind::UseKw, "use"),
    (SyntaxKind::AsKw, "as"),
    (SyntaxKind::IfKw, "if"),
    (SyntaxKind::ThenKw, "then"),
    (SyntaxKind::ElseKw, "else"),
    (SyntaxKind::WhenKw, "when"),
    (SyntaxKind::OnKw, "on"),
    (SyntaxKind::ForKw, "for"),
    (SyntaxKind::InKw, "in"),
    (SyntaxKind::AndKw, "and"),
    (SyntaxKind::OrKw, "or"),
    (SyntaxKind::NotKw, "not"),
    (SyntaxKind::IsKw, "is"),
    (SyntaxKind::ModKw, "mod"),
    (SyntaxKind::NaKw, "na"),
    (SyntaxKind::TrueKw, "true"),
    (SyntaxKind::FalseKw, "false"),
];

/// The version line's first word. It isn't reserved, but the lexer gives it a kind of its own
/// there (ADR 0016).
pub(crate) const VERSION_LINE_WORD: (SyntaxKind, &str) = (SyntaxKind::ChartscriptKw, "chartscript");

/// The symbols of GRAMMAR.md §2.
const SYMBOLS: [(SyntaxKind, &str); 27] = [
    (SyntaxKind::OpenParen, "("),
    (SyntaxKind::CloseParen, ")"),
    (SyntaxKind::OpenBracket, "["),
    (SyntaxKind::CloseBracket, "]"),
    (SyntaxKind::OpenBrace, "{"),
    (SyntaxKind::CloseBrace, "}"),
    (SyntaxKind::Comma, ","),
    (SyntaxKind::Colon, ":"),
    (SyntaxKind::Dot, "."),
    (SyntaxKind::Equals, "="),
    (SyntaxKind::PlusEquals, "+="),
    (SyntaxKind::MinusEquals, "-="),
    (SyntaxKind::StarEquals, "*="),
    (SyntaxKind::SlashEquals, "/="),
    (SyntaxKind::EqualsEquals, "=="),
    (SyntaxKind::BangEquals, "!="),
    (SyntaxKind::Less, "<"),
    (SyntaxKind::LessEquals, "<="),
    (SyntaxKind::Greater, ">"),
    (SyntaxKind::GreaterEquals, ">="),
    (SyntaxKind::Plus, "+"),
    (SyntaxKind::Minus, "-"),
    (SyntaxKind::Star, "*"),
    (SyntaxKind::Slash, "/"),
    (SyntaxKind::QuestionQuestion, "??"),
    (SyntaxKind::DotDot, ".."),
    (SyntaxKind::DotDotEquals, "..="),
];

/// The kinds a syntax tree node can have, [`SyntaxKind::Error`] among them. A table, so the
/// tests can check each one.
pub(crate) const NODE_KINDS: [SyntaxKind; 46] = [
    SyntaxKind::Error,
    SyntaxKind::Script,
    SyntaxKind::VersionLine,
    SyntaxKind::IndicatorHeader,
    SyntaxKind::StrategyHeader,
    SyntaxKind::LibraryHeader,
    SyntaxKind::Placement,
    SyntaxKind::UseDecl,
    SyntaxKind::FnDecl,
    SyntaxKind::ParamList,
    SyntaxKind::Param,
    SyntaxKind::InputDecl,
    SyntaxKind::InputDefault,
    SyntaxKind::InputFrom,
    SyntaxKind::InputTo,
    SyntaxKind::InputStep,
    SyntaxKind::InputChoices,
    SyntaxKind::GroupDecl,
    SyntaxKind::LetDecl,
    SyntaxKind::StateDecl,
    SyntaxKind::IfStmt,
    SyntaxKind::IfBranch,
    SyntaxKind::ElseBranch,
    SyntaxKind::WhenStmt,
    SyntaxKind::WhenTiming,
    SyntaxKind::ForStmt,
    SyntaxKind::ReturnStmt,
    SyntaxKind::AssignStmt,
    SyntaxKind::ExprStmt,
    SyntaxKind::Block,
    SyntaxKind::BinaryExpr,
    SyntaxKind::UnaryExpr,
    SyntaxKind::IsNaExpr,
    SyntaxKind::IfExpr,
    SyntaxKind::IfExprBranch,
    SyntaxKind::ElseExprBranch,
    SyntaxKind::PostfixExpr,
    SyntaxKind::FieldSuffix,
    SyntaxKind::IndexSuffix,
    SyntaxKind::CallSuffix,
    SyntaxKind::Arg,
    SyntaxKind::ParenExpr,
    SyntaxKind::NameExpr,
    SyntaxKind::Literal,
    SyntaxKind::Text,
    SyntaxKind::Interpolation,
];

/// The node kinds that are statements, for comments and for GRAMMAR.md §7's one error per
/// statement: every statement and top-level item, the header, the version line and each `use`.
const STATEMENT_KINDS: [SyntaxKind; 16] = [
    SyntaxKind::VersionLine,
    SyntaxKind::IndicatorHeader,
    SyntaxKind::StrategyHeader,
    SyntaxKind::LibraryHeader,
    SyntaxKind::UseDecl,
    SyntaxKind::FnDecl,
    SyntaxKind::InputDecl,
    SyntaxKind::GroupDecl,
    SyntaxKind::LetDecl,
    SyntaxKind::StateDecl,
    SyntaxKind::IfStmt,
    SyntaxKind::WhenStmt,
    SyntaxKind::ForStmt,
    SyntaxKind::ReturnStmt,
    SyntaxKind::AssignStmt,
    SyntaxKind::ExprStmt,
];

/// Each opening bracket and the token that closes it. A table rather than two `match`es, so the
/// pairs are written once for both directions.
const BRACKET_PAIRS: [(SyntaxKind, SyntaxKind); 4] = [
    (SyntaxKind::OpenParen, SyntaxKind::CloseParen),
    (SyntaxKind::OpenBracket, SyntaxKind::CloseBracket),
    (SyntaxKind::OpenBrace, SyntaxKind::CloseBrace),
    (
        SyntaxKind::InterpolationOpen,
        SyntaxKind::InterpolationClose,
    ),
];

impl SyntaxKind {
    /// Whether the parser skips tokens of this kind: spaces, comments, line ends that don't end a
    /// statement, and a byte order mark.
    #[must_use]
    pub const fn is_trivia(self) -> bool {
        matches!(
            self,
            Self::Bom | Self::Whitespace | Self::Comment | Self::LineEnd
        )
    }

    /// Whether a syntax tree node can have this kind. [`Error`](Self::Error) can, and is a token
    /// kind too.
    #[must_use]
    pub fn is_node(self) -> bool {
        NODE_KINDS.contains(&self)
    }

    /// Whether this is the kind of a statement: one of the grammar's statements or top-level
    /// items, the header, the version line or a `use` (GRAMMAR.md §7, "How many errors").
    ///
    /// A comment on a line of its own belongs to the statement after it (ADR 0015).
    #[must_use]
    pub fn is_statement(self) -> bool {
        STATEMENT_KINDS.contains(&self)
    }

    /// The text every token of this kind has, for keywords and symbols: `"let"` for
    /// [`LetKw`](Self::LetKw), `"+="` for [`PlusEquals`](Self::PlusEquals).
    #[must_use]
    pub fn text(self) -> Option<&'static str> {
        KEYWORDS
            .iter()
            .chain(&SYMBOLS)
            .chain([&VERSION_LINE_WORD])
            .find(|(kind, _)| *kind == self)
            .map(|(_, text)| *text)
    }

    /// The kind of token that closes this one, if this is an opening bracket: `)` for `(`, `]`
    /// for `[`, `}` for `{`, and an interpolation's `}` for its `{`.
    #[must_use]
    pub fn closing_bracket(self) -> Option<Self> {
        BRACKET_PAIRS
            .iter()
            .find(|(open, _)| *open == self)
            .map(|(_, close)| *close)
    }

    /// The kind of token this one closes, if this is a closing bracket: `(` for `)`, and so on.
    #[must_use]
    pub fn opening_bracket(self) -> Option<Self> {
        BRACKET_PAIRS
            .iter()
            .find(|(_, close)| *close == self)
            .map(|(open, _)| *open)
    }
}

/// The keyword spelled `word`, if it is one of GRAMMAR.md §2's reserved words.
pub(crate) fn keyword(word: &str) -> Option<SyntaxKind> {
    KEYWORDS
        .iter()
        .find(|(_, text)| *text == word)
        .map(|(kind, _)| *kind)
}

#[cfg(test)]
mod tests {
    use super::{KEYWORDS, NODE_KINDS, STATEMENT_KINDS, SyntaxKind, keyword};
    use crate::token::SyntaxKind as K;

    // GRAMMAR.md §2, "Names and keywords": these are keywords and can't be used as names.
    #[test]
    fn the_reserved_words_are_keywords() {
        let reserved = "indicator strategy library version input group let state fn export return \
                        use as if then else when on for in and or not is mod na true false";
        for word in reserved.split_whitespace() {
            let kind = keyword(word).unwrap_or_else(|| panic!("{word} is a keyword"));
            assert_eq!(kind.text(), Some(word), "{word} spells itself");
        }
        assert_eq!(KEYWORDS.len(), 28, "28 reserved words");
    }

    // GRAMMAR.md §2: words with a meaning in one place are ordinary names elsewhere.
    #[test]
    fn contextual_words_are_not_keywords() {
        for word in [
            "chartscript",
            "chart",
            "pane",
            "tick",
            "close",
            "every",
            "bar",
            "from",
            "to",
        ] {
            assert_eq!(keyword(word), None, "{word} is a name");
        }
        assert_eq!(keyword("step"), None, "step is a name");
        assert_eq!(keyword("Let"), None, "keywords are lower case");
    }

    #[test]
    fn kinds_know_their_text() {
        assert_eq!(SyntaxKind::DotDotEquals.text(), Some("..="), "a symbol");
        assert_eq!(
            SyntaxKind::ChartscriptKw.text(),
            Some("chartscript"),
            "the version line's word"
        );
        assert_eq!(SyntaxKind::Ident.text(), None, "a name has no fixed text");
    }

    // GRAMMAR.md §2, "Symbols": brackets pair up, and an interpolation's braces too.
    #[test]
    fn brackets_know_their_partners() {
        let pairs = [
            (K::OpenParen, K::CloseParen),
            (K::OpenBracket, K::CloseBracket),
            (K::OpenBrace, K::CloseBrace),
            (K::InterpolationOpen, K::InterpolationClose),
        ];
        for (open, close) in pairs {
            assert_eq!(open.closing_bracket(), Some(close), "{open:?}");
            assert_eq!(close.opening_bracket(), Some(open), "{close:?}");
            assert_eq!(open.opening_bracket(), None, "{open:?} closes nothing");
            assert_eq!(close.closing_bracket(), None, "{close:?} opens nothing");
        }
        assert_eq!(
            K::TextStart.closing_bracket(),
            None,
            "a text isn't a bracket"
        );
    }

    #[test]
    fn trivia_is_spaces_comments_line_ends_and_the_bom() {
        let trivia = [SyntaxKind::Bom, SyntaxKind::Whitespace, SyntaxKind::Comment];
        assert!(trivia.iter().all(|kind| kind.is_trivia()), "trivia");
        assert!(SyntaxKind::LineEnd.is_trivia(), "a line end");
        assert!(
            !SyntaxKind::Newline.is_trivia(),
            "a statement end isn't trivia"
        );
        assert!(!SyntaxKind::Error.is_trivia(), "an error isn't trivia");
    }

    // ADR 0015: one enum names tokens and nodes, and only `Error` is both.
    #[test]
    fn node_kinds_are_not_token_kinds() {
        assert!(K::LetDecl.is_node(), "a declaration is a node");
        assert!(K::Script.is_node(), "the root is a node");
        assert!(!K::LetKw.is_node(), "a keyword is a token");
        assert!(!K::Whitespace.is_node(), "trivia is a token");
        assert!(K::Error.is_node(), "an error is both");
        for kind in NODE_KINDS {
            assert_eq!(kind.text(), None, "{kind:?} has no fixed text");
            assert!(!kind.is_trivia(), "{kind:?} isn't trivia");
        }
    }

    // GRAMMAR.md §7, "How many errors": the header, the version line and each `use` count as
    // statements, and so does every statement and top-level item.
    #[test]
    fn statements_are_nodes() {
        for kind in STATEMENT_KINDS {
            assert!(kind.is_node(), "{kind:?} is a node");
            assert!(kind.is_statement(), "{kind:?} is a statement");
        }
        for kind in [
            K::Block,
            K::IfBranch,
            K::BinaryExpr,
            K::Script,
            K::Error,
            K::LetKw,
        ] {
            assert!(!kind.is_statement(), "{kind:?} isn't a statement");
        }
    }
}
