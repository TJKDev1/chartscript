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

/// The kind of a token, and later also of a syntax tree node (ADR 0015).
///
/// The trivia kinds, which the parser skips, are [`Bom`](Self::Bom),
/// [`Whitespace`](Self::Whitespace), [`Comment`](Self::Comment) and [`LineEnd`](Self::LineEnd).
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
    use super::{KEYWORDS, SyntaxKind, keyword};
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
}
