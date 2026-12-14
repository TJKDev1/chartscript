//! Syntax errors and their messages (GRAMMAR.md §7, "Messages").

use alloc::string::String;
use core::fmt;

use crate::span::Span;
use crate::token::SyntaxKind;
use crate::version_line::VersionErrorKind;

/// A syntax error: where it is and what's wrong.
///
/// Its `Display` is the message a user sees after the line and column, in the language's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxError {
    /// The source the error points at: the token that's wrong, or the opening bracket that's
    /// never closed.
    pub span: Span,
    /// What's wrong.
    pub kind: SyntaxErrorKind,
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
        /// The same timeframe as a whole number of a smaller unit, such as `90m`, if there is one.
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
        /// The `\` and the character after it, if any.
        escape: String,
    },
    /// A `\u` in text that isn't a character's code in hex braces, such as `\u{1F600}`.
    BadUnicodeEscape,
    /// An interpolation that asks for more than 20 decimals, as in `{close:21}`.
    TooManyDecimals,
    /// A bracket that's never closed. The lexer added a closing bracket where it had to close it.
    BracketNotClosed {
        /// The kind of bracket.
        bracket: Bracket,
        /// The text after which the closing bracket goes: the last token before it, or a whole
        /// text.
        after: String,
    },
    /// A closing bracket with no opening bracket of its kind to close.
    BracketNotOpened {
        /// The kind of bracket.
        bracket: Bracket,
    },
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// The source to replace. An empty span inserts at its offset.
    pub span: Span,
    /// The new text.
    pub replacement: String,
}

impl From<crate::version_line::VersionError> for SyntaxError {
    fn from(error: crate::version_line::VersionError) -> Self {
        Self {
            span: error.span,
            kind: SyntaxErrorKind::Version(error.kind),
        }
    }
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind.fmt(f)
    }
}

impl core::error::Error for SyntaxError {}

const LONE_CR: &str =
    "a line ends with LF or CRLF, not CR alone; save the script with other line ends";
const UNDERSCORE_NAME: &str = "a name starts with a letter, not `_`";
const SINGLE_QUOTES: &str = "text goes in double quotes, as in `\"RSI\"`";
const PERCENT: &str = "`%` only makes fractions such as `25%`; write `x mod 2` for the remainder";
const TOO_LARGE: &str = "this number is too large; the largest is about 1.8e308";
const UNDERSCORE: &str = "a `_` in a number goes between two digits, as in `10_000`";
const BAD_COLOR: &str = "a colour is `#` and 6 or 8 hex digits, such as `#7c5cff`";
const BAD_LIBRARY_VERSION: &str =
    "a library's version is two or three whole numbers, such as `1.0` or `1.0.2`";
const BAD_VERSION_RANGE: &str = "a version range is written `1.x`, `1.2`, `1.2.x` or `1.2.3`";
const TEXT_NOT_CLOSED: &str = "this text is never closed; add `\"` before the line ends";
const INTERPOLATION_NOT_CLOSED: &str =
    "this `{` is never closed; close it with `}`, or write `{{` for a brace";
const LONE_BRACE: &str = "this `}` closes nothing; write `}}` for a brace in text";
const BAD_UNICODE: &str = "a `\\u` escape holds a character's code in hex, as in `\\u{1F600}`";
const TOO_MANY_DECIMALS: &str = "a number prints with at most 20 decimals";

impl fmt::Display for SyntaxErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ScriptTooLarge { bytes } => write!(
                f,
                "this script is {bytes} bytes, and a script can be at most {} (1 MiB)",
                crate::MAX_SCRIPT_BYTES
            ),
            Self::Version(kind) => kind.fmt(f),
            Self::LoneCarriageReturn => f.write_str(LONE_CR),
            Self::UnknownCharacter { character } => write_unknown_character(f, *character),
            Self::NameStartsWithUnderscore => f.write_str(UNDERSCORE_NAME),
            Self::SymbolForKeyword { symbol, keyword } => {
                write!(
                    f,
                    "write `{}` instead of `{symbol}`",
                    keyword.text().unwrap_or("")
                )
            }
            Self::SingleQuotedText => f.write_str(SINGLE_QUOTES),
            Self::PercentWithoutNumber => f.write_str(PERCENT),
            Self::NumberTooLarge => f.write_str(TOO_LARGE),
            Self::MisplacedUnderscore => f.write_str(UNDERSCORE),
            Self::FractionalTimeframe { suggestion } => write_fractional(f, suggestion.as_deref()),
            Self::SpaceBeforeKeyword { keyword } => {
                write!(f, "put a space before `{}`", keyword.text().unwrap_or(""))
            }
            Self::UnknownUnit { unit } => write!(
                f,
                "`{unit}` isn't a unit; a number can end in `%`, `R`, `m`, `h`, `d`, `w` or `mo`"
            ),
            Self::BadColor => f.write_str(BAD_COLOR),
            Self::BadLibraryVersion => f.write_str(BAD_LIBRARY_VERSION),
            Self::BadVersionRange => f.write_str(BAD_VERSION_RANGE),
            Self::TextNotClosed => f.write_str(TEXT_NOT_CLOSED),
            Self::InterpolationNotClosed => f.write_str(INTERPOLATION_NOT_CLOSED),
            Self::LoneBraceInText => f.write_str(LONE_BRACE),
            Self::UnknownEscape { escape } => {
                write!(
                    f,
                    "`{escape}` isn't an escape; write `\\\\` for a backslash"
                )
            }
            Self::BadUnicodeEscape => f.write_str(BAD_UNICODE),
            Self::TooManyDecimals => f.write_str(TOO_MANY_DECIMALS),
            Self::BracketNotClosed { bracket, after } => write_not_closed(f, *bracket, after),
            Self::BracketNotOpened { bracket } => {
                let (close, open) = (bracket.close(), bracket.open());
                write!(f, "this `{close}` has no `{open}` to close; remove it")
            }
        }
    }
}

/// Shows a character the user can read as itself, and any other, such as a no-break space, by its
/// code.
fn write_unknown_character(f: &mut fmt::Formatter<'_>, character: char) -> fmt::Result {
    if character.is_alphanumeric() || character.is_ascii_graphic() {
        write!(f, "`{character}` can only appear in text and comments")
    } else {
        let code = u32::from(character);
        write!(f, "U+{code:04X} can only appear in text and comments")
    }
}

fn write_fractional(f: &mut fmt::Formatter<'_>, suggestion: Option<&str>) -> fmt::Result {
    match suggestion {
        Some(whole) => write!(f, "timeframes are whole numbers; write `{whole}`"),
        None => f.write_str("timeframes are whole numbers, such as `90m` or `4h`"),
    }
}

fn write_not_closed(f: &mut fmt::Formatter<'_>, bracket: Bracket, after: &str) -> fmt::Result {
    let (open, close) = (bracket.open(), bracket.close());
    match bracket {
        Bracket::Paren | Bracket::Square => {
            write!(
                f,
                "this `{open}` is never closed; add `{close}` after `{after}`"
            )
        }
        Bracket::Brace => write!(
            f,
            "this `{open}` is never closed; add `{close}` where its block ends"
        ),
    }
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::string::{String, ToString};

    use super::{Bracket, SyntaxErrorKind};
    use crate::token::SyntaxKind;

    fn message(kind: &SyntaxErrorKind) -> String {
        kind.to_string()
    }

    // GRAMMAR.md §7, "Messages": a script over the size limit.
    #[test]
    fn script_too_large() {
        assert_eq!(
            message(&SyntaxErrorKind::ScriptTooLarge { bytes: 2_000_000 }),
            "this script is 2000000 bytes, and a script can be at most 1048576 (1 MiB)",
            "a 2 MB script"
        );
    }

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
            assert_eq!(message(&kind), expected, "{character:?}");
        }
    }

    #[test]
    fn brackets_name_themselves() {
        let not_opened = |bracket| message(&SyntaxErrorKind::BracketNotOpened { bracket });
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
        let not_closed = SyntaxErrorKind::BracketNotClosed {
            bracket: Bracket::Brace,
            after: "x".to_owned(),
        };
        assert_eq!(
            message(&not_closed),
            "this `{` is never closed; add `}` where its block ends",
            "a block"
        );
    }

    #[test]
    fn keywords_in_messages_are_spelled_out() {
        let symbol = SyntaxErrorKind::SymbolForKeyword {
            symbol: "&&",
            keyword: SyntaxKind::AndKw,
        };
        assert_eq!(message(&symbol), "write `and` instead of `&&`", "&&");
        let space = SyntaxErrorKind::SpaceBeforeKeyword {
            keyword: SyntaxKind::ModKw,
        };
        assert_eq!(message(&space), "put a space before `mod`", "5mod");
    }
}
