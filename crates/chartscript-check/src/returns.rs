//! Where a function may end early: each `return` inside an `if` or a `for` (ADR 0026). Code after
//! one doesn't run on every bar, so, like code in a block, it can't hold a stateful call or declare
//! a `state`.

use alloc::vec::Vec;

use chartscript_syntax::{NodeId, SyntaxKind, SyntaxNode, SyntaxTree};

use crate::errors::Keyword;
use crate::walk::{Visitor, is_skipped, walk};
use crate::work::count_steps;

/// Every `return` in a script's functions that's inside an `if` or a `for`.
#[derive(Debug)]
pub(crate) struct EarlyReturns<'a> {
    tree: &'a SyntaxTree,
    /// In node order.
    returns: Vec<EarlyReturn>,
    /// The function the walk is in. One outside a function has an error of its own.
    function: Option<NodeId>,
    /// The outermost `if` or `for` the walk is in.
    outermost: Option<Outermost>,
}

/// A `return` inside an `if` or a `for`.
#[derive(Clone, Copy, Debug)]
struct EarlyReturn {
    node: NodeId,
    outermost: Outermost,
}

/// The outermost `if` or `for` statement around a `return`, with every branch of the `if`.
#[derive(Clone, Copy, Debug)]
struct Outermost {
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
            function: None,
            outermost: None,
        };
        walk(tree.root(), &mut found);
        found
    }

    /// The keyword of the outermost `if` or `for` around the first early return in `function`, if
    /// `node`, in the same function, comes after that statement. Another branch of the same `if`
    /// isn't after it.
    pub(crate) fn block_before(&self, function: NodeId, node: NodeId) -> Option<Keyword> {
        // If `function` has no early return, this finds one in a later function. Its statement ends
        // after `node`, so the answer is still `None`.
        let first = self.first_after(function)?;
        (self.end(first.outermost.node) <= node.get()).then_some(first.outermost.keyword)
    }

    /// Whether `node` has an early return inside it.
    pub(crate) fn any_in(&self, node: NodeId) -> bool {
        self.first_after(node)
            .is_some_and(|first| (node.get()..self.end(node)).contains(&first.node.get()))
    }

    /// The first early return after the node `node` starts.
    #[cfg_attr(test, track_caller)]
    fn first_after(&self, node: NodeId) -> Option<EarlyReturn> {
        count_steps(1);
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

    /// Notes that the walk enters the `if` or `for` `node`, unless it's in one already.
    fn open(&mut self, node: SyntaxNode<'a>, keyword: Keyword) {
        self.outermost.get_or_insert(Outermost {
            node: node.id(),
            keyword,
        });
    }
}

impl<'a> Visitor<'a> for EarlyReturns<'a> {
    fn enter(&mut self, node: SyntaxNode<'a>, _parent: SyntaxNode<'a>) -> bool {
        if is_skipped(self.tree, node) {
            return false;
        }
        let kind = node.kind();
        if kind == SyntaxKind::FnDecl {
            self.function = Some(node.id());
        } else if kind == SyntaxKind::IfStmt {
            self.open(node, Keyword::If);
        } else if kind == SyntaxKind::ForStmt {
            self.open(node, Keyword::For);
        } else if kind == SyntaxKind::ReturnStmt
            && self.function.is_some()
            && let Some(outermost) = self.outermost
        {
            self.returns.push(EarlyReturn {
                node: node.id(),
                outermost,
            });
        }
        true
    }

    fn leave(&mut self, node: SyntaxNode<'a>) {
        if self.function == Some(node.id()) {
            self.function = None;
        } else if self.outermost.is_some_and(|open| open.node == node.id()) {
            self.outermost = None;
        }
    }
}
