//! Where a statement or a call may go: effects, outputs, `when`, `state`, stateful calls and calls
//! of a function from itself (LANGUAGE.md §8 and §9; GRAMMAR.md §5, "Where things may appear"
//! and "Effects and state").
//!
//! [`check_placement`] walks the tree once, in source order, after [`check_history`]. It checks:
//!
//! - that effects, such as `alert` and `enter`, are inside `when`, and outputs, such as `plot`, at
//!   the top level, outside every block, and that a function calls neither (BUILTINS.md §13 and
//!   §14);
//! - that `when` is at the top level, and `state` outside `if`, `when` and `for` blocks
//!   (GRAMMAR.md §5);
//! - that no function calls itself. A function's name is visible from its `fn` on, so it can only
//!   call those declared above it, and [`resolve_names`] already reports a call of one below: two
//!   functions can't call each other;
//! - that every stateful call runs on every bar: not inside an `if` or `when` block, a branch of an
//!   `if` expression, an `else if` condition (ADR 0021), the right side of `and` or `or`, or a
//!   `for` whose bounds aren't constants (LANGUAGE.md §9). A read of a computed value's history,
//!   such as `(a + b)[1]`, counts as a stateful call, and so does a call of a stateful function:
//!   one that declares `state`, calls something stateful, or reads the history of a parameter, of
//!   its own `let` or `state`, or of a computed value (ADR 0003, ADR 0006);
//! - that `all` goes only in `exit(all)`, and `live` nowhere (BUILTINS.md §3);
//! - that `enter`, `exit`, `cancel`, `position` and `equity`, the built-ins for strategies only,
//!   are in a strategy, not in an indicator or a library (BUILTINS.md §14 and §15). One of them
//!   elsewhere gets that error alone, not the one for an effect outside `when` too.
//!
//! It's a pass of its own because it needs what the earlier passes found: [`resolve_names`] says
//! which built-in or function each call is, and [`check_history`] which reads are of a computed
//! value. Functions are declared above their calls, so by the time the walk meets a call, it has
//! walked the function's body and knows whether it's stateful. One walk in source order is enough.
//! A `for` whose bounds read a function's parameters counts as having constant bounds here, and
//! [`check_constants`] checks that every call passes a constant for them (ADR 0006).
//!
//! The result is [`Placement`]: the errors, and for the compiler each stateful call, each stateful
//! function and each `for` that holds a stateful call. The compiler gives each call its own state
//! and unrolls those loops ([ADR 0014](../../docs/adr/0014-the-vm.md), "Compiling").
//!
//! A call of a library's function isn't checked here: the checker doesn't read the library yet
//! (#41).
//!
//! The walk keeps an explicit stack, one entry per node open, so a script at the nesting limit
//! needs no deep native stack.
//!
//! [`check_constants`]: crate::check_constants
//! [`check_history`]: crate::check_history
//! [`resolve_names`]: crate::resolve_names

mod walker;

use alloc::vec::Vec;

use chartscript_syntax::{NodeId, SyntaxTree};

use crate::builtins::Builtin;
use crate::errors::CheckError;
use crate::history::History;
use crate::names::{DeclarationId, Names};

/// Checks where each statement and call in `tree` goes, given its names `names` and its reads of
/// history `history` (LANGUAGE.md §8 and §9).
///
/// At most [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS) errors are kept, in source order, and
/// the rest are counted.
#[must_use]
pub fn check_placement(tree: &SyntaxTree, names: &Names, history: &History) -> Placement {
    walker::Walker::new(tree, names, history).run()
}

/// What keeps state in a script, and the errors in where its statements and calls go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// In node order.
    stateful_calls: Vec<StatefulCall>,
    /// Sorted.
    stateful_functions: Vec<DeclarationId>,
    /// The `ForStmt` nodes, sorted.
    unrolled_loops: Vec<NodeId>,
    /// In source order, at most `MAX_ERRORS`.
    errors: Vec<CheckError>,
    more_errors: usize,
}

impl Placement {
    /// Every stateful call and every read of a computed value's history, in the order of their
    /// nodes. Each keeps its own state (LANGUAGE.md §9).
    #[must_use]
    pub fn stateful_calls(&self) -> &[StatefulCall] {
        &self.stateful_calls
    }

    /// Whether the function `id` is stateful: it declares `state`, calls something stateful, or
    /// reads the history of a parameter, of its own `let` or `state`, or of a computed value
    /// (ADR 0006).
    #[must_use]
    pub fn is_stateful(&self, id: DeclarationId) -> bool {
        self.stateful_functions.binary_search(&id).is_ok()
    }

    /// The `ForStmt` of each `for` over a range with constant bounds whose body holds a stateful
    /// call, in node order. The compiler unrolls them, one copy of the body per pass
    /// ([ADR 0014](../../docs/adr/0014-the-vm.md), "Compiling").
    #[must_use]
    pub fn unrolled_loops(&self) -> &[NodeId] {
        &self.unrolled_loops
    }

    /// The errors, in source order: the first [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS).
    #[must_use]
    pub fn errors(&self) -> &[CheckError] {
        &self.errors
    }

    /// How many errors past the first [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS) were left
    /// out.
    #[must_use]
    pub const fn more_errors(&self) -> usize {
        self.more_errors
    }
}

/// A call that keeps state, or a read of a computed value's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct StatefulCall {
    /// The `CallSuffix` of a call, or the `IndexSuffix` of a read of history.
    pub node: NodeId,
    /// What keeps the state.
    pub kind: StatefulKind,
}

/// What a [`StatefulCall`] calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum StatefulKind {
    /// A stateful built-in, such as `ema`, which holds a kernel (ADR 0012).
    Builtin(&'static Builtin),
    /// A stateful function the script declares.
    Function(DeclarationId),
    /// A read of a computed value's history, such as `(a + b)[1]`, which keeps a ring of its own
    /// (ADR 0003).
    ComputedHistory,
}
