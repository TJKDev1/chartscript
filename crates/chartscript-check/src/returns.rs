//! Where a function may end early: each `return` inside an `if` or a `for` (ADR 0026). What comes
//! after one doesn't run on every bar, so it can't keep state there, as in a block.

use alloc::vec::Vec;

use chartscript_syntax::{NodeId, SyntaxKind, SyntaxNode, SyntaxTree};

use crate::errors::Keyword;
use crate::walk::{Visitor, block_keyword, is_skipped, walk};

/// Every `return` in a script that's inside an `if` or a `for`.
#[derive(Debug)]
pub(crate) struct EarlyReturns<'a> {
    tree: &'a SyntaxTree,
    /// In node order.
    returns: Vec<EarlyReturn>,
    /// The outermost block the walk is in.
    open: Option<OutermostBlock>,
}

/// A `return` inside a block.
#[derive(Clone, Copy, Debug)]
struct EarlyReturn {
    node: NodeId,
    block: OutermostBlock,
}

/// The outermost `if` or `for` block around a `return`.
#[derive(Clone, Copy, Debug)]
struct OutermostBlock {
    node: NodeId,
    keyword: Keyword,
}

impl<'a> EarlyReturns<'a> {
    /// The early returns of `tree`. A statement with a syntax error counts as none, so it gives no
    /// second error.
    pub(crate) fn of(tree: &'a SyntaxTree) -> Self {
        let mut found = Self {
            tree,
            returns: Vec::new(),
            open: None,
        };
        walk(tree.root(), &mut found);
        found
    }

    /// The outermost block of the first early return in `function` that `node`, in the same
    /// function, comes after, as its keyword. A `node` in that block itself isn't after it.
    pub(crate) fn before(&self, function: NodeId, node: NodeId) -> Option<Keyword> {
        let first = self.first_after(function)?;
        (self.end(first.block.node) <= node.get()).then_some(first.block.keyword)
    }

    /// Whether `node` has an early return inside it.
    pub(crate) fn any_in(&self, node: NodeId) -> bool {
        self.first_after(node)
            .is_some_and(|first| first.node.get() < self.end(node))
    }

    /// The first early return after the node `node` starts.
    fn first_after(&self, node: NodeId) -> Option<EarlyReturn> {
        let next = self.returns.partition_point(|found| found.node <= node);
        self.returns.get(next).copied()
    }

    /// The index just past the last node inside `node`.
    fn end(&self, node: NodeId) -> u32 {
        usize::try_from(node.get())
            .ok()
            .and_then(|index| self.tree.nodes().get(index))
            .map_or(0, |found| found.subtree_end)
    }
}

impl<'a> Visitor<'a> for EarlyReturns<'a> {
    fn enter(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) -> bool {
        if is_skipped(self.tree, node) {
            return false;
        }
        if node.kind() == SyntaxKind::Block
            && let Some(keyword) = block_keyword(parent.kind())
        {
            self.open.get_or_insert(OutermostBlock {
                node: node.id(),
                keyword,
            });
        } else if node.kind() == SyntaxKind::ReturnStmt
            && let Some(block) = self.open
        {
            self.returns.push(EarlyReturn {
                node: node.id(),
                block,
            });
        }
        true
    }

    fn leave(&mut self, node: SyntaxNode<'a>) {
        if self.open.is_some_and(|open| open.node == node.id()) {
            self.open = None;
        }
    }
}
