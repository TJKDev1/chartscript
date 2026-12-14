//! The lexer: source text to tokens (GRAMMAR.md §2, ADR 0015).
//!
//! It runs in three steps. [`Lexer`] reads the tokens as written, turning anything it can't read
//! into an `Error` token with an error. [`brackets`] then closes brackets left open where
//! GRAMMAR.md §7 says, and [`statement_ends`] turns the line ends that end a statement into
//! `Newline` tokens.

mod brackets;
mod literals;
mod statement_ends;
mod text;

use alloc::vec::Vec;

use crate::errors::{SyntaxError, SyntaxErrorKind};
use crate::span::Span;
use crate::token::{SyntaxKind, Token, keyword};
use crate::version_line::{self, VersionLine};

/// A script's tokens, ready for the parser, and the errors found while reading them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lexed {
    /// Every token in source order, trivia included. Their spans cover the source exactly, one
    /// after another, so printing them gives the source back. Two kinds of token are empty: a
    /// closing bracket the lexer added, and the end of a text that was never closed.
    pub tokens: Vec<Token>,
    /// The errors, in the order of their spans' starts. There are at most as many as the source
    /// has bytes, plus one: each points at its own `Error` token or bracket, except one for the
    /// version line, which an empty script has too.
    ///
    /// They aren't yet limited to one per statement and 100 per script (GRAMMAR.md §7). The parser
    /// does that, because it knows where statements end.
    pub errors: Vec<SyntaxError>,
}

/// Reads `source` into tokens.
///
/// The version line is read as [`read_version`](crate::read_version) reads it, and an error there
/// is among the errors. The rest is read with the newest version's rules, whatever the line says.
///
/// # Errors
///
/// A [`SyntaxErrorKind::ScriptTooLarge`] error, pointing at the start, if `source` is longer than
/// [`MAX_SCRIPT_BYTES`](crate::MAX_SCRIPT_BYTES). The lexer doesn't read such a script at all.
pub fn lex(source: &str) -> Result<Lexed, SyntaxError> {
    if source.len() > crate::MAX_SCRIPT_BYTES {
        let kind = SyntaxErrorKind::ScriptTooLarge {
            bytes: source.len(),
        };
        return Err(SyntaxError {
            span: Span::new(0, 0),
            kind,
        });
    }
    let (read, mut errors) = Lexer::new(source).run();
    let mut tokens = brackets::close_brackets(source, read, &mut errors);
    statement_ends::mark_statement_ends(&mut tokens);
    errors.sort_by_key(|error| error.span.start);
    Ok(Lexed { tokens, errors })
}

/// Reads tokens as written, from `pos` up to `end`.
struct Lexer<'a> {
    source: &'a str,
    /// The next byte to read. Always at a character boundary.
    pos: usize,
    /// Where reading stops: the end of the source, or of an interpolation's expression while the
    /// lexer reads one.
    end: usize,
    tokens: Vec<Token>,
    errors: Vec<SyntaxError>,
    version_line: Option<VersionLine>,
    /// The kind of the last token that isn't trivia. It decides what a word or a number after it
    /// is: a word after `.` is a name, and digits after `version` are a library's version.
    last_significant: Option<SyntaxKind>,
    /// Whether the text being read, or the last one read, started right after `use`.
    text_after_use: bool,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            pos: 0,
            end: source.len(),
            // Most tokens are a few bytes long, so this rarely grows.
            tokens: Vec::with_capacity(source.len().checked_div(3).unwrap_or(0)),
            errors: Vec::new(),
            version_line: None,
            last_significant: None,
            text_after_use: false,
        }
    }

    fn run(mut self) -> (Vec<Token>, Vec<SyntaxError>) {
        if self.source.starts_with('\u{feff}') {
            self.push(SyntaxKind::Bom, '\u{feff}'.len_utf8());
        }
        match version_line::scan(self.source) {
            Ok(line) => {
                if let Err(error) = version_line::check(self.source, &line) {
                    self.errors.push(error.into());
                }
                self.version_line = Some(line);
            }
            Err(missing) => self.errors.push(missing.into()),
        }
        while self.pos < self.end {
            self.lex_token();
        }
        (self.tokens, self.errors)
    }

    /// Reads one token, or the several of a text. Each call takes at least one byte, so the
    /// lexer can't loop forever.
    fn lex_token(&mut self) {
        if self.lex_version_line() {
            return;
        }
        let rest = self.rest();
        match rest {
            [b' ' | b'\t', ..] => self.push(SyntaxKind::Whitespace, run_length(rest, is_space)),
            [b'\n', ..] => self.push(SyntaxKind::LineEnd, 1),
            [b'\r', b'\n', ..] => self.push(SyntaxKind::LineEnd, 2),
            [b'\r', ..] => self.push_error(1, SyntaxErrorKind::LoneCarriageReturn),
            [b'/', b'/', ..] => {
                self.push(
                    SyntaxKind::Comment,
                    run_length(rest, |byte| byte != b'\n' && byte != b'\r'),
                );
            }
            [b'"', ..] => self.lex_text(),
            [b'#', ..] => self.lex_color(),
            [b'0'..=b'9', ..] => self.lex_number(),
            [b'a'..=b'z' | b'A'..=b'Z', ..] => self.lex_word(),
            [b'_', ..] => self.push_error(
                run_length(rest, is_word),
                SyntaxErrorKind::NameStartsWithUnderscore,
            ),
            [b'\'', ..] => self.push_error(
                single_quoted_length(rest),
                SyntaxErrorKind::SingleQuotedText,
            ),
            [b'%', ..] => self.push_error(1, SyntaxErrorKind::PercentWithoutNumber),
            _ => self.lex_symbol(),
        }
    }

    /// Reads `chartscript` and the version after it as the version line's tokens, if `pos` is at
    /// either. [`version_line::check`] has already reported what's wrong with them.
    fn lex_version_line(&mut self) -> bool {
        let Some(line) = &self.version_line else {
            return false;
        };
        let (kind, length) = if self.pos == line.word.start {
            (SyntaxKind::ChartscriptKw, line.word.len())
        } else if self.pos == line.version.start && !line.version.is_empty() {
            let kind = if line.is_well_formed(self.source) {
                SyntaxKind::LanguageVersion
            } else {
                SyntaxKind::Error
            };
            (kind, line.version.len())
        } else {
            return false;
        };
        self.push(kind, length);
        true
    }

    fn lex_word(&mut self) {
        let length = run_length(self.rest(), is_word);
        let word = self.rest_text().get(..length).unwrap_or("");
        let kind = match keyword(word) {
            // After `.`, every word is a name, so a library's `select` stays callable as
            // `lv.select(…)` from a version that made `select` a keyword (GRAMMAR.md §2).
            Some(kind) if self.last_significant != Some(SyntaxKind::Dot) => kind,
            Some(_) | None => SyntaxKind::Ident,
        };
        self.push(kind, length);
    }

    fn lex_symbol(&mut self) {
        let rest = self.rest();
        if let Some((kind, length)) = symbol(rest) {
            self.push(kind, length);
            return;
        }
        let (symbol, keyword) = match rest {
            [b'&', b'&', ..] => ("&&", SyntaxKind::AndKw),
            [b'|', b'|', ..] => ("||", SyntaxKind::OrKw),
            [b'!', ..] => ("!", SyntaxKind::NotKw),
            _ => {
                let character = self
                    .rest_text()
                    .chars()
                    .next()
                    .unwrap_or(char::REPLACEMENT_CHARACTER);
                self.push_error(
                    character.len_utf8(),
                    SyntaxErrorKind::UnknownCharacter { character },
                );
                return;
            }
        };
        self.push_error(
            symbol.len(),
            SyntaxErrorKind::SymbolForKeyword { symbol, keyword },
        );
    }

    /// The bytes left to read, up to `end`.
    fn rest(&self) -> &'a [u8] {
        self.source
            .as_bytes()
            .get(self.pos..self.end)
            .unwrap_or_default()
    }

    /// The text left to read, up to `end`.
    fn rest_text(&self) -> &'a str {
        self.source.get(self.pos..self.end).unwrap_or("")
    }

    /// Adds a token of `length` bytes at `pos`, and moves past it.
    fn push(&mut self, kind: SyntaxKind, length: usize) {
        let start = self.pos;
        self.pos = self.pos.saturating_add(length);
        self.emit(kind, start, self.pos);
    }

    /// Adds an `Error` token of `length` bytes at `pos`, with the error that says why.
    fn push_error(&mut self, length: usize, kind: SyntaxErrorKind) {
        let start = self.pos;
        self.push(SyntaxKind::Error, length);
        self.errors.push(SyntaxError {
            span: Span::from_offsets(start, self.pos),
            kind,
        });
    }

    /// Adds a token from `start` to `end` without moving `pos`.
    fn emit(&mut self, kind: SyntaxKind, start: usize, end: usize) {
        self.tokens.push(Token {
            kind,
            span: Span::from_offsets(start, end),
        });
        if kind.is_trivia() {
            return;
        }
        if kind == SyntaxKind::TextStart {
            self.text_after_use = self.last_significant == Some(SyntaxKind::UseKw);
        }
        self.last_significant = Some(kind);
    }

    /// Whether the next token comes right after `use` and a text, where a version range goes.
    fn after_use_and_text(&self) -> bool {
        self.text_after_use && self.last_significant == Some(SyntaxKind::TextEnd)
    }
}

/// The symbol `rest` starts with, and its length. The longest one wins: `..=` over `..`.
fn symbol(rest: &[u8]) -> Option<(SyntaxKind, usize)> {
    use SyntaxKind as K;
    let found = match rest {
        [b'.', b'.', b'=', ..] => (K::DotDotEquals, 3),
        [b'.', b'.', ..] => (K::DotDot, 2),
        [b'=', b'=', ..] => (K::EqualsEquals, 2),
        [b'!', b'=', ..] => (K::BangEquals, 2),
        [b'<', b'=', ..] => (K::LessEquals, 2),
        [b'>', b'=', ..] => (K::GreaterEquals, 2),
        [b'+', b'=', ..] => (K::PlusEquals, 2),
        [b'-', b'=', ..] => (K::MinusEquals, 2),
        [b'*', b'=', ..] => (K::StarEquals, 2),
        [b'/', b'=', ..] => (K::SlashEquals, 2),
        [b'?', b'?', ..] => (K::QuestionQuestion, 2),
        [b'.', ..] => (K::Dot, 1),
        [b'=', ..] => (K::Equals, 1),
        [b'<', ..] => (K::Less, 1),
        [b'>', ..] => (K::Greater, 1),
        [b'+', ..] => (K::Plus, 1),
        [b'-', ..] => (K::Minus, 1),
        [b'*', ..] => (K::Star, 1),
        [b'/', ..] => (K::Slash, 1),
        [b'(', ..] => (K::OpenParen, 1),
        [b')', ..] => (K::CloseParen, 1),
        [b'[', ..] => (K::OpenBracket, 1),
        [b']', ..] => (K::CloseBracket, 1),
        [b'{', ..] => (K::OpenBrace, 1),
        [b'}', ..] => (K::CloseBrace, 1),
        [b',', ..] => (K::Comma, 1),
        [b':', ..] => (K::Colon, 1),
        _ => return None,
    };
    Some(found)
}

/// The length of `'text'` up to its closing `'` on the same line, or 1 for a `'` with none.
fn single_quoted_length(rest: &[u8]) -> usize {
    let inside = rest.get(1..).unwrap_or_default();
    let length = inside
        .iter()
        .take_while(|byte| !matches!(byte, b'\'' | b'\n' | b'\r'))
        .count();
    if inside.get(length) == Some(&b'\'') {
        length.saturating_add(2)
    } else {
        1
    }
}

/// The number of bytes at the start of `rest` that `belongs` accepts.
fn run_length(rest: &[u8], belongs: impl Fn(u8) -> bool) -> usize {
    rest.iter().take_while(|byte| belongs(**byte)).count()
}

fn is_space(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// A letter, digit or `_`: what follows the first letter of a name, or a number's unit.
fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::string::ToString;
    use alloc::vec::Vec;

    use super::lex;
    use crate::errors::SyntaxErrorKind;
    use crate::testing::{errors, significant};
    use crate::token::SyntaxKind as K;
    use crate::{MAX_SCRIPT_BYTES, Span};

    // GRAMMAR.md §7, "Limits": a script is at most 1 MiB.
    #[test]
    fn a_script_of_1_mib_is_read() {
        let mut source = "chartscript 1\n".to_owned();
        source.extend(core::iter::repeat_n(
            ' ',
            MAX_SCRIPT_BYTES.saturating_sub(source.len()),
        ));
        assert_eq!(source.len(), MAX_SCRIPT_BYTES, "exactly 1 MiB");
        let lexed = lex(&source).expect("1 MiB is allowed");
        assert_eq!(lexed.errors, [], "no errors");
    }

    // GRAMMAR.md §7, "Limits" and "Messages": a larger script is one error, before lexing.
    #[test]
    fn a_larger_script_is_one_error() {
        let source = " ".repeat(2_000_000);
        let error = lex(&source).expect_err("2 MB is too large");
        assert_eq!(error.span, Span::new(0, 0), "points at the start");
        assert_eq!(
            error.to_string(),
            "this script is 2000000 bytes, and a script can be at most 1048576 (1 MiB)",
            "the message"
        );
        let just_over = " ".repeat(MAX_SCRIPT_BYTES.saturating_add(1));
        assert!(lex(&just_over).is_err(), "one byte over");
    }

    // GRAMMAR.md §2: a byte order mark at the very start is skipped, and anywhere else is an error.
    #[test]
    fn a_byte_order_mark_is_skipped_only_at_the_start() {
        let lexed = lex("\u{feff}chartscript 1").unwrap();
        assert_eq!(lexed.tokens[0].kind, K::Bom, "a BOM token first");
        assert_eq!(lexed.errors, [], "no errors");
        assert_eq!(
            errors("chartscript 1\nx\u{feff}"),
            [(
                "\u{feff}",
                "U+FEFF can only appear in text and comments".to_owned()
            )],
            "a BOM later on"
        );
    }

    // GRAMMAR.md §2: spaces and tabs separate tokens, and `//` starts a comment to the line end.
    #[test]
    fn spaces_tabs_and_comments_are_trivia() {
        let lexed = lex("chartscript 1 \t// a comment\r\n").unwrap();
        let kinds: Vec<K> = lexed.tokens.iter().map(|token| token.kind).collect();
        let expected = [
            K::ChartscriptKw,
            K::Whitespace,
            K::LanguageVersion,
            K::Whitespace,
            K::Comment,
            K::Newline,
        ];
        assert_eq!(kinds, expected, "the tokens");
        assert_eq!(
            lexed.tokens[4].span.len(),
            12,
            "the comment stops before the CRLF"
        );
    }

    // GRAMMAR.md §2 and §7: a CR on its own is an error, even in a comment, which it ends.
    #[test]
    fn a_lone_cr_is_an_error() {
        let message =
            "a line ends with LF or CRLF, not CR alone; save the script with other line ends";
        assert_eq!(
            errors("chartscript 1\rx"),
            [("\r", message.to_owned())],
            "after code"
        );
        assert_eq!(
            errors("chartscript 1 // a\rb"),
            [("\r", message.to_owned())],
            "in a comment"
        );
        assert_eq!(
            significant("chartscript 1 // a\rb").last(),
            Some(&(K::Ident, "b")),
            "b is code"
        );
    }

    // GRAMMAR.md §2, "Names and keywords": a name is a letter, then letters, digits and `_`.
    #[test]
    fn names_and_keywords() {
        let tokens = significant("chartscript 1\nlet fast_len2 = x");
        let expected = [
            (K::LetKw, "let"),
            (K::Ident, "fast_len2"),
            (K::Equals, "="),
            (K::Ident, "x"),
        ];
        assert_eq!(tokens[3..], expected, "a declaration");
        assert_eq!(
            significant("chartscript 1\nLet")[3],
            (K::Ident, "Let"),
            "keywords are lower case"
        );
    }

    // GRAMMAR.md §2: after `.`, any word is a name, keywords included.
    #[test]
    fn a_word_after_a_dot_is_a_name() {
        let tokens = significant("chartscript 1\nlv.select(x).if");
        assert_eq!(
            tokens[4..6],
            [(K::Dot, "."), (K::Ident, "select")],
            "a name after `.`"
        );
        assert_eq!(
            tokens[9..],
            [(K::Dot, "."), (K::Ident, "if")],
            "a keyword after `.`"
        );
        assert_eq!(
            significant("chartscript 1\nx. if")[5],
            (K::Ident, "if"),
            "spaces between"
        );
    }

    // GRAMMAR.md §2: `chartscript` means something only on the version line.
    #[test]
    fn chartscript_is_a_name_elsewhere() {
        let tokens = significant("chartscript 1\nchartscript 2");
        assert_eq!(
            tokens[0],
            (K::ChartscriptKw, "chartscript"),
            "the version line"
        );
        assert_eq!(
            tokens[3..],
            [(K::Ident, "chartscript"), (K::Number, "2")],
            "a later line"
        );
    }

    // GRAMMAR.md §2, "Names and keywords": a name starts with a letter.
    #[test]
    fn a_name_cannot_start_with_an_underscore() {
        assert_eq!(
            errors("chartscript 1\n_1 + _x2"),
            [
                ("_1", "a name starts with a letter, not `_`".to_owned()),
                ("_x2", "a name starts with a letter, not `_`".to_owned()),
            ],
            "names starting with `_`"
        );
    }

    // GRAMMAR.md §2, "Symbols".
    #[test]
    fn symbols() {
        let source =
            "chartscript 1\n( ) [ ] { } , : . = += -= *= /= == != < <= > >= + - * / ?? .. ..=";
        let tokens = significant(source);
        let texts: Vec<&str> = tokens[3..]
            .iter()
            .map(|(kind, text)| {
                assert_eq!(kind.text(), Some(*text), "{text} has its own kind");
                *text
            })
            .collect();
        assert_eq!(texts.len(), 27, "every symbol");
        assert_eq!(
            significant("chartscript 1\na...b")[4..6],
            [(K::DotDot, ".."), (K::Dot, ".")],
            "..."
        );
    }

    // GRAMMAR.md §7: symbols from other languages name the keyword to write instead.
    #[test]
    fn symbols_from_other_languages() {
        let found = errors("chartscript 1\na && b || !c & d | e ? f");
        let wanted = [
            ("&&", "write `and` instead of `&&`"),
            ("||", "write `or` instead of `||`"),
            ("!", "write `not` instead of `!`"),
            ("&", "`&` can only appear in text and comments"),
            ("|", "`|` can only appear in text and comments"),
            ("?", "`?` can only appear in text and comments"),
        ];
        let expected: Vec<(&str, alloc::string::String)> = wanted
            .iter()
            .map(|(text, message)| (*text, message.to_string()))
            .collect();
        assert_eq!(found, expected, "each symbol");
    }

    // GRAMMAR.md §2: names are ASCII, so other characters can only be in text and comments.
    #[test]
    fn unknown_characters() {
        assert_eq!(
            errors("chartscript 1\nprix_é @ \u{a0}"),
            [
                ("é", "`é` can only appear in text and comments".to_owned()),
                ("@", "`@` can only appear in text and comments".to_owned()),
                (
                    "\u{a0}",
                    "U+00A0 can only appear in text and comments".to_owned()
                ),
            ],
            "non-ASCII and unknown characters"
        );
    }

    // GRAMMAR.md §2, "Text": text is in double quotes.
    #[test]
    fn single_quotes() {
        let message = "text goes in double quotes, as in `\"RSI\"`";
        assert_eq!(
            errors("chartscript 1\nx = 'RSI'"),
            [("'RSI'", message.to_owned())],
            "closed"
        );
        assert_eq!(
            errors("chartscript 1\nx = 'RSI\n"),
            [("'", message.to_owned())],
            "not closed"
        );
    }

    // GRAMMAR.md §2 and §7: `%` only follows a number.
    #[test]
    fn a_percent_sign_without_a_number() {
        let message = "`%` only makes fractions such as `25%`; write `x mod 2` for the remainder";
        assert_eq!(
            errors("chartscript 1\nx % 2"),
            [("%", message.to_owned())],
            "x % 2"
        );
        assert_eq!(
            significant("chartscript 1\n25%")[3],
            (K::Percent, "25%"),
            "25%"
        );
    }

    // ADR 0016: the version line's tokens, and the error the lexer reports for it.
    #[test]
    fn the_version_line() {
        let tokens = significant("// top\n\nchartscript 7 x");
        assert_eq!(
            tokens[..3],
            [
                (K::ChartscriptKw, "chartscript"),
                (K::LanguageVersion, "7"),
                (K::Ident, "x")
            ],
            "tokens"
        );
        let lexed = lex("Chartscript 2.0").unwrap();
        assert_eq!(
            lexed.tokens[2].kind,
            K::Error,
            "a version that isn't a whole number"
        );
        assert!(
            matches!(lexed.errors[0].kind, SyntaxErrorKind::Version(_)),
            "one version error"
        );
        assert_eq!(lexed.errors.len(), 1, "only that error");
        let missing = lex("indicator \"x\"").unwrap();
        assert_eq!(
            missing.errors[0].span.text("indicator \"x\""),
            "indicator",
            "a missing line"
        );
    }

    // ADR 0015: errors come in the order of the source, whichever step found them.
    #[test]
    fn errors_are_in_source_order() {
        let lexed = lex("chartscript 1\nf(a @ \n let x = 1").unwrap();
        let starts: Vec<u32> = lexed.errors.iter().map(|error| error.span.start).collect();
        assert_eq!(starts, [15, 18], "the `(` before the `@`");
    }
}
