//! What an expression is as written, through any brackets: a plain name, a bare `na`, or Pine's
//! `nz(…)`. The passes share these, so they agree on what counts as each. And what a text holds.
//!
//! Each is a loop, so brackets nested to the limit need no deep native stack.

use alloc::string::String;
use core::ops::Neg as _;

use chartscript_syntax::SyntaxKind;
use chartscript_syntax::ast::{AstNode as _, Expr, NameExpr, PostfixExpr, Suffix, UnaryOp};

use crate::work::count_steps;

/// The name `value` is, in brackets or not: `x` and `(x)`, but not `x.a` or `-x`.
///
/// A read of history on a plain name reads the history of what the name means, so `(x)[1]` is
/// `x[1]`.
pub(crate) fn plain_name(value: Expr<'_>) -> Option<NameExpr<'_>> {
    let mut expr = value;
    loop {
        match expr {
            Expr::Paren(paren) => expr = paren.expr()?,
            Expr::Name(name) => return Some(name),
            Expr::Binary(_)
            | Expr::Unary(_)
            | Expr::IsNa(_)
            | Expr::If(_)
            | Expr::Postfix(_)
            | Expr::Literal(_)
            | Expr::Text(_)
            | _ => return None,
        }
    }
}

/// Whether `expr` is a literal other than `na`, or `-` before a number literal.
pub(crate) fn is_literal(expr: Expr<'_>) -> bool {
    match expr {
        Expr::Literal(literal) => literal
            .token()
            .is_some_and(|token| token.kind() != SyntaxKind::NaKw),
        Expr::Unary(unary) => {
            unary.op() == Some(UnaryOp::Negate) && unary.operand().is_some_and(is_literal)
        }
        Expr::Binary(_)
        | Expr::IsNa(_)
        | Expr::If(_)
        | Expr::Postfix(_)
        | Expr::Paren(_)
        | Expr::Name(_)
        | Expr::Text(_)
        | _ => false,
    }
}

/// The number `expr` is, if it's a number literal or `-` before one: 0.25 for `25%`.
pub(crate) fn written_number(expr: Expr<'_>) -> Option<f64> {
    match expr {
        Expr::Literal(literal) => literal.number(),
        Expr::Unary(unary) if unary.op() == Some(UnaryOp::Negate) => {
            unary.operand().and_then(written_number).map(f64::neg)
        }
        Expr::Binary(_)
        | Expr::Unary(_)
        | Expr::IsNa(_)
        | Expr::If(_)
        | Expr::Postfix(_)
        | Expr::Paren(_)
        | Expr::Name(_)
        | Expr::Text(_)
        | _ => None,
    }
}

/// How a bare `na` is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BareNa {
    /// `na` or `(na)`, which has no type until something fixes it.
    Plain,
    /// `-na`, which `-` makes a number.
    Negated,
}

/// How `value` writes `na` and nothing else, in brackets or after `-`, if it does.
pub(crate) fn bare_na(value: Expr<'_>) -> Option<BareNa> {
    let mut expr = value;
    let mut written = BareNa::Plain;
    loop {
        expr = match expr {
            Expr::Paren(paren) => paren.expr()?,
            Expr::Unary(unary) if unary.op() == Some(UnaryOp::Negate) => {
                written = BareNa::Negated;
                unary.operand()?
            }
            Expr::Literal(literal) => {
                let token = literal.token()?;
                return (token.kind() == SyntaxKind::NaKw).then_some(written);
            }
            Expr::Binary(_)
            | Expr::Unary(_)
            | Expr::IsNa(_)
            | Expr::If(_)
            | Expr::Postfix(_)
            | Expr::Name(_)
            | Expr::Text(_)
            | _ => return None,
        };
    }
}

/// The name `nz` that `postfix` calls, if it's Pine's `nz(…)`, which ChartScript writes `x ?? 0`
/// (LANGUAGE.md §5). The type checker gives its error, with the fix, when the script declares no
/// `nz`.
pub(crate) fn pine_nz_callee(postfix: PostfixExpr<'_>) -> Option<NameExpr<'_>> {
    let Some(Expr::Name(name)) = postfix.base() else {
        return None;
    };
    let called = matches!(postfix.suffixes().next(), Some(Suffix::Call(_)));
    (called && name.name()?.text() == "nz").then_some(name)
}

/// The characters of the text `value` is, in brackets or not, or `None` if it's anything else or has
/// a `{…}` in it.
pub(crate) fn literal_text(value: Expr<'_>) -> Option<String> {
    let mut expr = value;
    loop {
        match expr {
            Expr::Paren(paren) => expr = paren.expr()?,
            Expr::Text(text) => {
                count_steps(text.syntax().text().len());
                return text.value();
            }
            Expr::Binary(_)
            | Expr::Unary(_)
            | Expr::IsNa(_)
            | Expr::If(_)
            | Expr::Postfix(_)
            | Expr::Name(_)
            | Expr::Literal(_)
            | _ => return None,
        }
    }
}
