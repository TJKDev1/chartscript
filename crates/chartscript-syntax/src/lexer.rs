//! The lexer: source text to tokens (GRAMMAR.md §2, ADR 0015).
//!
//! It reads the version line first, because the version decides which words are keywords. The rest
//! runs in three steps, in [`Lexer::lex_script`]. [`Lexer`] reads the tokens as written, turning
//! anything it can't read into an `Error` token with an error. [`brackets`] then closes brackets
//! left open where GRAMMAR.md §7 says, and [`statement_ends`] turns the line ends that end a
//! statement into `Newline` tokens. `literals` and `text` hold the first step's readers for numbers
//! and text.

mod brackets;
mod literals;
mod statement_ends;
mod text;

use alloc::vec::Vec;

use crate::bytes::{is_line_end, is_space, is_word, run_length};
use crate::errors::{SyntaxError, SyntaxErrorKind};
use crate::span::Span;
use crate::token::{SyntaxKind, Token, keyword};
use crate::version_line::{self, LanguageVersion, VersionLine};
use crate::work::count_steps;

pub(crate) use literals::number_value;
pub(crate) use text::digits_value;

/// A script's tokens, ready for the parser, and the errors found while reading them.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Lexed {
    /// Every token in source order, trivia included. Their spans cover the source exactly, one
    /// after another, so printing them gives the source back. Two kinds of token are empty: a
    /// closing bracket the lexer added, and the end of a text that was never closed.
    pub tokens: Vec<Token>,
    /// The errors, in the order of their spans' starts. At most one per byte of source, plus one
    /// for the version line, so a hostile script can't make the list grow faster than itself.
    /// Every error but the version line's points at a token of its own: an `Error` token, an
    /// opening bracket, or the `"` of a text that's never closed.
    ///
    /// They aren't yet limited to one per statement and 100 per script (GRAMMAR.md §7). The
    /// syntax tree does that, because it knows where statements end.
    pub errors: Vec<SyntaxError>,
    /// The language version the version line names, or `None` if the line is wrong or missing,
    /// or names a version this compiler doesn't support. Then an error says why.
    pub version: Option<LanguageVersion>,
    /// The version whose rules the script is read by, whether or not its version line is right:
    /// [`version`](Self::version), or the one the line's fix writes. If neither is a version this
    /// compiler supports, it's the newest (LANGUAGE.md §2).
    pub rules_version: LanguageVersion,
}

/// Reads `source` into tokens.
///
/// The version line is read as [`read_version`](crate::read_version) reads it, and an error there
/// is among the errors. The rest is read by the rules of [`Lexed::rules_version`].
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
    Ok(lex_up_to(source, LanguageVersion::NEWEST))
}

/// Reads `source`, which isn't too large, as a compiler does that supports the versions up to
/// `newest`. The tests pass versions that don't exist yet.
pub(crate) fn lex_up_to(source: &str, newest: LanguageVersion) -> Lexed {
    let mut lexer = Lexer::new(source);
    lexer.read_version_line(newest);
    lexer.lex_script()
}

/// Symbols from other languages and the keywords to write instead (GRAMMAR.md §7). Each is an
/// `Error` token, which continues a line as its keyword would (GRAMMAR.md §2).
pub(crate) const SYMBOLS_FOR_KEYWORDS: [(&str, SyntaxKind); 3] = [
    ("&&", SyntaxKind::AndKw),
    ("||", SyntaxKind::OrKw),
    ("!", SyntaxKind::NotKw),
];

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
    /// The version the version line names, once it's read, if it's right and supported.
    version: Option<LanguageVersion>,
    /// The version whose rules apply, as [`Lexed::rules_version`] has it.
    rules_version: LanguageVersion,
    /// The kind of the last token that isn't trivia. It decides what a word or a number after it
    /// is: a word after `.` is a name, and digits after `version` are a library's version.
    last_significant: Option<SyntaxKind>,
    /// Whether a line end came after the last token that isn't trivia. A version after `version`,
    /// or after `use` and a text, is read as one only on the same line.
    line_ended: bool,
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
            version: None,
            rules_version: LanguageVersion::NEWEST,
            last_significant: None,
            line_ended: false,
            text_after_use: false,
        }
    }

    /// Finds the version line and the version whose rules apply, up to `newest`, before any token
    /// is read. The line's tokens are read in their place, by
    /// [`lex_version_line`](Self::lex_version_line).
    fn read_version_line(&mut self, newest: LanguageVersion) {
        self.rules_version = newest;
        match version_line::scan(self.source) {
            Ok(line) => {
                self.rules_version = version_line::rules_version(self.source, &line, newest);
                match version_line::check(self.source, &line, newest) {
                    Ok(supported) => self.version = Some(supported),
                    Err(error) => self.errors.push(error.into()),
                }
                self.version_line = Some(line);
            }
            Err(missing) => self.errors.push(missing.into()),
        }
    }

    /// Reads the tokens, then closes brackets and marks where statements end.
    fn lex_script(mut self) -> Lexed {
        if self.source.starts_with('\u{feff}') {
            self.push(SyntaxKind::Bom, '\u{feff}'.len_utf8());
        }
        self.lex_to_end();
        let mut errors = self.errors;
        let mut tokens = brackets::close_brackets(self.tokens, &mut errors);
        statement_ends::mark_statement_ends(self.source, &mut tokens);
        count_steps(errors.len());
        errors.sort_by_key(|error| error.span.start);
        Lexed {
            tokens,
            errors,
            version: self.version,
            rules_version: self.rules_version,
        }
    }

    /// The keyword spelled `word` in the version whose rules apply.
    fn keyword(&self, word: &str) -> Option<SyntaxKind> {
        keyword(word, self.rules_version)
    }

    /// Reads tokens up to `end`. Each token takes at least one byte. If one ever doesn't, which
    /// would be a bug, the rest goes in one `Error` token, so the lexer can't loop forever
    /// (ADR 0015, "Limits").
    fn lex_to_end(&mut self) {
        while self.pos < self.end {
            count_steps(1);
            let before = self.pos;
            self.lex_token();
            if self.pos == before {
                self.stop();
            }
        }
    }

    /// Puts everything from `pos` to `end` in one `Error` token, with an error that asks for a bug
    /// report. It moves `pos` itself rather than through `push`, so it works even if `push` is
    /// what broke.
    fn stop(&mut self) {
        let start = self.pos;
        self.pos = self.end;
        self.emit(SyntaxKind::Error, start, self.pos);
        self.errors.push(SyntaxError {
            span: Span::from_offsets(start, self.pos),
            kind: SyntaxErrorKind::Internal,
        });
    }

    /// Reads one token, or the several of a text.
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
                let length = run_length(rest, |byte| !is_line_end(byte));
                self.push(SyntaxKind::Comment, length);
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
    /// either. The line can follow comments and blank lines, which are lexed normally, so this is
    /// checked at each token. [`version_line::check`] has already reported what's wrong with them.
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
        let kind = match self.keyword(word) {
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
        let found = SYMBOLS_FOR_KEYWORDS
            .iter()
            .find(|(written, _)| rest.starts_with(written.as_bytes()));
        if let Some(&(written, instead)) = found {
            let kind = SyntaxErrorKind::SymbolForKeyword {
                symbol: written,
                keyword: instead,
            };
            self.push_error(written.len(), kind);
            return;
        }
        let character = self
            .rest_text()
            .chars()
            .next()
            .unwrap_or(char::REPLACEMENT_CHARACTER);
        self.push_error(
            character.len_utf8(),
            SyntaxErrorKind::UnknownCharacter { character },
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
            self.line_ended |= kind == SyntaxKind::LineEnd;
            return;
        }
        if kind == SyntaxKind::TextStart {
            self.text_after_use = self.last_significant == Some(SyntaxKind::UseKw);
        }
        self.last_significant = Some(kind);
        self.line_ended = false;
    }

    /// Whether the next token comes right after `version`, on the same line, where a library's
    /// version goes.
    fn after_version(&self) -> bool {
        !self.line_ended && self.last_significant == Some(SyntaxKind::VersionKw)
    }

    /// Whether the next token comes right after `use` and a text, on the same line, where a
    /// version range goes.
    fn after_use_and_text(&self) -> bool {
        !self.line_ended
            && self.text_after_use
            && self.last_significant == Some(SyntaxKind::TextEnd)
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
    let length = run_length(inside, |byte| byte != b'\'' && !is_line_end(byte));
    if inside.get(length) == Some(&b'\'') {
        length.saturating_add(2)
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::string::ToString;
    use alloc::vec::Vec;

    use super::{Lexer, lex, lex_up_to};
    use crate::errors::SyntaxErrorKind;
    use crate::testing::{
        failures, owned, owned_tokens, script, shape, significant, tokens_after_version_line,
    };
    use crate::token::SyntaxKind as K;
    use crate::{LanguageVersion, MAX_SCRIPT_BYTES, Span};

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
            error.message(&source).to_string(),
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
            failures("x\u{feff}"),
            owned(&[("\u{feff}", "U+FEFF can only appear in text and comments")]),
            "a BOM later on"
        );
    }

    // GRAMMAR.md §2: spaces and tabs separate tokens, and `//` starts a comment to the line end.
    #[test]
    fn spaces_tabs_and_comments_are_trivia() {
        let source = "chartscript 1 \t// a comment\r\n";
        let lexed = lex(source).unwrap();
        let kinds: Vec<(K, &str)> = lexed
            .tokens
            .iter()
            .map(|token| (token.kind, token.span.text(source)))
            .collect();
        let expected = [
            (K::ChartscriptKw, "chartscript"),
            (K::Whitespace, " "),
            (K::LanguageVersion, "1"),
            (K::Whitespace, " \t"),
            (K::Comment, "// a comment"),
            (K::Newline, "\r\n"),
        ];
        assert_eq!(kinds, expected, "the comment stops before the CRLF");
    }

    // GRAMMAR.md §2 and §7: a CR on its own is an error, even in a comment, which it ends.
    #[test]
    fn a_lone_cr_is_an_error() {
        let message =
            "a line ends with LF or CRLF, not CR alone; save the script with other line ends";
        assert_eq!(failures("\rx"), owned(&[("\r", message)]), "in code");
        assert_eq!(
            failures("// a\rb"),
            owned(&[("\r", message)]),
            "in a comment"
        );
        assert_eq!(
            tokens_after_version_line("// a\rb").last(),
            Some(&(K::Ident, "b".to_owned())),
            "b is code"
        );
    }

    // GRAMMAR.md §2, "Names and keywords": a name is a letter, then letters, digits and `_`.
    #[test]
    fn names_and_keywords() {
        let expected = [
            (K::LetKw, "let"),
            (K::Ident, "fast_len2"),
            (K::Equals, "="),
            (K::Ident, "x"),
        ];
        assert_eq!(
            tokens_after_version_line("let fast_len2 = x"),
            owned_tokens(&expected),
            "a declaration"
        );
        assert_eq!(
            tokens_after_version_line("Let"),
            owned_tokens(&[(K::Ident, "Let")]),
            "keywords are lower case"
        );
    }

    // GRAMMAR.md §2: after `.`, any word is a name, keywords included.
    #[test]
    fn a_word_after_a_dot_is_a_name() {
        let expected = [
            (K::Ident, "lv"),
            (K::Dot, "."),
            (K::Ident, "select"),
            (K::OpenParen, "("),
            (K::Ident, "x"),
            (K::CloseParen, ")"),
            (K::Dot, "."),
            (K::Ident, "if"),
        ];
        assert_eq!(
            tokens_after_version_line("lv.select(x).if"),
            owned_tokens(&expected),
            "names after `.`, keywords included"
        );
        assert_eq!(
            tokens_after_version_line("x. if"),
            owned_tokens(&[(K::Ident, "x"), (K::Dot, "."), (K::Ident, "if")]),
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
            tokens_after_version_line("chartscript 2"),
            owned_tokens(&[(K::Ident, "chartscript"), (K::Number, "2")]),
            "a later line"
        );
    }

    // GRAMMAR.md §2, "Names and keywords": a name starts with a letter.
    #[test]
    fn a_name_cannot_start_with_an_underscore() {
        let message = "a name starts with a letter, not `_`";
        assert_eq!(
            failures("_1 + _x2"),
            owned(&[("_1", message), ("_x2", message)]),
            "names starting with `_`"
        );
    }

    // GRAMMAR.md §2, "Symbols".
    #[test]
    fn symbols() {
        let code = "( ) [ ] { } , : . = += -= *= /= == != < <= > >= + - * / ?? .. ..=";
        let tokens = tokens_after_version_line(code);
        for (kind, text) in &tokens {
            assert_eq!(kind.text(), Some(text.as_str()), "{text} has its own kind");
        }
        assert_eq!(tokens.len(), 27, "every symbol");
        assert_eq!(shape("a...b"), "a .. . b", "the longest symbol first");
    }

    // GRAMMAR.md §7: symbols from other languages name the keyword to write instead.
    #[test]
    fn symbols_from_other_languages() {
        let expected = [
            ("&&", "write `and` instead of `&&`"),
            ("||", "write `or` instead of `||`"),
            ("!", "write `not` instead of `!`"),
            ("&", "`&` can only appear in text and comments"),
            ("|", "`|` can only appear in text and comments"),
            ("?", "`?` can only appear in text and comments"),
        ];
        assert_eq!(
            failures("a && b || !c & d | e ? f"),
            owned(&expected),
            "each symbol"
        );
    }

    // GRAMMAR.md §2: names are ASCII, so other characters can only be in text and comments.
    #[test]
    fn unknown_characters() {
        let expected = [
            ("é", "`é` can only appear in text and comments"),
            ("@", "`@` can only appear in text and comments"),
            ("\u{a0}", "U+00A0 can only appear in text and comments"),
        ];
        assert_eq!(
            failures("prix_é @ \u{a0}"),
            owned(&expected),
            "non-ASCII and unknown characters"
        );
    }

    // GRAMMAR.md §2, "Text": text is in double quotes.
    #[test]
    fn single_quotes() {
        let message = "text goes in double quotes, as in `\"RSI\"`";
        assert_eq!(
            failures("x = 'RSI'"),
            owned(&[("'RSI'", message)]),
            "closed"
        );
        assert_eq!(
            failures("x = 'RSI\n"),
            owned(&[("'", message)]),
            "not closed"
        );
    }

    // GRAMMAR.md §2 and §7: `%` only follows a number.
    #[test]
    fn a_percent_sign_without_a_number() {
        let message = "`%` only makes fractions such as `25%`; write `x mod 2` for the remainder";
        assert_eq!(failures("x % 2"), owned(&[("%", message)]), "x % 2");
        assert_eq!(
            tokens_after_version_line("25%"),
            owned_tokens(&[(K::Percent, "25%")]),
            "25%"
        );
    }

    // ADR 0016, "The line": the version line's tokens, after comments and blank lines.
    #[test]
    fn the_version_line_tokens() {
        let tokens = significant("// top\n\nchartscript 7 x");
        let expected = [
            (K::ChartscriptKw, "chartscript"),
            (K::LanguageVersion, "7"),
            (K::Ident, "x"),
        ];
        assert_eq!(tokens, expected, "tokens");
    }

    // ADR 0016 and LANGUAGE.md §2: a version that isn't a whole number is an `Error` token, with
    // the version line's error and no other.
    #[test]
    fn a_version_that_is_not_a_whole_number_is_an_error_token() {
        let lexed = lex("Chartscript 2.0").unwrap();
        assert_eq!(lexed.tokens[2].kind, K::Error, "the version");
        assert_eq!(lexed.errors.len(), 1, "one error");
        assert!(
            matches!(lexed.errors[0].kind, SyntaxErrorKind::Version(_)),
            "a version error"
        );
        assert_eq!(lexed.version, None, "no version");
    }

    /// The kinds of the tokens of `code` after the line `version_line`, in a compiler that supports
    /// versions 1 and 2.
    fn kinds_up_to_2(version_line: &str, code: &str) -> Vec<K> {
        let source = alloc::format!("{version_line}\n{code}");
        let line_end = version_line.len();
        lex_up_to(&source, LanguageVersion::V2)
            .tokens
            .iter()
            .filter(|token| !token.kind.is_trivia())
            .filter(|token| usize::try_from(token.span.start).unwrap() > line_end)
            .map(|token| token.kind)
            .collect()
    }

    // ADR 0016, "What a version promises": a word is a keyword only in the versions that reserve
    // it, in a text's interpolation too, where the lexer closes brackets (GRAMMAR.md §7) as well.
    #[test]
    fn words_are_read_by_the_version_the_line_names() {
        let both = "new_in_two gone_in_two";
        assert_eq!(
            kinds_up_to_2("chartscript 1", both),
            [K::Ident, K::ModKw],
            "1"
        );
        assert_eq!(
            kinds_up_to_2("chartscript 2", both),
            [K::LetKw, K::Ident],
            "2"
        );
        let in_text = "\"{new_in_two}\"";
        assert_eq!(
            kinds_up_to_2("chartscript 1", in_text)[2],
            K::Ident,
            "in text in 1"
        );
        assert_eq!(
            kinds_up_to_2("chartscript 2", in_text)[2],
            K::LetKw,
            "in text in 2"
        );
        let open_bracket = "(\nnew_in_two";
        assert_eq!(
            kinds_up_to_2("chartscript 1", open_bracket),
            [K::OpenParen, K::Ident, K::CloseParen],
            "a name goes on inside the bracket"
        );
        assert_eq!(
            kinds_up_to_2("chartscript 2", open_bracket),
            [K::OpenParen, K::CloseParen, K::Newline, K::LetKw],
            "a statement's first word closes it"
        );
    }

    // LANGUAGE.md §2: a script whose version line is wrong is read by the version the line's fix
    // writes, so fixing the line gives no new errors, and one without the line by the newest.
    #[test]
    fn a_wrong_version_line_still_gives_the_rules() {
        let (one, two) = (LanguageVersion::V1, LanguageVersion::V2);
        let cases = [
            ("chartscript 1", Some(one), one),
            ("chartscript 2", Some(two), two),
            ("Chartscript 1", None, one),
            ("chartscript 1.0", None, one),
            ("chartscript 01", None, one),
            ("chartscript 1 indicator \"x\"", None, one),
            ("chartscript 2.0", None, two),
            ("chartscript v1", None, two),
            ("chartscript", None, two),
            ("indicator \"x\"", None, two),
        ];
        for (line, version, rules_version) in cases {
            let source = alloc::format!("{line}\nnew_in_two");
            let lexed = lex_up_to(&source, two);
            assert_eq!(
                (lexed.version, lexed.rules_version),
                (version, rules_version),
                "{line:?}"
            );
            let word = if rules_version == one {
                K::Ident
            } else {
                K::LetKw
            };
            assert_eq!(lexed.tokens.last().unwrap().kind, word, "after {line:?}");
        }
    }

    // GRAMMAR.md §2: after `.` every word is a name, so what a library exports stays callable
    // from a version that made its name a keyword.
    #[test]
    fn a_later_keyword_is_a_name_after_a_dot() {
        assert_eq!(
            kinds_up_to_2("chartscript 2", "lv.new_in_two"),
            [K::Ident, K::Dot, K::Ident]
        );
    }

    // ADR 0016: a script without the line gets an error at its first token, and no version.
    #[test]
    fn a_missing_version_line() {
        let source = "indicator \"x\"";
        let missing = lex(source).unwrap();
        assert_eq!(
            missing.errors[0].span.text(source),
            "indicator",
            "points at the first token"
        );
        assert_eq!(missing.version, None, "no version");
        let found = lex("chartscript 1").unwrap();
        assert_eq!(found.version, Some(LanguageVersion::V1), "version 1");
        assert_eq!(lex("chartscript 9").unwrap().version, None, "too new");
    }

    // ADR 0015: errors come in the order of the source, whichever step found them.
    #[test]
    fn errors_are_in_source_order() {
        let lexed = lex("chartscript 1\nf(a @ \n let x = 1").unwrap();
        let starts: Vec<u32> = lexed.errors.iter().map(|error| error.span.start).collect();
        assert_eq!(starts, [15, 18], "the `(` before the `@`");
    }

    // ADR 0015, "Limits": if reading ever stopped moving, the rest would be one `Error` token
    // with an error asking for a bug report, so the lexer can't loop forever.
    #[test]
    fn stopping_puts_the_rest_in_one_error_token() {
        let source = script("x y z");
        let mut lexer = Lexer::new(&source);
        lexer.pos = source.len().saturating_sub(3);
        lexer.stop();
        assert_eq!(lexer.pos, source.len(), "at the end");
        let token = lexer.tokens.last().unwrap();
        assert_eq!(
            (token.kind, token.span.text(&source)),
            (K::Error, "y z"),
            "the rest"
        );
        let error = lexer.errors.last().unwrap();
        assert_eq!(error.span, token.span, "the error points at the token");
        assert_eq!(error.kind, SyntaxErrorKind::Internal, "an internal error");
    }

    // ADR 0015, "Limits": the guard stops only a step that took no bytes.
    #[test]
    fn reading_stops_only_without_progress() {
        let source = script("x");
        let mut lexer = Lexer::new(&source);
        lexer.lex_to_end();
        assert!(
            lexer
                .errors
                .iter()
                .all(|error| error.kind != SyntaxErrorKind::Internal),
            "no internal error: {:?}",
            lexer.errors
        );
        assert_eq!(lexer.pos, source.len(), "read to the end");
    }
}
