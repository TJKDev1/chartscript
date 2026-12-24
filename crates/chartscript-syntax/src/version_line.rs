//! The version line that starts every script, such as `chartscript 1` (ADR 0016, LANGUAGE.md §2).
//!
//! [`read_version`] reads it for a host without lexing the rest, and the lexer reads it the same
//! way, through [`scan`] and [`check`], so both report the same error.

use alloc::format;
use alloc::string::{String, ToString};
use core::fmt;
use core::num::NonZeroU16;
use core::ops::Range;

use crate::bytes::{is_line_end, is_space, is_word, run_end, run_length};
use crate::errors::Fix;
use crate::span::Span;
use crate::token::VERSION_LINE_WORD;
use crate::work::count_steps;

/// A version of the ChartScript language: 1, 2, …
///
/// Once released, a version never changes, and every change to the language comes in a new one
/// (ADR 0016).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LanguageVersion(NonZeroU16);

impl LanguageVersion {
    /// Version 1, the first.
    pub const V1: Self = Self(NonZeroU16::MIN);
    /// The newest version this compiler supports. It supports every version from 1 up to this.
    pub const NEWEST: Self = Self::V1;

    /// Version 2, which doesn't exist yet, to test what differs between versions.
    #[cfg(test)]
    pub(crate) const V2: Self = Self(NonZeroU16::MIN.saturating_add(1));
    /// Version 3, for the same tests.
    #[cfg(test)]
    pub(crate) const V3: Self = Self(NonZeroU16::MIN.saturating_add(2));

    /// The version's number.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0.get()
    }
}

impl fmt::Display for LanguageVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Reads the version line without lexing the rest of the script, skipping a byte order mark and
/// any blank lines and comments before it.
///
/// Returns the version and the span of its number, which an editor that offers to upgrade the
/// script replaces.
///
/// # Errors
///
/// A [`VersionError`] if the first line that isn't blank or a comment isn't a version line, isn't
/// written as one, or names a version newer than [`LanguageVersion::NEWEST`]. LANGUAGE.md §2 gives
/// each case's message.
pub fn read_version(source: &str) -> Result<(LanguageVersion, Span), VersionError> {
    let line = scan(source)?;
    let version = check(source, &line, LanguageVersion::NEWEST)?;
    Ok((
        version,
        Span::from_offsets(line.version.start, line.version.end),
    ))
}

/// A version line that is wrong or missing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionError {
    /// The part of the line that's wrong, or the script's first token if the line is missing.
    pub span: Span,
    /// What's wrong.
    pub kind: VersionErrorKind,
}

impl VersionError {
    /// The change that fixes the line, if the compiler can make one. It edits only the version
    /// line, or inserts one if it's missing.
    #[must_use]
    pub fn fix(&self) -> Option<&Fix> {
        self.kind.fix()
    }
}

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind.fmt(f)
    }
}

impl core::error::Error for VersionError {}

/// What's wrong with a version line. When a line has several of these problems, the error is the
/// first one in this list, and its fix corrects them all.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum VersionErrorKind {
    /// The script's first word isn't `chartscript`, so it has no version line.
    Missing {
        /// Inserts `chartscript` and the newest version at the start, after a byte order mark,
        /// with the script's own line end.
        fix: Fix,
    },
    /// What follows `chartscript` isn't a whole number from 1 written in digits, after a space.
    NotAWholeNumber {
        /// The version the fix writes: the whole number the script meant, or the newest.
        suggested: String,
        /// Rewrites the line with the suggested version.
        fix: Fix,
    },
    /// `chartscript` isn't in lower case.
    UpperCase {
        /// The version, as written.
        version: String,
        /// Rewrites the line in lower case.
        fix: Fix,
    },
    /// Code follows the version on the same line.
    CodeAfterVersion {
        /// The version, as written.
        version: String,
        /// Starts a new line after the version.
        fix: Fix,
    },
    /// The version is newer than [`LanguageVersion::NEWEST`]. The script's text is kept, so a newer
    /// app can run it.
    TooNew {
        /// The version, as written.
        version: String,
    },
}

impl VersionErrorKind {
    pub(crate) fn fix(&self) -> Option<&Fix> {
        match self {
            Self::Missing { fix }
            | Self::NotAWholeNumber { fix, .. }
            | Self::UpperCase { fix, .. }
            | Self::CodeAfterVersion { fix, .. } => Some(fix),
            Self::TooNew { .. } => None,
        }
    }
}

impl fmt::Display for VersionErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let newest = LanguageVersion::NEWEST;
        match self {
            Self::Missing { .. } => write!(
                f,
                "a script starts with the ChartScript version it's written for; add \
                 `chartscript {newest}` as its first line"
            ),
            Self::NotAWholeNumber { suggested, .. } => write!(
                f,
                "the ChartScript version is a whole number from 1; write `chartscript {suggested}`"
            ),
            Self::UpperCase { version, .. } => {
                write!(
                    f,
                    "write `chartscript` in lower case: `chartscript {version}`"
                )
            }
            Self::CodeAfterVersion { version, .. } => write!(
                f,
                "the version line holds only the version; start a new line after \
                 `chartscript {version}`"
            ),
            Self::TooNew { version } => write_too_new(f, version, newest),
        }
    }
}

fn write_too_new(
    f: &mut fmt::Formatter<'_>,
    version: &str,
    newest: LanguageVersion,
) -> fmt::Result {
    write!(
        f,
        "this script is written for ChartScript {version}, and this app supports "
    )?;
    if newest == LanguageVersion::V1 {
        f.write_str("only ChartScript 1")?;
    } else {
        write!(f, "ChartScript 1 to {newest}")?;
    }
    f.write_str("; update the app to run it")
}

/// Where the parts of a version line are, as byte offsets into the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VersionLine {
    /// `chartscript`, in any mix of cases.
    pub(crate) word: Range<usize>,
    /// What follows the word and its spaces, up to a space, a tab, a comment or the line end.
    /// Empty if nothing does.
    pub(crate) version: Range<usize>,
    /// Code after the version on the same line, without a comment or trailing spaces.
    pub(crate) code_after: Option<Range<usize>>,
}

impl VersionLine {
    /// Whether the version is written as a version should be: after spaces or tabs, a whole
    /// number from 1 with no `_`, sign or leading zero.
    pub(crate) fn is_well_formed(&self, source: &str) -> bool {
        self.version.start > self.word.end && is_language_version(text(source, &self.version))
    }
}

/// Finds the version line: the first line that isn't blank or a comment, if its first word is
/// `chartscript` in any mix of cases (ADR 0016).
pub(crate) fn scan(source: &str) -> Result<VersionLine, VersionError> {
    let bytes = source.as_bytes();
    let after_bom = if source.starts_with('\u{feff}') {
        '\u{feff}'.len_utf8()
    } else {
        0
    };
    let first = skip_blank_lines_and_comments(bytes, after_bom);
    let word_end = run_end(bytes, first, |byte| byte.is_ascii_alphabetic());
    if !text(source, &(first..word_end)).eq_ignore_ascii_case(VERSION_LINE_WORD.1) {
        return Err(missing(source, after_bom, first));
    }
    let version_start = run_end(bytes, word_end, is_space);
    let version_end = version_end(bytes, version_start);
    Ok(VersionLine {
        word: first..word_end,
        version: version_start..version_end,
        code_after: code_after(bytes, version_end),
    })
}

/// Checks a version line: its form first, then the version, for a compiler that supports the
/// versions up to `newest`.
pub(crate) fn check(
    source: &str,
    line: &VersionLine,
    newest: LanguageVersion,
) -> Result<LanguageVersion, VersionError> {
    let version = text(source, &line.version);
    let error = |span: &Range<usize>, kind| VersionError {
        span: Span::from_offsets(span.start, span.end),
        kind,
    };
    if !line.is_well_formed(source) {
        let suggested = suggested_version(version, newest);
        let fix = rewrite(source, line, &suggested);
        return Err(error(
            &line.version,
            VersionErrorKind::NotAWholeNumber { suggested, fix },
        ));
    }
    let fix = rewrite(source, line, version);
    if text(source, &line.word) != VERSION_LINE_WORD.1 {
        return Err(error(
            &line.word,
            VersionErrorKind::UpperCase {
                version: String::from(version),
                fix,
            },
        ));
    }
    if let Some(code) = &line.code_after {
        let kind = VersionErrorKind::CodeAfterVersion {
            version: String::from(version),
            fix,
        };
        return Err(error(code, kind));
    }
    supported(version, newest).ok_or_else(|| {
        error(
            &line.version,
            VersionErrorKind::TooNew {
                version: String::from(version),
            },
        )
    })
}

/// The version whose rules a script with this version line is read by: the one the line names, or
/// the one its fix writes if the line is wrong, so fixing the line changes no other error. If that
/// isn't a version up to `newest`, it's `newest` (LANGUAGE.md §2).
pub(crate) fn rules_version(
    source: &str,
    line: &VersionLine,
    newest: LanguageVersion,
) -> LanguageVersion {
    // A version that's written right is its own suggestion.
    let named = suggested_version(text(source, &line.version), newest);
    supported(&named, newest).unwrap_or(newest)
}

/// The error for a script whose first word isn't `chartscript`. It points at that word, or at the
/// first character if it doesn't start a word, or at the end of a script with no code.
fn missing(source: &str, after_bom: usize, first: usize) -> VersionError {
    let bytes = source.as_bytes();
    let first_end = if bytes.get(first).is_some_and(|byte| is_word(*byte)) {
        run_end(bytes, first, is_word)
    } else {
        let length = source
            .get(first..)
            .and_then(|rest| rest.chars().next())
            .map_or(0, char::len_utf8);
        first.saturating_add(length)
    };
    let fix = Fix {
        span: Span::from_offsets(after_bom, after_bom),
        replacement: format!(
            "chartscript {}{}",
            LanguageVersion::NEWEST,
            line_end(source)
        ),
    };
    VersionError {
        span: Span::from_offsets(first, first_end),
        kind: VersionErrorKind::Missing { fix },
    }
}

/// The fix that rewrites the line from `chartscript` up to the code after the version, or to the
/// end of the version if there is none.
fn rewrite(source: &str, line: &VersionLine, version: &str) -> Fix {
    let end = line
        .code_after
        .as_ref()
        .map_or(line.version.end, |code| code.start);
    let new_line = if line.code_after.is_some() {
        line_end(source)
    } else {
        ""
    };
    Fix {
        span: Span::from_offsets(line.word.start, end),
        replacement: format!("chartscript {version}{new_line}"),
    }
}

/// The version a fix writes for one that isn't a whole number (LANGUAGE.md §2): digits and `_`,
/// with an optional `.` and more digits, keep the whole number before the `.`, without `_` or
/// leading zeros. Anything else, or a number that comes to 0, becomes the newest version.
fn suggested_version(version: &str, newest: LanguageVersion) -> String {
    let (whole, fraction) = version.split_once('.').unwrap_or((version, "0"));
    let digits_and_underscores = !whole.is_empty()
        && whole
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'_');
    let digits_after_point =
        !fraction.is_empty() && fraction.bytes().all(|byte| byte.is_ascii_digit());
    let digits: String = whole.chars().filter(char::is_ascii_digit).collect();
    let number = digits.trim_start_matches('0');
    if digits_and_underscores && digits_after_point && !number.is_empty() {
        String::from(number)
    } else {
        newest.to_string()
    }
}

/// The version `version` names, if it's one up to `newest`. `version` is well formed.
fn supported(version: &str, newest: LanguageVersion) -> Option<LanguageVersion> {
    let number = version.chars().try_fold(0_u16, |number, digit| {
        number
            .checked_mul(10)?
            .checked_add(u16::try_from(digit.to_digit(10)?).ok()?)
    })?;
    NonZeroU16::new(number)
        .map(LanguageVersion)
        .filter(|supported| *supported <= newest)
}

/// Whether `version` is the grammar's `LANGUAGE_VERSION`: a digit from 1 to 9, then digits.
fn is_language_version(version: &str) -> bool {
    version.starts_with(|first: char| ('1'..='9').contains(&first))
        && version.bytes().all(|byte| byte.is_ascii_digit())
}

/// The line end the script already uses: CRLF if its first line end is one, LF otherwise.
fn line_end(source: &str) -> &'static str {
    let first_lf = source.find('\n');
    let crlf = first_lf
        .and_then(|lf| lf.checked_sub(1))
        .is_some_and(|before| source.as_bytes().get(before) == Some(&b'\r'));
    if crlf { "\r\n" } else { "\n" }
}

/// The first byte from `from` that isn't in a blank line or a comment. Each step skips at least
/// one byte, so this always ends.
fn skip_blank_lines_and_comments(bytes: &[u8], from: usize) -> usize {
    let mut at = from;
    loop {
        count_steps(1);
        let skipped = match bytes.get(at..).unwrap_or_default() {
            [b' ' | b'\t' | b'\n', ..] => 1,
            [b'\r', b'\n', ..] => 2,
            [b'/', b'/', comment @ ..] => {
                run_length(comment, |byte| !is_line_end(byte)).saturating_add(2)
            }
            _ => return at,
        };
        at = at.saturating_add(skipped);
    }
}

/// The end of the version: the next space, tab, comment or line end.
fn version_end(bytes: &[u8], from: usize) -> usize {
    let mut at = from;
    loop {
        count_steps(1);
        match bytes.get(at..).unwrap_or_default() {
            [] | [b' ' | b'\t' | b'\n' | b'\r', ..] | [b'/', b'/', ..] => return at,
            [_, ..] => at = at.saturating_add(1),
        }
    }
}

/// The code after the version on its line, if any: from its first character to its last, leaving
/// out a comment, which a `//` outside quotes starts.
fn code_after(bytes: &[u8], from: usize) -> Option<Range<usize>> {
    let start = run_end(bytes, from, is_space);
    if let [] | [b'\n' | b'\r', ..] | [b'/', b'/', ..] = bytes.get(start..).unwrap_or_default() {
        return None;
    }
    let (mut at, mut end) = (start, start);
    let (mut in_text, mut escaped) = (false, false);
    while let Some(&byte) = bytes.get(at) {
        count_steps(1);
        let comment = !in_text && byte == b'/' && bytes.get(at.saturating_add(1)) == Some(&b'/');
        if is_line_end(byte) || comment {
            break;
        }
        if escaped {
            escaped = false;
        } else if in_text && byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            in_text = !in_text;
        }
        at = at.saturating_add(1);
        if !is_space(byte) {
            end = at;
        }
    }
    Some(start..end)
}

fn text<'a>(source: &'a str, range: &Range<usize>) -> &'a str {
    source.get(range.clone()).unwrap_or("")
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;
    use core::fmt;

    use super::{LanguageVersion, Span, read_version, write_too_new};

    /// The error's message, the text it points at, and the source after its fix.
    fn failure(source: &str) -> (String, String, String) {
        let error = read_version(source).expect_err(source);
        let fix = error.fix().expect("the error has a fix");
        let mut fixed = String::from(source);
        let range =
            usize::try_from(fix.span.start).unwrap()..usize::try_from(fix.span.end).unwrap();
        fixed.replace_range(range, &fix.replacement);
        (error.to_string(), error.span.text(source).to_owned(), fixed)
    }

    fn version(source: &str) -> (u16, String) {
        let (version, span) = read_version(source).expect(source);
        (version.get(), span.text(source).to_owned())
    }

    // ADR 0016, "The line": the first line that isn't blank or a comment names the version.
    #[test]
    fn reads_the_version() {
        let cases = [
            "chartscript 1",
            "chartscript 1\nindicator \"x\"",
            "chartscript\t1 // the version",
            "\u{feff}chartscript 1",
            "// a comment\n\n  \r\nchartscript 1",
            "  chartscript   1  \r\n",
        ];
        for source in cases {
            assert_eq!(version(source), (1, "1".to_owned()), "{source:?}");
        }
    }

    // LANGUAGE.md §2: a version newer than the app's keeps its text, so there's no fix.
    #[test]
    fn a_newer_version_is_not_supported() {
        for newer in ["2", "65535", "65536", "99999999999999999999"] {
            let source = alloc::format!("chartscript {newer}");
            let error = read_version(&source).expect_err(&source);
            assert_eq!(
                error.to_string(),
                alloc::format!(
                    "this script is written for ChartScript {newer}, and this app supports only \
                     ChartScript 1; update the app to run it"
                ),
                "{source}"
            );
            assert_eq!(error.span.text(&source), newer, "{source}");
            assert_eq!(error.fix(), None, "{source}");
        }
    }

    // LANGUAGE.md §2: the message once the app supports more than one version.
    #[test]
    fn a_newer_version_names_the_supported_range() {
        struct TooNew(LanguageVersion);
        impl fmt::Display for TooNew {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_too_new(f, "3", self.0)
            }
        }
        assert_eq!(
            TooNew(LanguageVersion::V2).to_string(),
            "this script is written for ChartScript 3, and this app supports ChartScript 1 to 2; \
             update the app to run it",
            "an app that supports 1 to 2"
        );
    }

    // LANGUAGE.md §2: a version that isn't a whole number keeps the number the script meant.
    #[test]
    fn a_version_that_is_not_a_whole_number() {
        let cases = [
            ("chartscript 2.0", "2.0", "2"),
            ("chartscript 02", "02", "2"),
            ("chartscript 1_0", "1_0", "10"),
            ("chartscript 0_12.50", "0_12.50", "12"),
            ("chartscript v1", "v1", "1"),
            ("chartscript -1", "-1", "1"),
            ("chartscript 1a", "1a", "1"),
            ("chartscript 0", "0", "1"),
            ("chartscript 00.5", "00.5", "1"),
            ("chartscript 2.", "2.", "1"),
            ("chartscript 2.x", "2.x", "1"),
            ("chartscript .5", ".5", "1"),
            ("chartscript _", "_", "1"),
            ("chartscript 1/2", "1/2", "1"),
            ("chartscript1", "1", "1"),
            ("chartscript.x", ".x", "1"),
        ];
        for (source, wrong, suggested) in cases {
            let message = alloc::format!(
                "the ChartScript version is a whole number from 1; write `chartscript {suggested}`"
            );
            let fixed = alloc::format!("chartscript {suggested}");
            assert_eq!(
                failure(source),
                (message, wrong.to_owned(), fixed),
                "{source}"
            );
        }
    }

    // LANGUAGE.md §2: `chartscript` with no version points just past the word and its spaces.
    #[test]
    fn a_missing_version() {
        let message =
            "the ChartScript version is a whole number from 1; write `chartscript 1`".to_owned();
        let cases = [
            ("chartscript", 11, "chartscript 1"),
            ("chartscript  ", 13, "chartscript 1"),
            ("chartscript // 1", 12, "chartscript 1// 1"),
            ("chartscript\n1", 11, "chartscript 1\n1"),
        ];
        for (source, at, fixed) in cases {
            let expected = (message.clone(), String::new(), fixed.to_owned());
            assert_eq!(failure(source), expected, "{source:?}");
            let error = read_version(source).unwrap_err();
            assert_eq!(error.span, Span::new(at, at), "where {source:?} points");
        }
    }

    // LANGUAGE.md §2: `Chartscript 1`, in any mix of cases, is the version line, written wrong.
    #[test]
    fn chartscript_in_upper_case() {
        for word in ["Chartscript", "CHARTSCRIPT", "chartScript"] {
            let source = alloc::format!("{word} 1\nindicator \"x\"");
            let expected = (
                "write `chartscript` in lower case: `chartscript 1`".to_owned(),
                word.to_owned(),
                "chartscript 1\nindicator \"x\"".to_owned(),
            );
            assert_eq!(failure(&source), expected, "{source}");
        }
    }

    // LANGUAGE.md §2: the version line holds only the version, and a comment.
    #[test]
    fn code_after_the_version() {
        let cases = [
            (
                "chartscript 1 indicator \"x\"",
                "indicator \"x\"",
                "chartscript 1\nindicator \"x\"",
            ),
            ("chartscript 1 x // y", "x", "chartscript 1\nx // y"),
            (
                "chartscript 1 \"a//b\" c  ",
                "\"a//b\" c",
                "chartscript 1\n\"a//b\" c  ",
            ),
            (
                "chartscript 1 \"a\\\"//\" c",
                "\"a\\\"//\" c",
                "chartscript 1\n\"a\\\"//\" c",
            ),
            ("chartscript 1 x\r\ny", "x", "chartscript 1\r\nx\r\ny"),
            ("chartscript 1 x// y", "x", "chartscript 1\nx// y"),
            (
                "chartscript 1 \"ab\" // c",
                "\"ab\"",
                "chartscript 1\n\"ab\" // c",
            ),
            (
                "chartscript 1 \"a\\\\\" // c",
                "\"a\\\\\"",
                "chartscript 1\n\"a\\\\\" // c",
            ),
            (
                "chartscript 1 x\\\"//\" y",
                "x\\\"//\" y",
                "chartscript 1\nx\\\"//\" y",
            ),
        ];
        let message =
            "the version line holds only the version; start a new line after `chartscript 1`";
        for (source, wrong, fixed) in cases {
            let expected = (message.to_owned(), wrong.to_owned(), fixed.to_owned());
            assert_eq!(failure(source), expected, "{source:?}");
        }
    }

    // LANGUAGE.md §2: one fix corrects every problem with the line, and the message is for the
    // first of them.
    #[test]
    fn several_problems_get_one_fix() {
        let cases = [
            (
                "CHARTSCRIPT 2.0 x",
                "the ChartScript version is a whole number from 1; write `chartscript 2`",
                "2.0",
                "chartscript 2\nx",
            ),
            (
                "Chartscript 1 x",
                "write `chartscript` in lower case: `chartscript 1`",
                "Chartscript",
                "chartscript 1\nx",
            ),
            (
                "Chartscript 7",
                "write `chartscript` in lower case: `chartscript 7`",
                "Chartscript",
                "chartscript 7",
            ),
            (
                "chartscript 9 x",
                "the version line holds only the version; start a new line after `chartscript 9`",
                "x",
                "chartscript 9\nx",
            ),
        ];
        for (source, message, wrong, fixed) in cases {
            let expected = (message.to_owned(), wrong.to_owned(), fixed.to_owned());
            assert_eq!(failure(source), expected, "{source}");
        }
    }

    // LANGUAGE.md §2: a missing line is inserted at the start, after a byte order mark, with the
    // script's own line end.
    #[test]
    fn a_missing_line() {
        let message = "a script starts with the ChartScript version it's written for; add \
                       `chartscript 1` as its first line";
        let cases = [
            (
                "indicator \"x\"",
                "indicator",
                "chartscript 1\nindicator \"x\"",
            ),
            (
                "// hi\r\nindicator \"x\"",
                "indicator",
                "chartscript 1\r\n// hi\r\nindicator \"x\"",
            ),
            ("\u{feff}\"x\"\n", "\"", "\u{feff}chartscript 1\n\"x\"\n"),
            (
                "chartscripts 1",
                "chartscripts",
                "chartscript 1\nchartscripts 1",
            ),
            ("é", "é", "chartscript 1\né"),
            ("", "", "chartscript 1\n"),
            ("// only a comment", "", "chartscript 1\n// only a comment"),
        ];
        for (source, wrong, fixed) in cases {
            let expected = (message.to_owned(), wrong.to_owned(), fixed.to_owned());
            assert_eq!(failure(source), expected, "{source:?}");
        }
        let only_a_comment = read_version("// only a comment").unwrap_err();
        assert_eq!(only_a_comment.span, Span::new(17, 17), "at the end");
    }

    // GRAMMAR.md §2: a lone CR isn't a line end, so it doesn't skip a blank line.
    #[test]
    fn a_lone_cr_is_not_a_blank_line() {
        let error = read_version("\rchartscript 1").unwrap_err();
        assert_eq!(error.span, Span::new(0, 1), "points at the CR");
    }

    #[test]
    fn versions_order_and_print() {
        assert_eq!(LanguageVersion::V1.to_string(), "1", "prints its number");
        assert!(
            LanguageVersion::NEWEST >= LanguageVersion::V1,
            "the newest is at least 1"
        );
        let all: Vec<u16> = [LanguageVersion::V1, LanguageVersion::NEWEST]
            .map(LanguageVersion::get)
            .to_vec();
        assert_eq!(all, [1, 1], "version 1 is the newest today");
        assert_eq!(LanguageVersion::V2.get(), 2, "a later version's number");
    }
}
