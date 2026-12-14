//! Helpers for the unit tests.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::lexer::lex;
use crate::token::SyntaxKind;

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

/// The errors of `source`, as the text each points at and its message.
pub(crate) fn errors(source: &str) -> Vec<(&str, String)> {
    let lexed = lex(source).expect("test scripts are small");
    lexed
        .errors
        .iter()
        .map(|error| (error.span.text(source), error.to_string()))
        .collect()
}
