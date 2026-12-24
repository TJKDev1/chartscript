//! A value and the calls, fields and indexes after it, as in `xs.at(0).price[1]`.

use alloc::vec::Vec;

use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode as _, Expr, PostfixExpr, Suffix};

use super::inputs::without_brackets;

/// A postfix expression without the brackets in it. Brackets change nothing and cost nothing (ADR 0023), so
/// `(p[1]).price` is `p[1].price`, which copies one field.
pub(super) struct Chain<'a> {
    /// What it starts with, which isn't a postfix expression itself.
    pub(super) base: Expr<'a>,
    pub(super) links: Vec<Link<'a>>,
}

/// A call, a field or an index in a [`Chain`].
#[derive(Clone, Copy)]
pub(super) struct Link<'a> {
    pub(super) suffix: Suffix<'a>,
    /// The expression that it ends.
    pub(super) span: Span,
}

impl<'a> Chain<'a> {
    pub(super) fn of(postfix: PostfixExpr<'a>) -> Option<Self> {
        // The outermost first.
        let mut parts = Vec::from([postfix]);
        let mut base = without_brackets(postfix.base()?)?;
        while let Expr::Postfix(inner) = base {
            parts.push(inner);
            base = without_brackets(inner.base()?)?;
        }
        let mut links = Vec::new();
        for part in parts.into_iter().rev() {
            let start = part.syntax().span().start;
            links.extend(part.suffixes().map(|suffix| Link {
                suffix,
                span: Span::new(start, suffix.syntax().span().end),
            }));
        }
        Some(Self { base, links })
    }

    /// The first suffix.
    pub(super) fn first(&self) -> Option<Suffix<'a>> {
        self.links.first().map(|link| link.suffix)
    }
}
