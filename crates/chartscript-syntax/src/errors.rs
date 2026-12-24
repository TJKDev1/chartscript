//! Syntax errors and their messages (GRAMMAR.md §7, "Messages").

use alloc::string::String;
use core::fmt;

use crate::span::Span;
use crate::token::SyntaxKind;
use crate::version_line::VersionErrorKind;

/// A syntax error: where it is and what's wrong.
///
/// [`message`](Self::message) gives the text a user sees after the line and column, in the
/// language's words.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct SyntaxError {
    /// The source the error points at: the token that's wrong, or the opening bracket or quote
    /// that's never closed.
    pub span: Span,
    /// What's wrong.
    pub kind: SyntaxErrorKind,
}

impl SyntaxError {
    /// The error's message, in the language's words. It quotes `source`, the script the error was
    /// found in, as in "add `)` after `\"RSI\"`".
    #[must_use]
    pub fn message<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        Message {
            error: self,
            source,
        }
    }

    /// The change that fixes the error, if the compiler can make one (ADR 0015).
    #[must_use]
    pub fn fix(&self) -> Option<&Fix> {
        match &self.kind {
            SyntaxErrorKind::Version(kind) => kind.fix(),
            SyntaxErrorKind::ScriptTooLarge { .. }
            | SyntaxErrorKind::Internal
            | SyntaxErrorKind::LoneCarriageReturn
            | SyntaxErrorKind::UnknownCharacter { .. }
            | SyntaxErrorKind::NameStartsWithUnderscore
            | SyntaxErrorKind::SymbolForKeyword { .. }
            | SyntaxErrorKind::SingleQuotedText
            | SyntaxErrorKind::PercentWithoutNumber
            | SyntaxErrorKind::NumberTooLarge
            | SyntaxErrorKind::MisplacedUnderscore
            | SyntaxErrorKind::FractionalTimeframe { .. }
            | SyntaxErrorKind::SpaceBeforeKeyword { .. }
            | SyntaxErrorKind::UnknownUnit { .. }
            | SyntaxErrorKind::BadColor
            | SyntaxErrorKind::BadLibraryVersion
            | SyntaxErrorKind::BadVersionRange
            | SyntaxErrorKind::TextNotClosed
            | SyntaxErrorKind::InterpolationNotClosed
            | SyntaxErrorKind::LoneBraceInText
            | SyntaxErrorKind::UnknownEscape { .. }
            | SyntaxErrorKind::BadUnicodeEscape
            | SyntaxErrorKind::TooManyDecimals
            | SyntaxErrorKind::BracketNotClosed { .. }
            | SyntaxErrorKind::BracketNotOpened { .. }
            | SyntaxErrorKind::NestedTooDeep { .. }
            | SyntaxErrorKind::Expected { .. }
            | SyntaxErrorKind::MissingThen { .. }
            | SyntaxErrorKind::MissingElse
            | SyntaxErrorKind::AssignInComparison
            | SyntaxErrorKind::KeywordAsName { .. }
            | SyntaxErrorKind::ChainedComparison { .. }
            | SyntaxErrorKind::NamedArgumentWithEquals
            | SyntaxErrorKind::WordForKeyword { .. }
            | SyntaxErrorKind::BraceOnNextLine
            | SyntaxErrorKind::IfExpressionInOperand
            | SyntaxErrorKind::IsWithoutNa { .. }
            | SyntaxErrorKind::CompareInAssignment
            | SyntaxErrorKind::LineStartsWithOperator { .. }
            | SyntaxErrorKind::ElseWithoutIf
            | SyntaxErrorKind::ElseAfterFinalElse
            | SyntaxErrorKind::UnnamedStrategyOption
            | SyntaxErrorKind::MissingHeader
            | SyntaxErrorKind::ExtraHeader
            | SyntaxErrorKind::ValueAsStatement
            | SyntaxErrorKind::AssignToNonName { .. }
            | SyntaxErrorKind::TopLevelOnly { .. }
            | SyntaxErrorKind::MisplacedUse
            | SyntaxErrorKind::ExportOutsideLibrary
            | SyntaxErrorKind::NotAFunctionInLibrary
            | SyntaxErrorKind::NotAnInputInGroup => None,
        }
    }
}

/// What a [`SyntaxError`] is about.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SyntaxErrorKind {
    /// The script is longer than [`MAX_SCRIPT_BYTES`](crate::MAX_SCRIPT_BYTES), so it isn't read.
    ScriptTooLarge {
        /// The script's length in bytes.
        bytes: usize,
    },
    /// Reading stopped because of a bug in ChartScript, not in the script: the lexer or the parser
    /// stopped making progress, or the parser wrote what doesn't fit. The rest of the script is one
    /// `Error` token or node, so reading can't loop forever (ADR 0015, "Limits"). No script should
    /// cause it, and the error is always reported, past the 100 too.
    Internal,
    /// The version line is wrong or missing (LANGUAGE.md §2).
    Version(VersionErrorKind),
    /// A CR that no LF follows. It would show as a line end in some editors but isn't one.
    LoneCarriageReturn,
    /// A character that can only appear in text and comments, such as `@` or `é`.
    UnknownCharacter {
        /// The character.
        character: char,
    },
    /// A word that starts with `_`, which no name or number does.
    NameStartsWithUnderscore,
    /// A symbol from another language, such as `&&`, written for a keyword such as `and`.
    SymbolForKeyword {
        /// The symbol as written.
        symbol: &'static str,
        /// The keyword to write instead.
        keyword: SyntaxKind,
    },
    /// Text in single quotes.
    SingleQuotedText,
    /// A `%` that doesn't follow a number, as in `x % 2`.
    PercentWithoutNumber,
    /// A number whose value rounds past the largest 64-bit float.
    NumberTooLarge,
    /// A `_` in a number that isn't between two digits, as in `1_` or `1__0`.
    MisplacedUnderscore,
    /// A timeframe with a fraction or an exponent, such as `1.5h`.
    FractionalTimeframe {
        /// The same timeframe as a whole number of its unit or a smaller one, such as `90m`, if
        /// there is one.
        suggestion: Option<String>,
    },
    /// A keyword written right after a number, as in `5mod 2`.
    SpaceBeforeKeyword {
        /// The keyword.
        keyword: SyntaxKind,
    },
    /// Letters after a number that aren't a unit, as in `5x`.
    UnknownUnit {
        /// The letters, digits and `_` after the number.
        unit: String,
    },
    /// A `#` without 6 or 8 hex digits after it.
    BadColor,
    /// What follows `version` isn't a library version such as `1.0`.
    BadLibraryVersion,
    /// What follows `use` and its text isn't a version range such as `1.x`.
    BadVersionRange,
    /// A text with no closing `"` on its line.
    TextNotClosed,
    /// A `{` in text with no `}` before the text or the line ends.
    InterpolationNotClosed,
    /// A `}` in text that closes no `{`.
    LoneBraceInText,
    /// A `\` in text that doesn't start an escape.
    UnknownEscape {
        /// The character after the `\`, or `None` if the line or the script ends there.
        character: Option<char>,
    },
    /// A `\u` in text that isn't a character's code in hex braces, such as `\u{1F600}`.
    BadUnicodeEscape,
    /// An interpolation that asks for more than 20 decimals, as in `{close:21}`.
    TooManyDecimals,
    /// A bracket that's never closed. The lexer added a closing bracket where it had to close it.
    BracketNotClosed {
        /// The kind of bracket.
        bracket: Bracket,
        /// The source after which the closing bracket goes: the last token before it, or a whole
        /// text. A span rather than a copy, so a thousand brackets left open before a long token
        /// don't each hold a copy of it.
        after: Span,
    },
    /// A closing bracket with no opening bracket of its kind to close.
    BracketNotOpened {
        /// The kind of bracket.
        bracket: Bracket,
    },
    /// A level of nesting past [`MAX_NESTING`](crate::MAX_NESTING), at the first token that goes
    /// past it (GRAMMAR.md §7, "Limits").
    NestedTooDeep {
        /// What nests, which decides the fix the message suggests.
        nesting: Nesting,
    },
    /// Something the grammar needs is missing, or something else is in its place. The error points
    /// at what's there instead.
    Expected {
        /// What the grammar needs there.
        expected: Expected,
        /// The source just before, which the message quotes: the last token read, or a whole text.
        /// `None` at the start of the script.
        after: Option<Span>,
        /// The kind of token found instead, or `None` at the end of the script.
        found: Option<SyntaxKind>,
    },
    /// An `if` expression with no `then` after its condition, as in `if a b else c`.
    MissingThen {
        /// The source the condition ends with, after which `then` goes.
        after: Span,
    },
    /// An `if` expression with no `else`, which would have no value on some bars.
    MissingElse,
    /// A `=` where a comparison goes, as in `if a = b {`.
    AssignInComparison,
    /// A keyword where a name goes, as in `let in = 3`.
    KeywordAsName {
        /// The keyword.
        keyword: SyntaxKind,
    },
    /// A comparison of a comparison, as in `a < b < c`.
    ChainedComparison {
        /// The first comparison, `a < b`.
        left: Span,
        /// What the second compares, as its own comparison would: `b`, the first's last operand,
        /// or `a` in `a is na == b`.
        middle: Span,
        /// The second comparison's operator and what follows it: `< c`.
        rest: Span,
    },
    /// A named argument written with `=`, as other languages write it: `title = "RSI"`.
    NamedArgumentWithEquals,
    /// A word that another language uses where ChartScript has a keyword, followed by a name, as
    /// in `float x = 1.0`, `var x = 1`, `elif a {` or `function f(a)`. The error points at the
    /// word.
    WordForKeyword {
        /// The keyword to write instead: `let`, `state`, `else if` or `fn`.
        keyword: &'static str,
    },
    /// A block's `{` at the start of the line after its statement, rather than at the end of the
    /// statement's line.
    BraceOnNextLine,
    /// An `if` expression as an operand, as in `1 + if a then b else c`, where it needs brackets.
    IfExpressionInOperand,
    /// `is` or `is not` followed by something other than `na`, as in `x is 5`.
    IsWithoutNa {
        /// Whether `not` follows `is`, so the fix is `!=` rather than `==`.
        negated: bool,
    },
    /// A `==` where an assignment goes, as in a statement `x == 1`.
    CompareInAssignment,
    /// A statement that starts with a binary operator or `-`, usually a line that was meant to
    /// continue the line before.
    LineStartsWithOperator {
        /// The operator.
        operator: SyntaxKind,
        /// Whether the line before could go on, so the message suggests moving the operator there.
        /// It can't when it opens or closes a block.
        continues: bool,
    },
    /// An `else` with no `if` before it.
    ElseWithoutIf,
    /// An `else` after an `if`'s final `else`, as in `if a {} else {} else {}`.
    ElseAfterFinalElse,
    /// An option of a strategy's header without its name, as in `strategy "x", 10_000`.
    UnnamedStrategyOption,
    /// No `indicator`, `strategy` or `library` header after the version line.
    MissingHeader,
    /// A header after the script's first one.
    ExtraHeader,
    /// A statement that is a value on its own: it neither assigns nor ends in a call.
    ValueAsStatement,
    /// An assignment to something other than a plain name, as in `x[1] = 2`.
    AssignToNonName {
        /// The assignment's operator, such as `=` or `+=`.
        operator: SyntaxKind,
    },
    /// An `input`, `group`, `fn` or `export` inside a block, where only statements go.
    TopLevelOnly {
        /// The keyword the declaration starts with.
        keyword: SyntaxKind,
    },
    /// A `use` that isn't right after the header or another `use`.
    MisplacedUse,
    /// `export` in an indicator or a strategy, which export nothing.
    ExportOutsideLibrary,
    /// Something other than a function in a library.
    NotAFunctionInLibrary,
    /// Something other than an `input` in a `group`.
    NotAnInputInGroup,
}

/// What a [`SyntaxErrorKind::Expected`] error says the grammar needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Expected {
    /// A value: an expression.
    Value,
    /// A name.
    Name,
    /// A type after the `:` of a parameter.
    Type,
    /// A statement.
    Statement,
    /// The end of the line, after a complete statement.
    LineEnd,
    /// One keyword, word or symbol, written as it appears: `=`, `{`, `in`, `to`.
    Token(&'static str),
    /// The `,` between the items of a list, or the bracket that closes it.
    Separator {
        /// The closing bracket.
        bracket: Bracket,
    },
    /// The name in quotes of a script, a library or a group, as in `indicator "RSI"`.
    Title,
    /// An input's label in quotes, as in `"Length"`.
    Label,
    /// A function's body: `=` and a value, or a block.
    FnBody,
    /// A library's version after `version`, such as `1.0`.
    LibraryVersion,
    /// The versions a `use` accepts, such as `1.x`.
    VersionRange,
    /// When a `when` runs, after `on`: `tick`, `close`, `every bar` or `every tick`.
    Timing,
    /// What follows `on every`: `bar` or `tick`.
    EveryTiming,
}

/// What nests too deep, for [`SyntaxErrorKind::NestedTooDeep`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Nesting {
    /// Part of an expression: brackets, an operator chain, a `-` or `not`, an `if` expression or
    /// a `{…}` in text. Part of it can move into a `let`.
    Expression,
    /// Blocks and `if` statements. Part of them can move into a function.
    Block,
}

/// A kind of bracket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Bracket {
    /// `(` and `)`.
    Paren,
    /// `[` and `]`.
    Square,
    /// `{` and `}`, outside text.
    Brace,
}

impl Bracket {
    /// The opening bracket: `(`, `[` or `{`.
    #[must_use]
    pub const fn open(self) -> char {
        match self {
            Self::Paren => '(',
            Self::Square => '[',
            Self::Brace => '{',
        }
    }

    /// The closing bracket: `)`, `]` or `}`.
    #[must_use]
    pub const fn close(self) -> char {
        match self {
            Self::Paren => ')',
            Self::Square => ']',
            Self::Brace => '}',
        }
    }
}

/// A change to the source that fixes an error: replace the text at `span` with `replacement`.
///
/// Any error can have one ([`SyntaxError::fix`]). Today only the version line's errors do; #46
/// adds them for the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// The source to replace. An empty span inserts at its offset.
    pub span: Span,
    /// The new text.
    pub replacement: String,
}

impl SyntaxErrorKind {
    /// Whether the script is written for a newer language version than this compiler's. Then it's
    /// the only error worth reporting: the script may be right, in ways this compiler doesn't know
    /// (LANGUAGE.md §2).
    #[must_use]
    pub const fn is_too_new(&self) -> bool {
        matches!(self, Self::Version(VersionErrorKind::TooNew { .. }))
    }
}

impl From<crate::version_line::VersionError> for SyntaxError {
    fn from(error: crate::version_line::VersionError) -> Self {
        Self {
            span: error.span,
            kind: SyntaxErrorKind::Version(error.kind),
        }
    }
}

/// An error's message, with the source it quotes.
struct Message<'a> {
    error: &'a SyntaxError,
    source: &'a str,
}

impl fmt::Display for Message<'_> {
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per error, so each message sits next to its error"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.error.kind {
            SyntaxErrorKind::ScriptTooLarge { bytes } => write!(
                f,
                "this script is {bytes} bytes, and a script can be at most {} (1 MiB)",
                crate::MAX_SCRIPT_BYTES
            ),
            SyntaxErrorKind::Internal => f.write_str(
                "the parser stopped here because of a bug in ChartScript; please report it with \
                 this script",
            ),
            SyntaxErrorKind::Version(kind) => kind.fmt(f),
            SyntaxErrorKind::LoneCarriageReturn => f.write_str(
                "a line ends with LF or CRLF, not CR alone; save the script with other line ends",
            ),
            SyntaxErrorKind::UnknownCharacter { character } => {
                write_character(f, *character)?;
                f.write_str(" can only appear in text and comments")
            }
            SyntaxErrorKind::NameStartsWithUnderscore => {
                f.write_str("a name starts with a letter, not `_`")
            }
            SyntaxErrorKind::SymbolForKeyword { symbol, keyword } => {
                let instead = keyword.text().unwrap_or("");
                write!(f, "write `{instead}` instead of `{symbol}`")
            }
            SyntaxErrorKind::SingleQuotedText => {
                f.write_str("text goes in double quotes, as in `\"RSI\"`")
            }
            SyntaxErrorKind::PercentWithoutNumber => f.write_str(
                "`%` only makes fractions such as `25%`; write `x mod 2` for the remainder",
            ),
            SyntaxErrorKind::NumberTooLarge => {
                f.write_str("this number is too large; the largest is about 1.8e308")
            }
            SyntaxErrorKind::MisplacedUnderscore => {
                f.write_str("a `_` in a number goes between two digits, as in `10_000`")
            }
            SyntaxErrorKind::FractionalTimeframe { suggestion } => match suggestion {
                Some(whole) => write!(f, "timeframes are whole numbers; write `{whole}`"),
                None => f.write_str("timeframes are whole numbers, such as `90m` or `4h`"),
            },
            SyntaxErrorKind::SpaceBeforeKeyword { keyword } => {
                write!(f, "put a space before `{}`", keyword.text().unwrap_or(""))
            }
            SyntaxErrorKind::UnknownUnit { unit } => write!(
                f,
                "`{unit}` isn't a unit; a number can end in `%`, `R`, `m`, `h`, `d`, `w` or `mo`"
            ),
            SyntaxErrorKind::BadColor => {
                f.write_str("a colour is `#` and 6 or 8 hex digits, such as `#7c5cff`")
            }
            SyntaxErrorKind::BadLibraryVersion => f.write_str(
                "a library's version is two or three whole numbers, such as `1.0` or `1.0.2`",
            ),
            SyntaxErrorKind::BadVersionRange => {
                f.write_str("a version range is written `1.x`, `1.2`, `1.2.x` or `1.2.3`")
            }
            SyntaxErrorKind::TextNotClosed => {
                f.write_str("this text is never closed; add `\"` before the line ends")
            }
            SyntaxErrorKind::InterpolationNotClosed => f.write_str(
                "this `{` is never closed; add `}` after the expression, or write `{{` for a brace",
            ),
            SyntaxErrorKind::LoneBraceInText => {
                f.write_str("this `}` has no `{` to close; write `}}` for a brace in text")
            }
            SyntaxErrorKind::UnknownEscape { character } => write_unknown_escape(f, *character),
            SyntaxErrorKind::BadUnicodeEscape => {
                f.write_str("a `\\u` escape holds a character's code in hex, as in `\\u{1F600}`")
            }
            SyntaxErrorKind::TooManyDecimals => {
                f.write_str("a number prints with at most 20 decimals")
            }
            SyntaxErrorKind::BracketNotClosed { bracket, after } => {
                let (open, close) = (bracket.open(), bracket.close());
                match bracket {
                    Bracket::Paren | Bracket::Square => {
                        let text = after.text(self.source);
                        write!(
                            f,
                            "this `{open}` is never closed; add `{close}` after `{text}`"
                        )
                    }
                    Bracket::Brace => write!(
                        f,
                        "this `{open}` is never closed; add `{close}` where its block ends"
                    ),
                }
            }
            SyntaxErrorKind::BracketNotOpened { bracket } => {
                let (close, open) = (bracket.close(), bracket.open());
                write!(f, "this `{close}` has no `{open}` to close; remove it")
            }
            SyntaxErrorKind::NestedTooDeep { nesting } => {
                let into = match nesting {
                    Nesting::Expression => "a `let`",
                    Nesting::Block => "a function",
                };
                write!(
                    f,
                    "this nests more than {} levels deep; move part of it into {into}",
                    crate::MAX_NESTING
                )
            }
            SyntaxErrorKind::Expected {
                expected,
                after,
                found,
            } => {
                write!(f, "expected {expected}")?;
                if let Some(before) = after {
                    write!(f, " after `{}`", before.text(self.source))?;
                }
                f.write_str(", found ")?;
                write_found(f, *found, self.error.span.text(self.source))
            }
            SyntaxErrorKind::MissingThen { after } => write!(
                f,
                "an `if` expression needs `then`; add `then` after `{}`",
                after.text(self.source)
            ),
            SyntaxErrorKind::MissingElse => f.write_str(
                "an `if` expression needs `else`, so it has a value on every bar; add `else` and a \
                 value, such as `else na`",
            ),
            SyntaxErrorKind::AssignInComparison => {
                f.write_str("`=` assigns a value; write `==` to compare")
            }
            SyntaxErrorKind::KeywordAsName { keyword } => write!(
                f,
                "`{}` is a keyword, so it can't be a name; pick another name",
                keyword.text().unwrap_or("")
            ),
            SyntaxErrorKind::ChainedComparison { left, middle, rest } => write!(
                f,
                "comparisons don't chain; write `{} and {} {}`",
                left.text(self.source),
                middle.text(self.source),
                rest.text(self.source)
            ),
            SyntaxErrorKind::NamedArgumentWithEquals => f.write_str(
                "a named argument is written `name: value`, as in `title: \"RSI\"`",
            ),
            SyntaxErrorKind::WordForKeyword { keyword } => {
                let word = self.error.span.text(self.source);
                write!(f, "write `{keyword}` instead of `{word}`")?;
                if *keyword == "let" {
                    f.write_str("; a name takes its type from its value")?;
                }
                Ok(())
            }
            SyntaxErrorKind::BraceOnNextLine => {
                f.write_str("put `{` at the end of the line before")
            }
            SyntaxErrorKind::IfExpressionInOperand => f.write_str(
                "an `if` expression inside an operator goes in brackets, as in \
                 `1 + (if a then b else c)`",
            ),
            SyntaxErrorKind::IsWithoutNa { negated: false } => f.write_str(
                "`is` only checks for `na`, as in `x is na`; write `==` to compare two values",
            ),
            SyntaxErrorKind::IsWithoutNa { negated: true } => f.write_str(
                "`is not` only checks for `na`, as in `x is not na`; write `!=` to compare two \
                 values",
            ),
            SyntaxErrorKind::CompareInAssignment => {
                f.write_str("`==` compares two values; write `=` to assign")
            }
            SyntaxErrorKind::LineStartsWithOperator {
                operator,
                continues,
            } => {
                let written = operator.text().unwrap_or("");
                write!(f, "a statement can't start with `{written}`")?;
                if *continues {
                    write!(
                        f,
                        "; to continue the line before, move `{written}` to the end of that line"
                    )?;
                } else {
                    f.write_str("; it starts with a name or a keyword such as `let`")?;
                }
                Ok(())
            }
            SyntaxErrorKind::ElseWithoutIf => f.write_str(
                "this `else` has no `if` before it; an `else` follows the `}` of an `if`",
            ),
            SyntaxErrorKind::ElseAfterFinalElse => f.write_str(
                "an `if` has one final `else`, after its `else if` branches; remove this one, or \
                 make the one before it `else if`",
            ),
            SyntaxErrorKind::UnnamedStrategyOption => {
                f.write_str("a strategy's options are named, as in `capital: 10_000`")
            }
            SyntaxErrorKind::MissingHeader => f.write_str(
                "after the version line comes the header: `indicator \"…\"`, `strategy \"…\"` or \
                 `library \"…\" version 1.0`",
            ),
            SyntaxErrorKind::ExtraHeader => {
                f.write_str("a script has one header, right after the version line; remove this one")
            }
            SyntaxErrorKind::ValueAsStatement => f.write_str(
                "a value on its own does nothing; assign it with `=`, or pass it to a function such \
                 as `plot`",
            ),
            SyntaxErrorKind::AssignToNonName { operator } => write!(
                f,
                "only a name can be assigned with `{}`, as in `peak = high`",
                operator.text().unwrap_or("")
            ),
            SyntaxErrorKind::TopLevelOnly { keyword } => write!(
                f,
                "`{}` only goes at the top level of a script, outside every block",
                keyword.text().unwrap_or("")
            ),
            SyntaxErrorKind::MisplacedUse => {
                f.write_str("a `use` goes right after the header, before the rest of the script")
            }
            SyntaxErrorKind::ExportOutsideLibrary => {
                f.write_str("only a library exports functions; remove `export`")
            }
            SyntaxErrorKind::NotAFunctionInLibrary => {
                f.write_str("a library holds only functions, written `fn` or `export fn`")
            }
            SyntaxErrorKind::NotAnInputInGroup => f.write_str("a `group` holds only inputs"),
        }
    }
}

impl fmt::Display for Expected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value => f.write_str("a value"),
            Self::Name => f.write_str("a name"),
            Self::Type => f.write_str("a type"),
            Self::Statement => f.write_str("a statement"),
            Self::LineEnd => f.write_str("the end of the line"),
            Self::Token(written) => write!(f, "`{written}`"),
            Self::Separator { bracket } => write!(f, "`,` or `{}`", bracket.close()),
            Self::Title => f.write_str("a name in quotes"),
            Self::Label => f.write_str("a label in quotes"),
            Self::FnBody => f.write_str("`=` or `{`"),
            Self::LibraryVersion => f.write_str("the library's version"),
            Self::VersionRange => f.write_str("a version range"),
            Self::Timing => f.write_str("`tick`, `close`, `every bar` or `every tick`"),
            Self::EveryTiming => f.write_str("`bar` or `tick`"),
        }
    }
}

/// Writes what an [`SyntaxErrorKind::Expected`] error found: a token of `kind` whose text is
/// `text`, or the end of the script.
fn write_found(f: &mut fmt::Formatter<'_>, kind: Option<SyntaxKind>, text: &str) -> fmt::Result {
    match kind {
        None => f.write_str("the end of the script"),
        Some(SyntaxKind::Newline) => f.write_str("the end of the line"),
        Some(SyntaxKind::TextStart) => f.write_str("a text"),
        // A closing bracket the lexer added holds no text, so it shows as the bracket.
        Some(found) if text.is_empty() => write!(f, "`{}`", found.text().unwrap_or("")),
        Some(_) => write!(f, "`{text}`"),
    }
}

/// Shows a character the user can read as itself in backticks, and any other, such as a tab or a
/// no-break space, by its code.
fn write_character(f: &mut fmt::Formatter<'_>, character: char) -> fmt::Result {
    if is_visible(character) {
        write!(f, "`{character}`")
    } else {
        write!(f, "U+{:04X}", u32::from(character))
    }
}

fn write_unknown_escape(f: &mut fmt::Formatter<'_>, character: Option<char>) -> fmt::Result {
    match character {
        Some(escaped) if is_visible(escaped) => write!(f, "`\\{escaped}` isn't an escape")?,
        Some(escaped) => {
            f.write_str("`\\` and ")?;
            write_character(f, escaped)?;
            f.write_str(" aren't an escape")?;
        }
        None => f.write_str("`\\` isn't an escape")?,
    }
    f.write_str("; write `\\\\` for a backslash")
}

/// Whether a character shows as itself, rather than as space or not at all.
fn is_visible(character: char) -> bool {
    character.is_alphanumeric() || character.is_ascii_graphic()
}

#[cfg(test)]
mod tests {
    use alloc::string::{String, ToString};

    use super::{Bracket, Expected, Nesting, SyntaxError, SyntaxErrorKind};
    use crate::span::Span;
    use crate::token::SyntaxKind;

    fn message(kind: SyntaxErrorKind) -> String {
        message_in(kind, "")
    }

    fn message_in(kind: SyntaxErrorKind, source: &str) -> String {
        let error = SyntaxError {
            span: Span::new(0, 0),
            kind,
        };
        error.message(source).to_string()
    }

    // GRAMMAR.md §7, "Messages": a script over the size limit.
    #[test]
    fn script_too_large() {
        assert_eq!(
            message(SyntaxErrorKind::ScriptTooLarge { bytes: 2_000_000 }),
            "this script is 2000000 bytes, and a script can be at most 1048576 (1 MiB)",
            "a 2 MB script"
        );
    }

    // GRAMMAR.md §7, "Messages": a bug in ChartScript.
    #[test]
    fn internal() {
        assert_eq!(
            message(SyntaxErrorKind::Internal),
            "the parser stopped here because of a bug in ChartScript; please report it with this \
             script",
            "a bug"
        );
    }

    // GRAMMAR.md §7, "Messages": `@`, or `é` outside text.
    #[test]
    fn unknown_characters_show_themselves_or_their_code() {
        let cases = [
            ('@', "`@` can only appear in text and comments"),
            ('é', "`é` can only appear in text and comments"),
            ('\u{a0}', "U+00A0 can only appear in text and comments"),
            ('\u{feff}', "U+FEFF can only appear in text and comments"),
        ];
        for (character, expected) in cases {
            let kind = SyntaxErrorKind::UnknownCharacter { character };
            assert_eq!(message(kind), expected, "{character:?}");
        }
    }

    // GRAMMAR.md §7, "Messages": `"\q"`, and a `\` before a character that doesn't show.
    #[test]
    fn unknown_escapes_show_the_character_or_its_code() {
        let cases = [
            (
                Some('q'),
                r"`\q` isn't an escape; write `\\` for a backslash",
            ),
            (
                Some('\t'),
                r"`\` and U+0009 aren't an escape; write `\\` for a backslash",
            ),
            (None, r"`\` isn't an escape; write `\\` for a backslash"),
        ];
        for (character, expected) in cases {
            let kind = SyntaxErrorKind::UnknownEscape { character };
            assert_eq!(message(kind), expected, "{character:?}");
        }
    }

    // GRAMMAR.md §7, "Messages": `x = 2)`, `if a {` and no `}`, and `plot(r, "RSI"` then `let`.
    #[test]
    fn brackets_name_themselves() {
        let not_opened = |bracket| message(SyntaxErrorKind::BracketNotOpened { bracket });
        assert_eq!(
            not_opened(Bracket::Paren),
            "this `)` has no `(` to close; remove it",
            "("
        );
        assert_eq!(
            not_opened(Bracket::Square),
            "this `]` has no `[` to close; remove it",
            "["
        );
        assert_eq!(
            not_opened(Bracket::Brace),
            "this `}` has no `{` to close; remove it",
            "a brace"
        );
        let not_closed = |bracket| SyntaxErrorKind::BracketNotClosed {
            bracket,
            after: Span::new(2, 7),
        };
        assert_eq!(
            message_in(not_closed(Bracket::Brace), "f(\"RSI\""),
            "this `{` is never closed; add `}` where its block ends",
            "a block"
        );
        assert_eq!(
            message_in(not_closed(Bracket::Square), "f(\"RSI\""),
            "this `[` is never closed; add `]` after `\"RSI\"`",
            "quotes the source"
        );
    }

    // GRAMMAR.md §7, "Messages": 300 nested `(`, and 300 nested blocks.
    #[test]
    fn nesting_too_deep_names_the_fix() {
        let too_deep = |nesting| message(SyntaxErrorKind::NestedTooDeep { nesting });
        assert_eq!(
            too_deep(Nesting::Expression),
            "this nests more than 256 levels deep; move part of it into a `let`",
            "an expression"
        );
        assert_eq!(
            too_deep(Nesting::Block),
            "this nests more than 256 levels deep; move part of it into a function",
            "blocks"
        );
    }

    // GRAMMAR.md §7, "Messages": `a && b` and `5mod 2`.
    #[test]
    fn keywords_in_messages_are_spelled_out() {
        let symbol = SyntaxErrorKind::SymbolForKeyword {
            symbol: "&&",
            keyword: SyntaxKind::AndKw,
        };
        assert_eq!(message(symbol), "write `and` instead of `&&`", "&&");
        let space = SyntaxErrorKind::SpaceBeforeKeyword {
            keyword: SyntaxKind::ModKw,
        };
        assert_eq!(message(space), "put a space before `mod`", "5mod");
    }

    // ADR 0015: an error's fix. Only the version line's errors have one yet.
    #[test]
    fn only_version_errors_have_a_fix() {
        let lexed = crate::lex("x").unwrap();
        let fix = lexed.errors[0]
            .fix()
            .expect("a missing version line has a fix");
        assert_eq!(fix.span, Span::new(0, 0), "inserts at the start");
        let error = SyntaxError {
            span: Span::new(0, 1),
            kind: SyntaxErrorKind::BadColor,
        };
        assert_eq!(error.fix(), None, "a bad colour has none yet");
    }

    /// The message of an `Expected` error at `found`, which is `span` in `source`, after `after`.
    fn expected_in(
        expected: Expected,
        source: &str,
        after: Option<Span>,
        found: Option<SyntaxKind>,
        span: Span,
    ) -> String {
        let error = SyntaxError {
            span,
            kind: SyntaxErrorKind::Expected {
                expected,
                after,
                found,
            },
        };
        error.message(source).to_string()
    }

    // GRAMMAR.md §7, "Messages": what the grammar needs, after what, and what's there instead.
    #[test]
    fn expected_names_what_goes_there() {
        let source = "f(a b";
        let cases = [
            (Expected::Value, "a value"),
            (Expected::Name, "a name"),
            (Expected::Type, "a type"),
            (Expected::LineEnd, "the end of the line"),
            (Expected::Token("in"), "`in`"),
            (
                Expected::Separator {
                    bracket: Bracket::Paren,
                },
                "`,` or `)`",
            ),
            (
                Expected::Separator {
                    bracket: Bracket::Square,
                },
                "`,` or `]`",
            ),
            (Expected::Title, "a name in quotes"),
            (Expected::Label, "a label in quotes"),
            (Expected::FnBody, "`=` or `{`"),
            (Expected::LibraryVersion, "the library's version"),
            (Expected::VersionRange, "a version range"),
            (
                Expected::Timing,
                "`tick`, `close`, `every bar` or `every tick`",
            ),
            (Expected::EveryTiming, "`bar` or `tick`"),
        ];
        for (expected, what) in cases {
            let message = expected_in(
                expected,
                source,
                Some(Span::new(2, 3)),
                Some(SyntaxKind::Ident),
                Span::new(4, 5),
            );
            assert_eq!(
                message,
                alloc::format!("expected {what} after `a`, found `b`"),
                "{expected:?}"
            );
        }
        let statement = expected_in(
            Expected::Statement,
            source,
            None,
            Some(SyntaxKind::Ident),
            Span::new(4, 5),
        );
        assert_eq!(
            statement, "expected a statement, found `b`",
            "with nothing before"
        );
    }

    // GRAMMAR.md §7, "Messages": a line end, a text, the end of the script and a bracket the lexer
    // added each show as what they are.
    #[test]
    fn expected_names_what_it_found() {
        let found = |source: &str, kind: Option<SyntaxKind>, span: Span| {
            expected_in(Expected::Value, source, Some(Span::new(0, 1)), kind, span)
        };
        assert_eq!(
            found("+\n", Some(SyntaxKind::Newline), Span::new(1, 2)),
            "expected a value after `+`, found the end of the line",
            "a line end"
        );
        assert_eq!(
            found("+\"t\"", Some(SyntaxKind::TextStart), Span::new(1, 2)),
            "expected a value after `+`, found a text",
            "a text"
        );
        assert_eq!(
            found("+", None, Span::new(1, 1)),
            "expected a value after `+`, found the end of the script",
            "the end"
        );
        assert_eq!(
            found("+", Some(SyntaxKind::CloseParen), Span::new(1, 1)),
            "expected a value after `+`, found `)`",
            "a bracket the lexer added"
        );
    }
}
