//! The walk over a tree that the passes share, and which nodes they skip. The type checker follows
//! the typed views with recursion for types, because it needs each value's type before what's around
//! it, and uses this walk only for the lengths of texts.

use alloc::vec::Vec;

use chartscript_syntax::{Children, NodeId, SyntaxKind, SyntaxNode, SyntaxTree};

use crate::work::count_steps;

/// A pass that handles each node on the way in, before its children, and on the way out.
pub(crate) trait Visitor<'a> {
    /// Handles `node`, a child of `parent`, before its children, and says whether to walk into
    /// them. A node it doesn't walk into isn't left either.
    fn enter(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) -> bool;

    /// Handles `node` after its children.
    fn leave(&mut self, node: SyntaxNode<'a>);
}

/// Walks the tree under `root` in source order. The root is left but not entered: a pass sets up
/// for it before the walk. The resolver opens the script's scope there, and `leave` closes it.
///
/// It keeps an explicit stack, one entry per node open, so a script at the nesting limit needs no
/// deep native stack.
#[cfg_attr(test, track_caller)]
pub(crate) fn walk<'a>(root: SyntaxNode<'a>, visitor: &mut impl Visitor<'a>) {
    let mut open: Vec<(SyntaxNode<'a>, Children<'a>)> = Vec::from([(root, root.children())]);
    while let Some((entry, children)) = open.last_mut() {
        count_steps(1);
        let node = *entry;
        if let Some(child) = children.next() {
            if visitor.enter(child, node) {
                open.push((child, child.children()));
            }
        } else {
            open.pop();
            visitor.leave(node);
        }
    }
}

/// Whether `node` is a statement that holds a syntax error (ADR 0015, "Errors and recovery").
#[cfg_attr(test, track_caller)]
pub(crate) fn is_broken(tree: &SyntaxTree, node: NodeId) -> bool {
    count_steps(1);
    tree.broken_statements().binary_search(&node).is_ok()
}

/// Whether a pass skips `node`: a statement that holds a syntax error, or what the parser couldn't
/// read.
pub(crate) fn is_skipped(tree: &SyntaxTree, node: SyntaxNode<'_>) -> bool {
    node.kind() == SyntaxKind::Error || is_broken(tree, node.id())
}

/// Whether a node of `kind` is written out: a header, or a part of an input (LANGUAGE.md §2 and §6). The
/// type checker gives the error of what isn't, so no other pass looks inside. Only the check of text lengths
/// does.
pub(crate) const fn is_written_out(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::IndicatorHeader
            | SyntaxKind::StrategyHeader
            | SyntaxKind::LibraryHeader
            | SyntaxKind::InputDefault
            | SyntaxKind::InputFrom
            | SyntaxKind::InputTo
            | SyntaxKind::InputStep
            | SyntaxKind::InputChoices
    )
}
