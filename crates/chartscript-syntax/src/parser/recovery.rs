//! Reporting an error and skipping to where the grammar can read on (GRAMMAR.md §7,
//! "Recovery").
//!
//! Skipping takes whole brackets: the lexer has matched every bracket by the time the parser
//! reads (GRAMMAR.md §7), so a bracket's contents end at its closing bracket, and inside a `(` or
//! `[` no line ends a statement. Skipped tokens go in an `Error` node, so a view never takes one
//! for a part of the node around it. Skipping is a loop, not recursion, so a deep bracket costs
//! no stack.

use super::{Parser, Stuck};
use crate::errors::{Expected, SyntaxError, SyntaxErrorKind};
use crate::token::SyntaxKind;

/// Reports that the grammar needs `what` at the next token, quoting the token before it.
///
/// # Errors
///
/// [`Stuck`], from looking at the next token.
#[cfg_attr(test, track_caller)]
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
#[cfg_attr(test, track_caller)]
pub(super) fn error_here(p: &mut Parser<'_>, kind: SyntaxErrorKind) -> Result<(), Stuck> {
    let span = p.next_span()?;
    p.error(SyntaxError { span, kind });
    Ok(())
}

/// Whether the next token ends a statement: a line end, the `}` of the block it's in, or the end
/// of the script (GRAMMAR.md §7, "Recovery", rule 1).
///
/// # Errors
///
/// [`Stuck`], from looking at the next token.
#[cfg_attr(test, track_caller)]
pub(super) fn at_statement_end(p: &mut Parser<'_>) -> Result<bool, Stuck> {
    Ok(p.nth(0)?.is_none_or(ends_statement))
}

/// Whether a token of `kind` ends a statement at its own depth: a line end or the `}` of its
/// block.
const fn ends_statement(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::Newline | SyntaxKind::CloseBrace)
}

/// Ends a statement: anything before its end is an error, and is skipped. An `else` there has no
/// `if` before it, or follows one's final `else`, and gets a message that says so.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn end_statement(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if at_statement_end(p)? {
        return Ok(());
    }
    if !p.at(SyntaxKind::ElseKw)? {
        expected(p, Expected::LineEnd)?;
    } else if p.after_final_else() {
        error_here(p, SyntaxErrorKind::ElseAfterFinalElse)?;
    } else {
        error_here(p, SyntaxErrorKind::ElseWithoutIf)?;
    }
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
    skip(p, ends_statement)
}

/// Takes a line that reads as no statement into the node open now, rather than an `Error` node
/// of its own: for a line that is an `Error` node already. It takes the line's first token
/// whatever it is, so the parser moves on, then the rest of the statement, as
/// [`skip_to_statement_end`] does. An opening bracket that starts the line is counted like any
/// other, so a line starting with `{` runs to its `}`, line ends and all.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn take_line(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if !p.nth(0)?.is_some_and(opens_bracket) {
        p.bump();
    }
    skip_inside(p, ends_statement)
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
        matches!(kind, SyntaxKind::Comma | SyntaxKind::Newline) || closes_bracket(kind)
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
    skip_inside(p, closes_bracket)?;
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
        if opens_bracket(kind) {
            depth = depth.saturating_add(1);
        } else if closes_bracket(kind) {
            depth = depth.saturating_sub(1);
        }
        p.bump();
    }
    Ok(())
}

/// Whether a token of `kind` opens a bracket: `(`, `[`, `{` or an interpolation's `{`.
fn opens_bracket(kind: SyntaxKind) -> bool {
    kind.closing_bracket().is_some()
}

/// Whether a token of `kind` closes a bracket: `)`, `]`, `}` or an interpolation's `}`.
fn closes_bracket(kind: SyntaxKind) -> bool {
    kind.opening_bracket().is_some()
}
