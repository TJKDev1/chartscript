//! What the rules share: reporting what's missing, reading a name, and recovering from an error
//! by skipping to where the grammar can read on (GRAMMAR.md §7, "Recovery").
//!
//! Skipping takes whole brackets: the lexer has matched every bracket by the time the parser
//! reads (GRAMMAR.md §7), so a bracket's contents end at its closing bracket, and inside a `(` or
//! `[` no line ends a statement. Skipped tokens go in an `Error` node, so a view never takes one
//! for a part of the node around it. Skipping is a loop, not recursion, so a deep bracket costs
//! no stack.

use super::{CompletedMarker, Marker, Parser, Stuck};
use crate::errors::{Expected, SyntaxError, SyntaxErrorKind};
use crate::span::Span;
use crate::token::SyntaxKind;

/// Reports that the grammar needs `what` at the next token, quoting the token before it.
///
/// # Errors
///
/// [`Stuck`], from looking at the next token.
pub(super) fn expected(p: &mut Parser<'_>, what: Expected) -> Result<(), Stuck> {
    let found = p.nth_token(0)?;
    let span = p.next_span()?;
    // A statement follows a line, not a token, so the token before doesn't help.
    let after = if what == Expected::Statement {
        None
    } else {
        p.last()
    };
    let kind = SyntaxErrorKind::Expected {
        expected: what,
        after,
        found: found.map(|token| token.kind),
    };
    p.error(SyntaxError { span, kind });
    Ok(())
}

/// Reports `kind` at the next token.
///
/// # Errors
///
/// [`Stuck`], from looking at the next token.
pub(super) fn error_here(p: &mut Parser<'_>, kind: SyntaxErrorKind) -> Result<(), Stuck> {
    let span = p.next_span()?;
    p.error(SyntaxError { span, kind });
    Ok(())
}

/// Takes the next token if it's a `kind`, and says whether it was.
///
/// # Errors
///
/// [`Stuck`], from looking at the next token.
pub(super) fn eat(p: &mut Parser<'_>, kind: SyntaxKind) -> Result<bool, Stuck> {
    let found = p.at(kind)?;
    if found {
        p.bump();
    }
    Ok(found)
}

/// Takes the next token if it's a `kind`, and reports that it's missing otherwise. Says whether
/// it was there.
///
/// # Errors
///
/// [`Stuck`], from looking at the next token.
pub(super) fn expect(p: &mut Parser<'_>, kind: SyntaxKind) -> Result<bool, Stuck> {
    if eat(p, kind)? {
        return Ok(true);
    }
    expected(p, Expected::Token(kind.text().unwrap_or("")))?;
    Ok(false)
}

/// Whether the next token is the word `word`, one with a meaning only where the grammar names it,
/// such as `from` or `chart` (GRAMMAR.md §2).
///
/// # Errors
///
/// [`Stuck`], from looking at the next token.
pub(super) fn at_word(p: &mut Parser<'_>, word: &str) -> Result<bool, Stuck> {
    let token = p.nth_token(0)?;
    Ok(token.is_some_and(|found| found.kind == SyntaxKind::Ident && p.text(found) == word))
}

/// Reads a name. A keyword where a name goes is reported and read as the name when the token
/// after it is in `follow`, what comes after the name, as in `let in = 3`. Otherwise a missing
/// name is reported and nothing is read.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn name(p: &mut Parser<'_>, follow: &[SyntaxKind]) -> Result<(), Stuck> {
    match p.nth(0)? {
        Some(SyntaxKind::Ident) => p.bump(),
        Some(keyword)
            if is_keyword(keyword) && p.nth(1)?.is_none_or(|next| follow.contains(&next)) =>
        {
            error_here(p, SyntaxErrorKind::KeywordAsName { keyword })?;
            p.bump();
        }
        _ => expected(p, Expected::Name)?,
    }
    Ok(())
}

/// Whether `kind` is one of GRAMMAR.md §2's reserved words.
pub(super) fn is_keyword(kind: SyntaxKind) -> bool {
    kind.text()
        .is_some_and(|text| crate::token::keyword(text) == Some(kind))
}

/// Whether a token of `kind` can start a value: an expression (GRAMMAR.md §4).
pub(super) const fn starts_value(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::Number
            | SyntaxKind::Percent
            | SyntaxKind::Risk
            | SyntaxKind::Timeframe
            | SyntaxKind::Color
            | SyntaxKind::TrueKw
            | SyntaxKind::FalseKw
            | SyntaxKind::NaKw
            | SyntaxKind::TextStart
            | SyntaxKind::Ident
            | SyntaxKind::OpenParen
            | SyntaxKind::Minus
            | SyntaxKind::NotKw
            | SyntaxKind::IfKw
    )
}

/// Whether the next token can start a value.
///
/// # Errors
///
/// [`Stuck`], from looking at the next token.
pub(super) fn at_value(p: &mut Parser<'_>) -> Result<bool, Stuck> {
    Ok(p.nth(0)?.is_some_and(starts_value))
}

/// Whether the next token ends a statement: a line end, the `}` of the block it's in, or the end
/// of the script (GRAMMAR.md §7, "Recovery", rule 1).
///
/// # Errors
///
/// [`Stuck`], from looking at the next token.
fn at_statement_end(p: &mut Parser<'_>) -> Result<bool, Stuck> {
    Ok(matches!(
        p.nth(0)?,
        None | Some(SyntaxKind::Newline | SyntaxKind::CloseBrace)
    ))
}

/// Ends a statement: anything before its end is an error, and is skipped.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn end_statement(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if at_statement_end(p)? {
        return Ok(());
    }
    expected(p, Expected::LineEnd)?;
    skip_to_statement_end(p)
}

/// Skips to the end of the statement: the next line end at its own depth, the `}` that closes its
/// block, or the end of the script (GRAMMAR.md §7, "Recovery", rule 1). The tokens skipped go in
/// an `Error` node.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn skip_to_statement_end(p: &mut Parser<'_>) -> Result<(), Stuck> {
    skip(p, |kind| {
        matches!(kind, SyntaxKind::Newline | SyntaxKind::CloseBrace)
    })
}

/// Takes the rest of the statement, as [`skip_to_statement_end`] does, into the node open now
/// rather than an `Error` node of its own: for a line that is an `Error` node already.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn take_to_statement_end(p: &mut Parser<'_>) -> Result<(), Stuck> {
    skip_inside(p, |kind| {
        matches!(kind, SyntaxKind::Newline | SyntaxKind::CloseBrace)
    })
}

/// Skips to the end of a broken item in a list: the next `,` at its own depth, or the bracket
/// that closes the list (GRAMMAR.md §7, "Recovery", rule 2). The tokens skipped go in an `Error`
/// node.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn skip_to_list_end(p: &mut Parser<'_>) -> Result<(), Stuck> {
    skip(p, |kind| {
        matches!(kind, SyntaxKind::Comma | SyntaxKind::Newline) || kind.opening_bracket().is_some()
    })
}

/// Skips a bracket the parser can't read, because it would nest too deep: the opening bracket at
/// the next token, what's inside and the bracket that closes it, in an `Error` node.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn skip_bracket(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    skip_inside(p, |kind| kind.opening_bracket().is_some())?;
    p.bump();
    marker.complete(p, SyntaxKind::Error);
    Ok(())
}

/// Takes tokens, whole brackets at a time, until one at this depth is a kind `stop` accepts, and
/// puts them in an `Error` node. Takes nothing if the next token is one already.
fn skip(p: &mut Parser<'_>, stop: impl Fn(SyntaxKind) -> bool) -> Result<(), Stuck> {
    if p.nth(0)?.is_none_or(&stop) {
        return Ok(());
    }
    let marker = p.start()?;
    skip_inside(p, stop)?;
    marker.complete(p, SyntaxKind::Error);
    Ok(())
}

/// Takes tokens, whole brackets at a time, until one at this depth is a kind `stop` accepts, or
/// the script ends.
fn skip_inside(p: &mut Parser<'_>, stop: impl Fn(SyntaxKind) -> bool) -> Result<(), Stuck> {
    let mut depth: usize = 0;
    while let Some(kind) = p.nth(0)? {
        if depth == 0 && stop(kind) {
            break;
        }
        if kind.closing_bracket().is_some() {
            depth = depth.saturating_add(1);
        } else if kind.opening_bracket().is_some() {
            depth = depth.saturating_sub(1);
        }
        p.bump();
    }
    Ok(())
}

/// Completes `marker` as a `kind` if the rule took a token since `from`, its
/// [`position`](Parser::position) when the marker was opened, and abandons it otherwise, so the
/// tree has no empty node for a part that's missing.
pub(super) fn complete_if_any(
    p: &mut Parser<'_>,
    marker: Marker,
    from: usize,
    kind: SyntaxKind,
) -> Option<CompletedMarker> {
    if p.position() == from {
        marker.abandon(p);
        return None;
    }
    Some(marker.complete(p, kind))
}

/// The span from `start` to the end of the last token taken, for an error to quote what the parser
/// just read.
pub(super) fn read_since(p: &Parser<'_>, start: u32) -> Span {
    let end = p.last().map_or(start, |last| last.end.max(start));
    Span::new(start, end)
}
