//! The checker's warnings: what's legal but likely a mistake or hard to read. A warning never
//! stops a script from compiling. LANGUAGE.md §12 lists them, with the ones that come later.
//!
//! The one [`check`](crate::check) finds is ADR 0004's: a call that uses one word both for a name
//! the script declares and for a built-in constant, as `plot(line, "Line", kind: line)` does after
//! `let line = hl2`.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use core::fmt;

use chartscript_syntax::ast::{AstNode, NameExpr, PostfixExpr, Suffix};
use chartscript_syntax::{NodeId, Span, SyntaxNode, SyntaxTree};

use crate::builtins::Builtin;
use crate::errors::constant_type_name;
use crate::kept::{KeptFirst, Reported};
use crate::names::{Names, Resolution};
use crate::types::Types;
use crate::walk::{Visitor, is_skipped, walk};
use crate::work::Counted as _;

/// The most warnings a script reports, apart from its errors; the rest are counted
/// (GRAMMAR.md §7, "How many errors").
pub const MAX_WARNINGS: usize = 100;

/// A warning the checker found: where it is and what's likely wrong.
///
/// [`message`](Self::message) gives the text a user sees after the line and column, in the
/// language's words.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CheckWarning {
    /// The source the warning points at.
    pub span: Span,
    /// What's likely wrong.
    pub kind: CheckWarningKind,
}

impl CheckWarning {
    /// The warning's message, in the language's words. It quotes `source`, the script the
    /// warning was found in.
    #[must_use]
    pub fn message<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        WarningMessage {
            warning: self,
            source,
        }
    }
}

impl Reported for CheckWarning {
    const MOST: usize = MAX_WARNINGS;

    fn span(&self) -> Span {
        self.span
    }
}

/// What a [`CheckWarning`] is about.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CheckWarningKind {
    /// A name that means the script's own declaration here, and a built-in constant elsewhere in
    /// the same call, where the place's type picks the constant (ADR 0004).
    NameIsAlsoConstant {
        /// The constant the other use means.
        builtin: &'static Builtin,
        /// The first use in the call that means the constant, so an editor can show both.
        constant: Span,
    },
}

/// A [`CheckWarning`]'s message, with the source it quotes.
struct WarningMessage<'a> {
    warning: &'a CheckWarning,
    source: &'a str,
}

impl fmt::Display for WarningMessage<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.warning.span.text(self.source);
        match &self.warning.kind {
            CheckWarningKind::NameIsAlsoConstant { builtin, .. } => write!(
                f,
                "`{name}` means two things in this call: here it's the `{name}` this script \
                 declares, and elsewhere the built-in {} ({}); rename the script's `{name}`",
                constant_type_name(builtin),
                builtin.doc
            ),
        }
    }
}

/// Finds the warnings in `tree`, given its names `names` and its types `types`: the first
/// [`MAX_WARNINGS`] in source order, and how many more there were.
pub(crate) fn find_warnings(
    tree: &SyntaxTree,
    names: &Names,
    types: &Types,
) -> (Vec<CheckWarning>, usize) {
    let mut walker = Walker {
        tree,
        names,
        types,
        call: None,
        uses: BTreeMap::new(),
        warnings: KeptFirst::default(),
    };
    walk(tree.root(), &mut walker);
    walker.warnings.into_sorted()
}

/// The walk that finds warnings, in source order.
struct Walker<'a> {
    tree: &'a SyntaxTree,
    names: &'a Names,
    types: &'a Types,
    /// The outermost expression open that holds a call, with what it calls: `plot(…)` or
    /// `xs.push(…)`. The calls in its arguments belong to it, because they're read together.
    call: Option<NodeId>,
    /// How that call uses each name.
    uses: BTreeMap<&'a str, Uses>,
    warnings: KeptFirst<CheckWarning>,
}

/// How a call uses one name.
#[derive(Clone, Copy, Debug, Default)]
struct Uses {
    /// The first use that means the script's declaration.
    declared: Option<Span>,
    /// The first use that means a constant, and the constant.
    constant: Option<(Span, &'static Builtin)>,
}

impl<'a> Visitor<'a> for Walker<'a> {
    fn enter(&mut self, node: SyntaxNode<'a>, _parent: SyntaxNode<'a>) -> bool {
        if is_skipped(self.tree, node) {
            return false;
        }
        if PostfixExpr::cast(node).is_some_and(holds_call) {
            self.call.get_or_insert(node.id());
        } else if let Some(name) = NameExpr::cast(node) {
            self.note(name);
        }
        true
    }

    /// Closes the outermost call, with a warning for each name it uses both ways.
    fn leave(&mut self, node: SyntaxNode<'a>) {
        if self.call != Some(node.id()) {
            return;
        }
        self.call = None;
        for uses in core::mem::take(&mut self.uses).into_values() {
            if let (Some(span), Some((constant, builtin))) = (uses.declared, uses.constant) {
                self.warnings.push(CheckWarning {
                    span,
                    kind: CheckWarningKind::NameIsAlsoConstant { builtin, constant },
                });
            }
        }
    }
}

impl<'a> Walker<'a> {
    /// Notes what the name `name` means, if it's in a call.
    fn note(&mut self, name: NameExpr<'a>) {
        if self.call.is_none() {
            return;
        }
        let node = name.syntax();
        let span = node.span();
        let text = span.text(self.tree.source());
        if let Some(builtin) = self.types.constant(node.id()) {
            let uses = self.uses.entry(text).or_default();
            uses.constant.get_or_insert((span, builtin));
        } else if let Some(Resolution::Declared(_)) = self.names.resolution(node.id()) {
            let uses = self.uses.entry(text).or_default();
            uses.declared.get_or_insert(span);
        }
    }
}

/// Whether one of `postfix`'s suffixes is a call.
fn holds_call(postfix: PostfixExpr<'_>) -> bool {
    postfix
        .suffixes()
        .counted()
        .any(|suffix| matches!(suffix, Suffix::Call(_)))
}
