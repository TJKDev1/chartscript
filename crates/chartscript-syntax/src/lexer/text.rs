//! Text and its interpolations (GRAMMAR.md §2, "Text").
//!
//! `"RSI {r:1}"` is `TextStart`, `TextChunk` (`RSI `), `InterpolationOpen`, the expression's own
//! tokens (`r`), `InterpolationFormat` (`:1`), `InterpolationClose` and `TextEnd` (ADR 0015).

use super::Lexer;
use super::literals::is_digits;
use crate::bytes::{is_line_end, run_length};
use crate::errors::{SyntaxError, SyntaxErrorKind};
use crate::span::Span;
use crate::token::SyntaxKind;
use crate::work::count_steps;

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
            count_steps(1);
            let before = self.pos;
            match self.rest() {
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
                [b'\\', ..] => match self.escape_length() {
                    Ok(length) => self.pos = self.pos.saturating_add(length),
                    Err((length, error)) => {
                        self.end_chunk(chunk_start);
                        self.push_error(length, error);
                        chunk_start = self.pos;
                    }
                },
                [b'{', ..] => {
                    self.end_chunk(chunk_start);
                    self.lex_interpolation();
                    chunk_start = self.pos;
                }
                [b'}', ..] => {
                    self.end_chunk(chunk_start);
                    self.push_error(1, SyntaxErrorKind::LoneBraceInText);
                    chunk_start = self.pos;
                }
                [b'\r', ..] => {
                    self.end_chunk(chunk_start);
                    self.push_error(1, SyntaxErrorKind::LoneCarriageReturn);
                    chunk_start = self.pos;
                }
                // Every byte that ends a chunk is ASCII, so a chunk always ends between characters.
                [_, ..] => self.pos = self.pos.saturating_add(1),
            }
            // As in `lex_to_end`: a step that took no bytes would be a bug, and would loop.
            if self.pos == before {
                self.end_chunk(chunk_start);
                self.stop();
                return;
            }
        }
    }

    /// Adds the chunk of text from `start` to `pos`, if it isn't empty.
    fn end_chunk(&mut self, start: usize) {
        if self.pos > start {
            self.emit(SyntaxKind::TextChunk, start, self.pos);
        }
    }

    /// The length of the escape at `pos`, or the length and error of one that isn't valid.
    fn escape_length(&self) -> Result<usize, (usize, SyntaxErrorKind)> {
        let rest = self.rest_text();
        match rest.as_bytes() {
            [_, b'"' | b'\\' | b'n' | b't', ..] => Ok(2),
            [_, b'u', ..] => unicode_escape_length(rest.as_bytes()),
            [] | [_] | [_, b'\n' | b'\r', ..] => {
                Err((1, SyntaxErrorKind::UnknownEscape { character: None }))
            }
            [_, ..] => {
                let escaped = rest.get(1..).and_then(|after| after.chars().next());
                let length = escaped.map_or(0, char::len_utf8).saturating_add(1);
                Err((
                    length,
                    SyntaxErrorKind::UnknownEscape { character: escaped },
                ))
            }
        }
    }

    /// Reads an interpolation, `{expr}` or `{expr:digits}`, at a `{`. The lexer takes everything
    /// up to the next `}`, which can't contain `"`, `{` or a line end. If another of those comes
    /// first, the `{` is an error instead.
    fn lex_interpolation(&mut self) {
        let rest = self.rest();
        let inside = rest.get(1..).unwrap_or_default();
        let length = run_length(inside, |byte| {
            !matches!(byte, b'}' | b'"' | b'{') && !is_line_end(byte)
        })
        .saturating_add(1);
        if rest.get(length) != Some(&b'}') {
            self.push_error(1, SyntaxErrorKind::InterpolationNotClosed);
            return;
        }
        let expression = rest.get(1..length).unwrap_or_default();
        let close = self.pos.saturating_add(length);
        self.push(SyntaxKind::InterpolationOpen, 1);
        let format_colon = format_start(expression).map(|colon| self.pos.saturating_add(colon));
        // Read the expression up to its format or the `}`, then go back to reading text. The
        // expression can't hold a `"`, so this never reads a text inside a text.
        let text_end = core::mem::replace(&mut self.end, format_colon.unwrap_or(close));
        self.lex_to_end();
        self.end = text_end;
        if format_colon.is_some() {
            self.lex_format(close.saturating_sub(self.pos));
        }
        self.push(SyntaxKind::InterpolationClose, 1);
    }

    /// Reads the `:` and digits of length `length` that set an interpolation's decimals.
    fn lex_format(&mut self, length: usize) {
        let digits = self.rest_text().get(1..length).unwrap_or("");
        if !is_digits(digits) {
            self.push_error(length, SyntaxErrorKind::MisplacedUnderscore);
            return;
        }
        if digits_value(digits) > MAX_DECIMALS {
            self.push_error(length, SyntaxErrorKind::TooManyDecimals);
        } else {
            self.push(SyntaxKind::InterpolationFormat, length);
        }
    }
}

/// The number that `digits` writes, which can have `_` between them. One too large is `u32::MAX`.
pub(crate) fn digits_value(digits: &str) -> u32 {
    count_steps(digits.len());
    digits
        .chars()
        .filter_map(|digit| digit.to_digit(10))
        .fold(0, |value, digit| {
            value.saturating_mul(10).saturating_add(digit)
        })
}

/// Where an interpolation's format starts: the `:` of a `:` and digits that end it, outside any
/// parentheses. In `{f(a: 1):2}` that's the second `:`.
fn format_start(expression: &[u8]) -> Option<usize> {
    count_steps(expression.len());
    let digits = expression
        .iter()
        .rev()
        .take_while(|byte| byte.is_ascii_digit() || **byte == b'_')
        .count();
    let digits_start = expression.len().saturating_sub(digits);
    let colon = digits_start.checked_sub(1)?;
    let depth = expression
        .get(..colon)
        .unwrap_or_default()
        .iter()
        .fold(0_usize, |depth, byte| match byte {
            b'(' => depth.saturating_add(1),
            b')' => depth.saturating_sub(1),
            _ => depth,
        });
    let is_format = expression.get(colon) == Some(&b':')
        && expression.get(digits_start).is_some_and(u8::is_ascii_digit)
        && depth == 0;
    is_format.then_some(colon)
}

/// The length of a `\u{…}` escape at the start of `rest`, or its length and error if it isn't a
/// character's code in hex braces. A broken one runs to its `}`, if one comes before anything
/// that ends a chunk, so the rest of it isn't read as text.
fn unicode_escape_length(rest: &[u8]) -> Result<usize, (usize, SyntaxErrorKind)> {
    let error = |length| Err((length, SyntaxErrorKind::BadUnicodeEscape));
    if rest.get(2) != Some(&b'{') {
        return error(2);
    }
    let after_brace = rest.get(3..).unwrap_or_default();
    let code_length = run_length(after_brace, |byte| {
        !matches!(byte, b'}' | b'"' | b'{' | b'\\') && !is_line_end(byte)
    });
    let code = after_brace.get(..code_length).unwrap_or_default();
    let close = code_length.saturating_add(3);
    if rest.get(close) != Some(&b'}') {
        return error(close);
    }
    let value = code.iter().try_fold(0_u32, |value, byte| {
        let digit = char::from(*byte).to_digit(16)?;
        Some(value.saturating_mul(16).saturating_add(digit))
    });
    let length = close.saturating_add(1);
    if !code.is_empty() && value.and_then(char::from_u32).is_some() {
        Ok(length)
    } else {
        error(length)
    }
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::string::String;
    use alloc::vec::Vec;

    use crate::testing::{failures, owned, owned_tokens, shape, tokens_after_version_line};
    use crate::token::SyntaxKind as K;

    fn expect(code: &str, wanted: &[(K, &str)]) {
        assert_eq!(
            tokens_after_version_line(code),
            owned_tokens(wanted),
            "{code}"
        );
    }

    fn failure(code: &str, wrong: &str, message: &str) {
        assert_eq!(failures(code), owned(&[(wrong, message)]), "{code}");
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
        assert_eq!(
            shape("\"{f(a: 1):2}\""),
            "\" { f ( a : 1 ) :2 } \"",
            "the second `:` starts the format"
        );
        assert_eq!(
            shape("\"{f(a:2)}\""),
            "\" { f ( a : 2 ) } \"",
            "inside parentheses"
        );
        assert_eq!(
            shape("\"{f(a:2}\""),
            "\" { f ( a : 2 <)> } \"",
            "inside a parenthesis that isn't closed"
        );
        assert_eq!(shape("\"{a:b}\""), "\" { a : b } \"", "not digits");
        assert_eq!(
            tokens_after_version_line("\"{x1}\"")[2],
            (K::Ident, "x1".to_owned()),
            "digits without a `:`"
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

    // GRAMMAR.md §2: the format is `:` and digits right before the `}`, with no spaces.
    #[test]
    fn the_format_has_no_spaces() {
        assert_eq!(
            shape("\"{close :2}\""),
            "\" { close :2 } \"",
            "a space before `:`"
        );
        assert_eq!(
            shape("\"{close : 2}\""),
            "\" { close : 2 } \"",
            "a space after `:`"
        );
        assert_eq!(
            shape("\"{close:2 }\""),
            "\" { close : 2 } \"",
            "a space before `}}`"
        );
    }

    // GRAMMAR.md §2: at most 20 decimals.
    #[test]
    fn at_most_20_decimals() {
        assert_eq!(failures("\"{close:20}\""), [], "20 decimals");
        let message = "a number prints with at most 20 decimals";
        failure("\"{close:21}\"", ":21", message);
        failure("\"{close:99999999999}\"", ":99999999999", message);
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
        assert_eq!(
            shape("x = \"abc\ny"),
            "x = \" abc <\"> ; y",
            "an empty TextEnd, and the next line is code"
        );
    }

    // GRAMMAR.md §2 and §7: a lone `}` in text suggests `}}`.
    #[test]
    fn a_lone_closing_brace() {
        failure(
            "\"a } b\"",
            "}",
            "this `}` has no `{` to close; write `}}` for a brace in text",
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

    // GRAMMAR.md §2 and §7: an interpolation's `}` comes before any `"`, `{` or line end.
    #[test]
    fn an_interpolation_that_is_never_closed() {
        let message =
            "this `{` is never closed; add `}` after the expression, or write `{{` for a brace";
        failure("\"{close\"", "{", message);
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
        failure(
            "\"a \\\t\"",
            "\\\t",
            r"`\` and U+0009 aren't an escape; write `\\` for a backslash",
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
        assert_eq!(
            failures(r#""\u{10FFFF}\u{0}""#),
            [],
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
        assert_eq!(
            shape("\"{a // b}\""),
            "\" { a } \"",
            "a comment stops at the `}}`"
        );
        let quote: Vec<(K, String)> = tokens_after_version_line("\"{'a}\"");
        assert_eq!(
            quote[2],
            (K::Error, "'".to_owned()),
            "a `'` stops at the `}}`"
        );
    }
}
