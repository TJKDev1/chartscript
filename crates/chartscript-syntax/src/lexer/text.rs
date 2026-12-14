//! Text and its interpolations (GRAMMAR.md §2, "Text").
//!
//! `"RSI {r:1}"` is `TextStart`, `TextChunk` (`RSI `), `InterpolationOpen`, the expression's own
//! tokens (`r`), `InterpolationFormat` (`:1`), `InterpolationClose` and `TextEnd` (ADR 0015).

use alloc::format;
use alloc::string::String;

use super::Lexer;
use super::literals::is_digits;
use crate::errors::{SyntaxError, SyntaxErrorKind};
use crate::span::Span;
use crate::token::SyntaxKind;

/// The most decimals an interpolation may ask for (ADR 0013).
const MAX_DECIMALS: u32 = 20;

impl Lexer<'_> {
    /// Reads a text from its opening `"`. A text with no closing `"` before the line ends gets an
    /// empty `TextEnd` there, as a bracket left open gets an empty closing one, so the parser
    /// always sees a whole text.
    pub(super) fn lex_text(&mut self) {
        let open = self.pos;
        self.push(SyntaxKind::TextStart, 1);
        let mut chunk_start = self.pos;
        loop {
            let rest = self.rest();
            match rest {
                [] | [b'\n', ..] | [b'\r', b'\n', ..] => {
                    self.end_chunk(chunk_start);
                    self.emit(SyntaxKind::TextEnd, self.pos, self.pos);
                    self.errors.push(SyntaxError {
                        span: Span::from_offsets(open, open.saturating_add(1)),
                        kind: SyntaxErrorKind::TextNotClosed,
                    });
                    return;
                }
                [b'"', ..] => {
                    self.end_chunk(chunk_start);
                    self.push(SyntaxKind::TextEnd, 1);
                    return;
                }
                [b'{', b'{', ..] | [b'}', b'}', ..] => self.pos = self.pos.saturating_add(2),
                [b'\\', ..] => match self.escape() {
                    Ok(length) => self.pos = self.pos.saturating_add(length),
                    Err((length, error)) => {
                        self.end_chunk(chunk_start);
                        self.push_error(length, error);
                        chunk_start = self.pos;
                    }
                },
                [b'{' | b'}' | b'\r', ..] => {
                    self.end_chunk(chunk_start);
                    self.lex_brace_or_cr();
                    chunk_start = self.pos;
                }
                // Every byte that ends a chunk is ASCII, so a chunk always ends between characters.
                [_, ..] => self.pos = self.pos.saturating_add(1),
            }
        }
    }

    /// Adds the chunk of text from `start` to `pos`, if it isn't empty.
    fn end_chunk(&mut self, start: usize) {
        if self.pos > start {
            self.emit(SyntaxKind::TextChunk, start, self.pos);
        }
    }

    /// Reads an interpolation at a `{`, or the error for a lone `}` or a CR on its own in text.
    fn lex_brace_or_cr(&mut self) {
        match self.rest() {
            [b'{', ..] => self.lex_interpolation(),
            [b'}', ..] => self.push_error(1, SyntaxErrorKind::LoneBraceInText),
            _ => self.push_error(1, SyntaxErrorKind::LoneCarriageReturn),
        }
    }

    /// The length of the escape at `pos`, or the length and error of one that isn't valid.
    fn escape(&self) -> Result<usize, (usize, SyntaxErrorKind)> {
        let rest = self.rest_text();
        match rest.as_bytes() {
            [_, b'"' | b'\\' | b'n' | b't', ..] => Ok(2),
            [_, b'u', ..] => unicode_escape(rest.as_bytes()),
            [] | [_] | [_, b'\n' | b'\r', ..] => Err((
                1,
                SyntaxErrorKind::UnknownEscape {
                    escape: String::from("\\"),
                },
            )),
            [_, ..] => {
                let escaped = rest
                    .get(1..)
                    .and_then(|after| after.chars().next())
                    .unwrap_or('\\');
                let escape = format!("\\{escaped}");
                Err((escape.len(), SyntaxErrorKind::UnknownEscape { escape }))
            }
        }
    }

    /// Reads an interpolation, `{expr}` or `{expr:digits}`, at a `{`. The lexer takes everything
    /// up to the next `}`, which can't contain `"`, `{` or a line end. If another of those comes
    /// first, the `{` is an error instead.
    fn lex_interpolation(&mut self) {
        let rest = self.rest();
        let length = rest
            .iter()
            .skip(1)
            .position(|byte| matches!(byte, b'}' | b'"' | b'{' | b'\n' | b'\r'))
            .map_or(rest.len(), |inside| inside.saturating_add(1));
        if rest.get(length) != Some(&b'}') {
            self.push_error(1, SyntaxErrorKind::InterpolationNotClosed);
            return;
        }
        let inside = rest.get(1..length).unwrap_or_default();
        let close = self.pos.saturating_add(length);
        self.push(SyntaxKind::InterpolationOpen, 1);
        let format = format_start(inside).map(|colon| self.pos.saturating_add(colon));
        // Read the expression up to its format or the `}`, then go back to reading text. The
        // expression can't hold a `"`, so this never reads a text inside a text.
        let text_end = core::mem::replace(&mut self.end, format.unwrap_or(close));
        while self.pos < self.end {
            self.lex_token();
        }
        self.end = text_end;
        if format.is_some() {
            self.lex_format(close.saturating_sub(self.pos));
        }
        self.push(SyntaxKind::InterpolationClose, 1);
    }

    /// Reads the `:` and digits of length `length` that set an interpolation's decimals.
    fn lex_format(&mut self, length: usize) {
        let digits = self.rest_text().get(1..length).unwrap_or("");
        let decimals = digits
            .chars()
            .filter_map(|digit| digit.to_digit(10))
            .fold(0_u32, |value, digit| {
                value.saturating_mul(10).saturating_add(digit)
            });
        if !is_digits(digits) {
            self.push_error(length, SyntaxErrorKind::MisplacedUnderscore);
        } else if decimals > MAX_DECIMALS {
            self.push_error(length, SyntaxErrorKind::TooManyDecimals);
        } else {
            self.push(SyntaxKind::InterpolationFormat, length);
        }
    }
}

/// Where an interpolation's format starts: the `:` of a `:` and digits that end it, outside any
/// parentheses. In `{f(a: 1):2}` that's the second `:`.
fn format_start(inside: &[u8]) -> Option<usize> {
    let digits = inside
        .iter()
        .rev()
        .take_while(|byte| byte.is_ascii_digit() || **byte == b'_')
        .count();
    let digits_start = inside.len().saturating_sub(digits);
    let colon = digits_start.checked_sub(1)?;
    let depth = inside
        .get(..colon)
        .unwrap_or_default()
        .iter()
        .fold(0_usize, |depth, byte| match byte {
            b'(' => depth.saturating_add(1),
            b')' => depth.saturating_sub(1),
            _ => depth,
        });
    let is_format = inside.get(colon) == Some(&b':')
        && inside.get(digits_start).is_some_and(u8::is_ascii_digit)
        && depth == 0;
    is_format.then_some(colon)
}

/// The length of a `\u{…}` escape at the start of `rest`, or its length and error if it isn't a
/// character's code in hex braces. A broken one runs to its `}`, if one comes before anything
/// that ends a chunk, so the rest of it isn't read as text.
fn unicode_escape(rest: &[u8]) -> Result<usize, (usize, SyntaxErrorKind)> {
    let error = |length| Err((length, SyntaxErrorKind::BadUnicodeEscape));
    if rest.get(2) != Some(&b'{') {
        return error(2);
    }
    let after_brace = rest.get(3..).unwrap_or_default();
    let inside = after_brace
        .get(
            ..after_brace
                .iter()
                .take_while(|byte| !matches!(byte, b'}' | b'"' | b'{' | b'\\' | b'\n' | b'\r'))
                .count(),
        )
        .unwrap_or_default();
    let close = inside.len().saturating_add(3);
    if rest.get(close) != Some(&b'}') {
        return error(close);
    }
    let code = inside.iter().try_fold(0_u32, |code, byte| {
        let digit = char::from(*byte).to_digit(16)?;
        Some(code.saturating_mul(16).saturating_add(digit))
    });
    let length = close.saturating_add(1);
    if !inside.is_empty() && code.and_then(char::from_u32).is_some() {
        Ok(length)
    } else {
        error(length)
    }
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    use crate::testing::{errors, significant};
    use crate::token::SyntaxKind as K;

    fn tokens(code: &str) -> Vec<(K, String)> {
        let source = alloc::format!("chartscript 1\n{code}");
        significant(&source)[3..]
            .iter()
            .map(|(kind, text)| (*kind, text.to_string()))
            .collect()
    }

    fn expect(code: &str, wanted: &[(K, &str)]) {
        let expected: Vec<(K, String)> = wanted
            .iter()
            .map(|(kind, text)| (*kind, text.to_string()))
            .collect();
        assert_eq!(tokens(code), expected, "{code}");
    }

    fn failures(code: &str) -> Vec<(String, String)> {
        let source = alloc::format!("chartscript 1\n{code}");
        errors(&source)
            .into_iter()
            .map(|(text, message)| (text.to_owned(), message))
            .collect()
    }

    fn failure(code: &str, wrong: &str, message: &str) {
        assert_eq!(
            failures(code),
            [(wrong.to_owned(), message.to_owned())],
            "{code}"
        );
    }

    // ADR 0015: text is several tokens, so the language server can complete names inside `{…}`.
    #[test]
    fn text_with_an_interpolation() {
        expect(
            "\"RSI {r:1}\"",
            &[
                (K::TextStart, "\""),
                (K::TextChunk, "RSI "),
                (K::InterpolationOpen, "{"),
                (K::Ident, "r"),
                (K::InterpolationFormat, ":1"),
                (K::InterpolationClose, "}"),
                (K::TextEnd, "\""),
            ],
        );
        expect("\"\"", &[(K::TextStart, "\""), (K::TextEnd, "\"")]);
    }

    // GRAMMAR.md §2, "Text": escapes, `{{` and `}}` stay inside the chunk, and any character but
    // a line end may appear.
    #[test]
    fn escapes_and_doubled_braces_stay_in_the_chunk() {
        let chunk = r#"a \" \\ \n \t \u{1F600} \u{0041} {{ }} é 😀 // not a comment"#;
        let code = alloc::format!("\"{chunk}\"");
        expect(
            &code,
            &[
                (K::TextStart, "\""),
                (K::TextChunk, chunk),
                (K::TextEnd, "\""),
            ],
        );
    }

    // GRAMMAR.md §2: `{f(a: 1):2}` is `f(a: 1)` with two decimals, because the format is outside
    // any parentheses.
    #[test]
    fn the_format_is_outside_parentheses() {
        let found = tokens("\"{f(a: 1):2}\"");
        let kinds: Vec<K> = found.iter().map(|(kind, _)| *kind).collect();
        assert!(
            kinds.contains(&K::Colon),
            "the named argument's `:` is a token: {found:?}"
        );
        assert_eq!(
            found[found.len() - 3],
            (K::InterpolationFormat, ":2".to_owned()),
            "the format"
        );
        let inner = tokens("\"{f(a:2)}\"");
        assert!(
            !inner
                .iter()
                .any(|(kind, _)| *kind == K::InterpolationFormat),
            "inside parentheses: {inner:?}"
        );
        let names = tokens("\"{a:b}\"");
        assert!(
            !names
                .iter()
                .any(|(kind, _)| *kind == K::InterpolationFormat),
            "not digits: {names:?}"
        );
        expect(
            "\"{close:1_0}\"",
            &[
                (K::TextStart, "\""),
                (K::InterpolationOpen, "{"),
                (K::Ident, "close"),
                (K::InterpolationFormat, ":1_0"),
                (K::InterpolationClose, "}"),
                (K::TextEnd, "\""),
            ],
        );
    }

    // GRAMMAR.md §2: at most 20 decimals.
    #[test]
    fn at_most_20_decimals() {
        assert!(failures("\"{close:20}\"").is_empty(), "20 decimals");
        failure(
            "\"{close:21}\"",
            ":21",
            "a number prints with at most 20 decimals",
        );
        failure(
            "\"{close:99999999999}\"",
            ":99999999999",
            "a number prints with at most 20 decimals",
        );
        failure(
            "\"{close:1_}\"",
            ":1_",
            "a `_` in a number goes between two digits, as in `10_000`",
        );
    }

    // GRAMMAR.md §2: text can't span lines.
    #[test]
    fn text_is_closed_on_its_line() {
        let message = "this text is never closed; add `\"` before the line ends";
        failure("x = \"abc\ny = 1", "\"", message);
        failure("x = \"abc\r\ny = 1", "\"", message);
        failure("x = \"abc", "\"", message);
        let found = tokens("x = \"abc\ny");
        assert_eq!(
            found[4],
            (K::TextEnd, String::new()),
            "an empty TextEnd: {found:?}"
        );
        assert_eq!(
            found[6],
            (K::Ident, "y".to_owned()),
            "the next line is code: {found:?}"
        );
    }

    // GRAMMAR.md §2: a lone `}` in text suggests `}}`.
    #[test]
    fn a_lone_closing_brace() {
        failure(
            "\"a } b\"",
            "}",
            "this `}` closes nothing; write `}}` for a brace in text",
        );
        expect(
            "\"a } b\"",
            &[
                (K::TextStart, "\""),
                (K::TextChunk, "a "),
                (K::Error, "}"),
                (K::TextChunk, " b"),
                (K::TextEnd, "\""),
            ],
        );
    }

    // GRAMMAR.md §2: an interpolation's `}` comes before any `"`, `{` or line end.
    #[test]
    fn an_interpolation_that_is_never_closed() {
        let message = "this `{` is never closed; close it with `}`, or write `{{` for a brace";
        failure("\"a { b\"", "{", message);
        failure("\"a {b {c}\"", "{", message);
        let found = failures("\"a {b\nc");
        assert_eq!(
            found[1],
            ("{".to_owned(), message.to_owned()),
            "a line end first"
        );
    }

    // GRAMMAR.md §2: the escapes are `\"`, `\\`, `\n`, `\t` and `\u{…}`.
    #[test]
    fn unknown_escapes() {
        failure(
            r#""a \q""#,
            r"\q",
            r"`\q` isn't an escape; write `\\` for a backslash",
        );
        failure(
            r#""a \é""#,
            r"\é",
            r"`\é` isn't an escape; write `\\` for a backslash",
        );
        let found = failures("\"a \\\nb");
        assert_eq!(found.len(), 2, "the escape, and the text that isn't closed");
        assert_eq!(
            found[1],
            (
                "\\".to_owned(),
                r"`\` isn't an escape; write `\\` for a backslash".to_owned()
            ),
            "at a line end"
        );
        let at_end = failures("\"a \\");
        assert_eq!(at_end[1].0, "\\", "at the end of the script");
    }

    // GRAMMAR.md §2: `\u{…}` holds a character's code in hex.
    #[test]
    fn unicode_escapes() {
        let message = r"a `\u` escape holds a character's code in hex, as in `\u{1F600}`";
        for (code, wrong) in [
            (r"\u", r"\u"),
            (r"\u{}", r"\u{}"),
            (r"\u{zz}", r"\u{zz}"),
            (r"\u{1 }", r"\u{1 }"),
            (r"\u{12", r"\u{12"),
            (r"\u{D800}", r"\u{D800}"),
            (r"\u{110000}", r"\u{110000}"),
            (r"\u{FFFFFFFFFFFF}", r"\u{FFFFFFFFFFFF}"),
        ] {
            failure(&alloc::format!("\"{code}\""), wrong, message);
        }
        assert!(
            failures(r#""\u{10FFFF}\u{0}""#).is_empty(),
            "the largest and the smallest"
        );
    }

    // GRAMMAR.md §2 and §7: a CR on its own is an error in text too.
    #[test]
    fn a_lone_cr_in_text() {
        failure(
            "\"a\rb\"",
            "\r",
            "a line ends with LF or CRLF, not CR alone; save the script with other line ends",
        );
    }

    // GRAMMAR.md §2: the expression in an interpolation is read like any other.
    #[test]
    fn interpolations_hold_expressions() {
        expect(
            "\"{a + b[1]}\"",
            &[
                (K::TextStart, "\""),
                (K::InterpolationOpen, "{"),
                (K::Ident, "a"),
                (K::Plus, "+"),
                (K::Ident, "b"),
                (K::OpenBracket, "["),
                (K::Number, "1"),
                (K::CloseBracket, "]"),
                (K::InterpolationClose, "}"),
                (K::TextEnd, "\""),
            ],
        );
        let comment = tokens("\"{a // b}\"");
        assert_eq!(
            comment[3],
            (K::InterpolationClose, "}".to_owned()),
            "a comment stops at the `}}`"
        );
        let quote = tokens("\"{'a}\"");
        assert_eq!(
            quote[2],
            (K::Error, "'".to_owned()),
            "a `'` stops at the `}}`"
        );
    }
}
