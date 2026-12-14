//! Helpers for the unit tests.

use alloc::borrow::ToOwned;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::lexer::lex;
use crate::token::SyntaxKind;

/// How many significant tokens the version line `chartscript 1` and its line end are:
/// `chartscript`, `1` and `NL`.
pub(crate) const VERSION_LINE_TOKENS: usize = 3;

/// `code` as a script: the version line, then `code` on the next line.
pub(crate) fn script(code: &str) -> String {
    alloc::format!("chartscript 1\n{code}")
}

/// The tokens of `source` that the parser sees, as kinds and text.
pub(crate) fn significant(source: &str) -> Vec<(SyntaxKind, &str)> {
    let lexed = lex(source).expect("test scripts are small");
    lexed
        .tokens
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .map(|token| (token.kind, token.span.text(source)))
        .collect()
}

/// The tokens the parser sees in `code`, after the version line.
pub(crate) fn tokens_after_version_line(code: &str) -> Vec<(SyntaxKind, String)> {
    let source = script(code);
    significant(&source)
        .iter()
        .skip(VERSION_LINE_TOKENS)
        .map(|(kind, text)| (*kind, (*text).to_owned()))
        .collect()
}

/// The errors of `source`, as the text each points at and its message.
pub(crate) fn errors(source: &str) -> Vec<(&str, String)> {
    let lexed = lex(source).expect("test scripts are small");
    lexed
        .errors
        .iter()
        .map(|error| (error.span.text(source), error.message(source).to_string()))
        .collect()
}

/// The errors of `code` after the version line, as the text each points at and its message.
pub(crate) fn failures(code: &str) -> Vec<(String, String)> {
    let source = script(code);
    errors(&source)
        .into_iter()
        .map(|(text, message)| (text.to_owned(), message))
        .collect()
}

/// The significant tokens of `code` after the version line, separated by spaces, with each `NL`
/// shown as `;`. An empty token, a closing bracket the lexer added or the end of a text that
/// wasn't closed, shows as its text in angle brackets, such as `<)>`.
pub(crate) fn shape(code: &str) -> String {
    let source = script(code);
    let lexed = lex(&source).expect("test scripts are small");
    let shown: Vec<String> = lexed
        .tokens
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .skip(VERSION_LINE_TOKENS)
        .map(|token| {
            let text = token.span.text(&source);
            if token.kind == SyntaxKind::Newline {
                ";".to_owned()
            } else if text.is_empty() {
                let missing = token.kind.text().unwrap_or("\"");
                alloc::format!("<{missing}>")
            } else {
                text.to_owned()
            }
        })
        .collect();
    shown.join(" ")
}

/// Pairs of text, owned, to compare with what [`failures`] and [`tokens_after_version_line`]
/// return.
pub(crate) fn owned(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(first, second)| ((*first).to_owned(), (*second).to_owned()))
        .collect()
}

/// Kinds and text, owned, to compare with what [`tokens_after_version_line`] returns.
pub(crate) fn owned_tokens(tokens: &[(SyntaxKind, &str)]) -> Vec<(SyntaxKind, String)> {
    tokens
        .iter()
        .map(|(kind, text)| (*kind, (*text).to_owned()))
        .collect()
}
