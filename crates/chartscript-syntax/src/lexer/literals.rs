//! Numbers, unit literals, colours and library versions (GRAMMAR.md §2).

use alloc::format;
use alloc::string::String;

use chartscript_maths::{LiteralError, read_literal};

use super::Lexer;
use crate::bytes::{is_word, run_length};
use crate::errors::SyntaxErrorKind;
use crate::token::SyntaxKind;
use crate::work::count_steps;

impl Lexer<'_> {
    /// Reads a token that starts with a digit: a library's version after `version`, a version
    /// range after `use` and a text, each on the same line, and a number with its unit anywhere
    /// else.
    pub(super) fn lex_number(&mut self) {
        if self.after_version() {
            self.lex_version(
                SyntaxKind::Version,
                is_library_version,
                SyntaxErrorKind::BadLibraryVersion,
            );
        } else if self.after_use_and_text() {
            self.lex_version(
                SyntaxKind::VersionRange,
                is_version_range,
                SyntaxErrorKind::BadVersionRange,
            );
        } else {
            let number = NumberLiteral::read(self.rest_text());
            match number.kind() {
                Ok(kind) => self.push(kind, number.text.len()),
                Err(SyntaxErrorKind::UnknownUnit { unit }) => {
                    self.push_error(number.text.len(), self.unknown_unit(unit));
                }
                Err(error) => self.push_error(number.text.len(), error),
            }
        }
    }

    /// The error for letters after a number that aren't a unit. A keyword with no space before it,
    /// as in `5mod 2`, gets a message of its own.
    fn unknown_unit(&self, unit: String) -> SyntaxErrorKind {
        let letters =
            unit.trim_end_matches(|character: char| character.is_ascii_digit() || character == '_');
        match self.keyword(letters) {
            Some(keyword) => SyntaxErrorKind::SpaceBeforeKeyword { keyword },
            None => SyntaxErrorKind::UnknownUnit { unit },
        }
    }

    /// Reads a version of `kind` as the run of letters, digits, `_` and `.` at `pos`.
    fn lex_version(
        &mut self,
        kind: SyntaxKind,
        is_valid: fn(&str) -> bool,
        error: SyntaxErrorKind,
    ) {
        let length = run_length(self.rest(), |byte| is_word(byte) || byte == b'.');
        if self.rest_text().get(..length).is_some_and(is_valid) {
            self.push(kind, length);
        } else {
            self.push_error(length, error);
        }
    }

    /// Reads `#` and the letters, digits and `_` after it, which must be 6 or 8 hex digits.
    pub(super) fn lex_color(&mut self) {
        let after_hash = self.rest_text().get(1..).unwrap_or("");
        let digits = after_hash
            .get(..run_length(after_hash.as_bytes(), is_word))
            .unwrap_or("");
        let length = digits.len().saturating_add(1);
        if matches!(digits.len(), 6 | 8) && digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            self.push(SyntaxKind::Color, length);
        } else {
            self.push_error(length, SyntaxErrorKind::BadColor);
        }
    }
}

/// The value of a `Number`, `Percent` or `Risk` token's text, as the lexer reads it: the 64-bit
/// float nearest the number, rounded once, and for a percent the one nearest a hundredth of it
/// (GRAMMAR.md §2). `None` for any other text.
pub(crate) fn number_value(text: &str) -> Option<f64> {
    if !text.starts_with(|first: char| first.is_ascii_digit()) {
        return None;
    }
    let number = NumberLiteral::read(text);
    if number.text.len() != text.len() {
        return None;
    }
    matches!(number.unit, "" | "%" | "R")
        .then(|| number.value().ok())
        .flatten()
}

/// A number and what follows it directly, as GRAMMAR.md §2 reads them: the number, then a `%`
/// or every letter, digit and `_` after it.
#[derive(Clone, Copy, Debug)]
struct NumberLiteral<'a> {
    /// The whole literal: the number and its unit.
    text: &'a str,
    /// The number without its unit.
    number: &'a str,
    /// The digits before the `.`, with any `_`.
    whole: &'a str,
    /// The digits after the `.`, if there is one.
    fraction: Option<&'a str>,
    /// The exponent's sign, `-` or `+`, if it has one, and its digits.
    exponent: Option<(Option<char>, &'a str)>,
    /// `%`, or the letters, digits and `_` after the number.
    unit: &'a str,
}

impl<'a> NumberLiteral<'a> {
    /// Reads the literal at the start of `rest`, which starts with a digit. The `_`s in its digits
    /// aren't checked yet.
    fn read(rest: &'a str) -> Self {
        let bytes = rest.as_bytes();
        let whole_end = digits_end(bytes, 0);
        let mut end = whole_end;
        let mut fraction = None;
        if bytes.get(end) == Some(&b'.') && starts_with_digit(bytes, end.saturating_add(1)) {
            let start = end.saturating_add(1);
            end = digits_end(bytes, start);
            fraction = rest.get(start..end);
        }
        let mut exponent = None;
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let sign = rest
                .get(end.saturating_add(1)..)
                .and_then(|after| after.chars().next())
                .filter(|sign| matches!(sign, '+' | '-'));
            let start = end
                .saturating_add(1)
                .saturating_add(usize::from(sign.is_some()));
            // An `e` is an exponent only when a digit, or a sign and a digit, follows it.
            if starts_with_digit(bytes, start) {
                end = digits_end(bytes, start);
                exponent = rest.get(start..end).map(|digits| (sign, digits));
            }
        }
        let unit_length = if bytes.get(end) == Some(&b'%') {
            1
        } else {
            run_length(bytes.get(end..).unwrap_or_default(), is_word)
        };
        let unit_end = end.saturating_add(unit_length);
        Self {
            text: rest.get(..unit_end).unwrap_or(""),
            number: rest.get(..end).unwrap_or(""),
            whole: rest.get(..whole_end).unwrap_or(""),
            fraction,
            exponent,
            unit: rest.get(end..unit_end).unwrap_or(""),
        }
    }

    /// The token the literal is, or the error that says why it isn't one.
    fn kind(&self) -> Result<SyntaxKind, SyntaxErrorKind> {
        count_steps(self.text.len());
        let digit_runs = [
            Some(self.whole),
            self.fraction,
            self.exponent.map(|(_, digits)| digits),
        ];
        if !digit_runs.into_iter().flatten().all(is_digits) {
            return Err(SyntaxErrorKind::MisplacedUnderscore);
        }
        let whole_number = self.fraction.is_none() && self.exponent.is_none();
        let kind = match self.unit {
            "" => SyntaxKind::Number,
            "%" => SyntaxKind::Percent,
            "R" => SyntaxKind::Risk,
            "m" | "h" | "d" | "w" | "mo" if whole_number => return Ok(SyntaxKind::Timeframe),
            "m" | "h" | "d" | "w" | "mo" => {
                return Err(SyntaxErrorKind::FractionalTimeframe {
                    suggestion: self.whole_timeframe(),
                });
            }
            unit => {
                return Err(SyntaxErrorKind::UnknownUnit {
                    unit: String::from(unit),
                });
            }
        };
        // The digits are checked above, so only the size can be wrong.
        if self.value().is_ok() {
            Ok(kind)
        } else {
            Err(SyntaxErrorKind::NumberTooLarge)
        }
    }

    /// The 64-bit float nearest the number, rounded once, and for a percent the one nearest a
    /// hundredth of it.
    fn value(&self) -> Result<f64, LiteralError> {
        read_literal(if self.unit == "%" {
            self.text
        } else {
            self.number
        })
    }

    /// The exponent of a timeframe, saturated at the bounds of an `i64`. No whole number of minutes that
    /// fits in a `u64` has one near them, so saturating doesn't change the result.
    fn exponent_value(&self) -> i64 {
        let Some((sign, digits)) = self.exponent else {
            return 0;
        };
        let magnitude = digits
            .chars()
            .filter_map(|digit| digit.to_digit(10))
            .fold(0_i64, |value, digit| {
                value.saturating_mul(10).saturating_add(i64::from(digit))
            });
        if sign == Some('-') {
            magnitude.saturating_neg()
        } else {
            magnitude
        }
    }

    /// The timeframe as a whole number of its unit or a smaller one, such as `90m` for `1.5h` or
    /// `2mo` for `2.0mo`. A month has no fixed length, so `mo` has no smaller unit.
    fn whole_timeframe(&self) -> Option<String> {
        let units: &[(&str, u64)] = match self.unit {
            "mo" => &[("mo", 1)],
            "w" => &[("w", 1), ("d", 7), ("h", 168), ("m", 10_080)],
            "d" => &[("d", 1), ("h", 24), ("m", 1_440)],
            "h" => &[("h", 1), ("m", 60)],
            "m" => &[("m", 1)],
            _ => &[],
        };
        // The value is `digits × 10^scale` exactly, with no rounding.
        let fraction = self.fraction.unwrap_or("");
        let digits = self
            .whole
            .chars()
            .chain(fraction.chars())
            .filter_map(|digit| digit.to_digit(10))
            .try_fold(0_u64, |value, digit| {
                value.checked_mul(10)?.checked_add(u64::from(digit))
            })?;
        let fraction_digits = fraction.chars().filter(char::is_ascii_digit).count();
        let scale = self
            .exponent_value()
            .checked_sub(i64::try_from(fraction_digits).ok()?)?;
        units.iter().find_map(|(unit, factor)| {
            let whole = whole_after_scaling(digits.checked_mul(*factor)?, scale)?;
            Some(format!("{whole}{unit}"))
        })
    }
}

/// `value × 10^scale`, if it's a whole number that fits in a `u64`.
fn whole_after_scaling(value: u64, scale: i64) -> Option<u64> {
    let power = 10_u64.checked_pow(u32::try_from(scale.unsigned_abs()).ok()?)?;
    if scale >= 0 {
        value.checked_mul(power)
    } else if value.checked_rem(power)? == 0 {
        value.checked_div(power)
    } else {
        None
    }
}

/// Whether `run` is the grammar's `digits`: digits, with each `_` between two of them.
pub(super) fn is_digits(run: &str) -> bool {
    count_steps(run.len());
    run.starts_with(|first: char| first.is_ascii_digit())
        && run.ends_with(|last: char| last.is_ascii_digit())
        && !run.contains("__")
        && run
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'_')
}

/// A library's version: `1.0` or `1.0.2`.
fn is_library_version(text: &str) -> bool {
    (2..=3).contains(&text.split('.').count()) && text.split('.').all(is_digits)
}

/// A version range: `1.x`, `1.2`, `1.2.x` or `1.2.3`.
fn is_version_range(text: &str) -> bool {
    let mut parts = text.split('.');
    let (Some(major), Some(minor), patch, None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let digits_or_x = |part: &str| part == "x" || is_digits(part);
    match patch {
        None => is_digits(major) && digits_or_x(minor),
        Some(last) => is_digits(major) && is_digits(minor) && digits_or_x(last),
    }
}

/// The end of the run of digits and `_` that starts at `from`.
fn digits_end(bytes: &[u8], from: usize) -> usize {
    let rest = bytes.get(from..).unwrap_or_default();
    from.saturating_add(run_length(rest, |byte| {
        byte.is_ascii_digit() || byte == b'_'
    }))
}

fn starts_with_digit(bytes: &[u8], at: usize) -> bool {
    bytes.get(at).is_some_and(u8::is_ascii_digit)
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::string::String;

    use super::number_value;
    use crate::errors::SyntaxErrorKind;
    use crate::lexer::lex_up_to;
    use crate::testing::{failures, owned, owned_tokens, tokens_after_version_line};
    use crate::token::SyntaxKind as K;
    use crate::version_line::LanguageVersion;

    fn one(code: &str) -> (K, String) {
        let found = tokens_after_version_line(code);
        assert_eq!(found.len(), 1, "{code} is one token: {found:?}");
        found[0].clone()
    }

    fn failure(code: &str, message: &str) {
        assert_eq!(failures(code), owned(&[(code, message)]), "{code}");
    }

    // GRAMMAR.md §2, "Numbers and unit literals": NUMBER.
    #[test]
    fn numbers() {
        for number in [
            "14",
            "0.5",
            "10_000",
            "1.5e3",
            "1E3",
            "2e-3",
            "2e+3",
            "007",
            "1_0.0_1e1_0",
        ] {
            assert_eq!(one(number), (K::Number, number.to_owned()), "{number}");
        }
    }

    // GRAMMAR.md §2: an `e` is an exponent only when a digit, or a sign and a digit, follows it.
    #[test]
    fn an_e_without_digits_is_not_an_exponent() {
        let unit = |unit: &str| {
            alloc::format!(
                "`{unit}` isn't a unit; a number can end in `%`, `R`, `m`, `h`, `d`, `w` or `mo`"
            )
        };
        assert_eq!(failures("1e"), owned(&[("1e", &unit("e"))]), "1e");
        assert_eq!(failures("1e+"), owned(&[("1e", &unit("e"))]), "1e+");
        assert_eq!(
            tokens_after_version_line("1e+")[1],
            (K::Plus, "+".to_owned()),
            "the + is a token"
        );
    }

    // GRAMMAR.md §2: a `.` is a decimal point only when a digit follows it, so `1..5` is a range.
    #[test]
    fn a_point_needs_a_digit_after_it() {
        let range = [(K::Number, "1"), (K::DotDot, ".."), (K::Number, "5")];
        assert_eq!(
            tokens_after_version_line("1..5"),
            owned_tokens(&range),
            "1..5"
        );
        assert_eq!(
            tokens_after_version_line("1.x")[1],
            (K::Dot, ".".to_owned()),
            "1.x is 1, `.` and x"
        );
    }

    // GRAMMAR.md §2: unit literals.
    #[test]
    fn unit_literals() {
        let cases = [
            ("25%", K::Percent),
            ("2.5%", K::Percent),
            ("3R", K::Risk),
            ("1.5R", K::Risk),
            ("1m", K::Timeframe),
            ("4h", K::Timeframe),
            ("1d", K::Timeframe),
            ("1w", K::Timeframe),
            ("1mo", K::Timeframe),
            ("1_440m", K::Timeframe),
        ];
        for (literal, kind) in cases {
            assert_eq!(one(literal), (kind, literal.to_owned()), "{literal}");
        }
    }

    // GRAMMAR.md §2, §7: a timeframe after a number with a `.` or an exponent is an error, which
    // names the whole number of a smaller unit when there is one.
    #[test]
    fn a_timeframe_is_a_whole_number() {
        let cases = [
            ("1.5h", "timeframes are whole numbers; write `90m`"),
            ("2.0mo", "timeframes are whole numbers; write `2mo`"),
            ("1e1mo", "timeframes are whole numbers; write `10mo`"),
            ("0.5d", "timeframes are whole numbers; write `12h`"),
            ("1.5w", "timeframes are whole numbers; write `252h`"),
            ("0.25w", "timeframes are whole numbers; write `42h`"),
            ("0.5w", "timeframes are whole numbers; write `84h`"),
            ("2.0h", "timeframes are whole numbers; write `2h`"),
            ("1e1m", "timeframes are whole numbers; write `10m`"),
            ("15e-1h", "timeframes are whole numbers; write `90m`"),
            (
                "1.5m",
                "timeframes are whole numbers, such as `90m` or `4h`",
            ),
            (
                "1.5mo",
                "timeframes are whole numbers, such as `90m` or `4h`",
            ),
            (
                "0.01d",
                "timeframes are whole numbers, such as `90m` or `4h`",
            ),
            (
                "1e30h",
                "timeframes are whole numbers, such as `90m` or `4h`",
            ),
            (
                "99999999999999999999.5h",
                "timeframes are whole numbers, such as `90m` or `4h`",
            ),
        ];
        for (literal, message) in cases {
            failure(literal, message);
        }
    }

    // GRAMMAR.md §2: `_` sits between two digits.
    #[test]
    fn underscores_sit_between_digits() {
        let message = "a `_` in a number goes between two digits, as in `10_000`";
        for literal in ["1__0", "1_", "1_.5", "1.5_", "1e5_", "1_%", "1_m", "1_e5"] {
            failure(literal, message);
        }
    }

    // GRAMMAR.md §2, §7: letters after a number that aren't a unit.
    #[test]
    fn letters_after_a_number() {
        failure("5mod", "put a space before `mod`");
        failure("5mod2", "put a space before `mod`");
        failure("5and", "put a space before `and`");
        let unit = "isn't a unit; a number can end in `%`, `R`, `m`, `h`, `d`, `w` or `mo`";
        for literal in ["5x", "1H", "1M", "1s", "5mon", "3r", "1m2", "2ema"] {
            let digits = literal.trim_start_matches(|digit: char| digit.is_ascii_digit());
            failure(literal, &alloc::format!("`{digits}` {unit}"));
        }
        assert_eq!(
            tokens_after_version_line("5mod 2").len(),
            2,
            "the error token and 2"
        );
    }

    // ADR 0016, "In the compiler": a word is a keyword after a number only in the versions that
    // reserve it.
    #[test]
    fn a_keyword_after_a_number_depends_on_the_version() {
        let error = |version| {
            let source = alloc::format!("chartscript {version}\n5new_in_two");
            lex_up_to(&source, LanguageVersion::V2).errors[0].clone()
        };
        assert_eq!(
            error(LanguageVersion::V1).kind,
            SyntaxErrorKind::UnknownUnit {
                unit: "new_in_two".to_owned()
            },
            "a name in version 1"
        );
        assert_eq!(
            error(LanguageVersion::V2).kind,
            SyntaxErrorKind::SpaceBeforeKeyword { keyword: K::LetKw },
            "a keyword in version 2"
        );
    }

    // GRAMMAR.md §2: a number that rounds past the largest one is an error, and a percent is
    // judged by its hundredth.
    #[test]
    fn numbers_too_large() {
        let message = "this number is too large; the largest is about 1.8e308";
        for literal in [
            "1e309",
            "1.8e308",
            "1e309R",
            "1e311%",
            "1e99999999999999999999",
        ] {
            failure(literal, message);
        }
        let digits = "9".repeat(400);
        failure(&digits, message);
        for literal in [
            "1.7e308",
            "1e309%",
            "1e-99999999999999999999",
            "1.7976931348623157e308",
        ] {
            assert_eq!(
                tokens_after_version_line(literal).len(),
                1,
                "{literal} is fine"
            );
        }
    }

    // GRAMMAR.md §2: the value is the number nearest the literal, however long its zeros are (#125).
    #[test]
    fn long_zeros_that_the_exponent_cancels() {
        let zeros = "0".repeat(700_000);
        for literal in [
            alloc::format!("1{zeros}e-700000"),
            alloc::format!("0.{zeros}1e700001"),
        ] {
            let found = tokens_after_version_line(&literal);
            assert_eq!(found, [(K::Number, literal.clone())], "one number");
            assert_eq!(number_value(&literal), Some(1.0), "{}", literal.len());
        }
    }

    // GRAMMAR.md §2: only a number, a percent and a risk have a value.
    #[test]
    fn values() {
        for (text, value) in [
            ("1_0.5e1", Some(105.0)),
            ("25%", Some(0.25)),
            ("3R", Some(3.0)),
            ("4h", None),
            ("1_", None),
            ("1e309", None),
            ("5x", None),
            ("1 ", None),
            ("na", None),
            ("", None),
        ] {
            assert_eq!(number_value(text), value, "{text}");
        }
    }

    // GRAMMAR.md §2, "Colours".
    #[test]
    fn colours() {
        for colour in ["#7c5cff", "#7C5CFF80", "#000000"] {
            assert_eq!(one(colour), (K::Color, colour.to_owned()), "{colour}");
        }
        let message = "a colour is `#` and 6 or 8 hex digits, such as `#7c5cff`";
        for colour in ["#", "#fff", "#7c5cff8", "#7c5cff800", "#7c5cfg", "#7c_cff"] {
            failure(colour, message);
        }
    }

    // GRAMMAR.md §2, "Versions": VERSION after `version`.
    #[test]
    fn library_versions() {
        for version in ["1.0", "1.0.2", "10_0.1"] {
            let found =
                tokens_after_version_line(&alloc::format!("library \"x\" version {version}"));
            assert_eq!(
                found.last(),
                Some(&(K::Version, version.to_owned())),
                "{version}"
            );
        }
        let message = "a library's version is two or three whole numbers, such as `1.0` or `1.0.2`";
        for version in ["1", "1.0.2.3", "1.x", "1.0.", "1a.0"] {
            let found = failures(&alloc::format!("library \"x\" version {version}"));
            assert_eq!(found, owned(&[(version, message)]), "{version}");
        }
    }

    // GRAMMAR.md §2: anywhere else, `1.10` is the number 1.1.
    #[test]
    fn versions_only_follow_version_or_use() {
        assert_eq!(one("1.10"), (K::Number, "1.10".to_owned()), "a number");
        let after = |code: &str, index: usize| tokens_after_version_line(code)[index].clone();
        assert_eq!(
            after("x.version 1.0", 3),
            (K::Number, "1.0".to_owned()),
            "after `.`, a name"
        );
        assert_eq!(
            after("\"a\" 1.x", 3),
            (K::Number, "1".to_owned()),
            "a text without `use`"
        );
        assert_eq!(
            after("use x 1.x", 2),
            (K::Number, "1".to_owned()),
            "`use` without a text"
        );
        assert_eq!(
            after("library \"x\" version\n1.0", 6),
            (K::Number, "1.0".to_owned()),
            "`version` on the line before"
        );
        assert_eq!(
            after("use \"lib\"\n1.5", 5),
            (K::Number, "1.5".to_owned()),
            "`use` and a text on the line before"
        );
        assert_eq!(
            after("use \"lib\" // c\n1.5", 5),
            (K::Number, "1.5".to_owned()),
            "and a comment"
        );
    }

    // GRAMMAR.md §2, "Versions": VERSION_RANGE after `use` and a text.
    #[test]
    fn version_ranges() {
        for range in ["1.x", "1.2", "1.2.x", "1.2.3"] {
            let found = tokens_after_version_line(&alloc::format!("use \"lib{{x}}\" {range} as l"));
            assert!(
                found.contains(&(K::VersionRange, range.to_owned())),
                "{range}: {found:?}"
            );
        }
        let message = "a version range is written `1.x`, `1.2`, `1.2.x` or `1.2.3`";
        for range in ["1", "1.x.2", "1.x.x", "1.2.3.4", "1.y"] {
            let found = failures(&alloc::format!("use \"lib\" {range} as l"));
            assert_eq!(found, owned(&[(range, message)]), "{range}");
        }
    }
}
