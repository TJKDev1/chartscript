//! History and `na`: which values a script reads from earlier bars, how far back, and the errors
//! for reads that can't work (LANGUAGE.md §3, §5 and §6; GRAMMAR.md §5, "History and data").
//!
//! [`check_history`] walks the tree once, in source order, after [`check_types`], whose types
//! decide which values have history. It checks:
//!
//! - every `x[n]` whose `n` is a literal, with or without `-` and brackets: a whole number, 0 or
//!   more, and not `na` (LANGUAGE.md §3). [`check_constants`] checks the other constant indexes,
//!   such as an input or `2 - 3`, which need their values worked out;
//! - that `x` in `x[n]` has history: it isn't a list (LANGUAGE.md §5), a type with no history
//!   such as a timeframe, or a record with a field of one (ADR 0005), a name declared inside an
//!   `if`, `when` or `for` block, or a loop variable (GRAMMAR.md §5);
//! - that no bare read of a `state` comes before the first statement that assigns it, in source
//!   order, and that a `+=` or the like isn't that statement (ADR 0003);
//! - that no comparison has a bare `na` on one side, which is never true for `==` and never false
//!   for `!=` (LANGUAGE.md §5).
//!
//! The result is [`History`]: each read of history, what it reads and how far back, for the
//! compiler that lays out the VM's history rings ([ADR 0014](../../docs/adr/0014-the-vm.md),
//! "Memory"), each `state`'s first assignment, and the errors.
//!
//! A value of an unknown type, a name that resolved to nothing and a statement with a syntax error
//! give no error here, because an earlier pass already gave one.
//!
//! [`check_constants`]: crate::check_constants
//! [`check_types`]: crate::check_types

mod walker;

use alloc::vec::Vec;

use chartscript_syntax::{NodeId, SyntaxTree};

use crate::builtins::Builtin;
use crate::errors::CheckError;
use crate::names::{DeclarationId, Names};
use crate::types::Types;
use crate::work::count_steps;

/// Checks the history reads, `state` reads and `na` comparisons in `tree`, whose names are
/// `names` and types `types` (LANGUAGE.md §5).
///
/// At most [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS) errors are kept, in source order, and
/// the rest are counted.
#[must_use]
pub fn check_history(tree: &SyntaxTree, names: &Names, types: &Types) -> History {
    walker::Walker::new(tree, names, types).run()
}

/// The history a script reads, and the errors in its reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    /// Every read without an error, in node order.
    reads: Vec<HistoryRead>,
    /// How far back each declaration is read at most, by its index.
    depths: Vec<Option<Depth>>,
    /// The first statement that assigns each `state`, by the declaration's index.
    first_assignments: Vec<Option<NodeId>>,
    /// In source order, at most `MAX_ERRORS`.
    errors: Vec<CheckError>,
    more_errors: usize,
}

impl History {
    /// Every read of history without an error, `x[n]`, in the order of their `[…]` nodes, which
    /// is source order.
    #[must_use]
    pub fn reads(&self) -> &[HistoryRead] {
        &self.reads
    }

    /// How far back the declaration `id` is read at most, by a name or a field of it, or `None` if
    /// nothing reads its history. A read with a computed index makes it [`Depth::Computed`].
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn depth_of(&self, id: DeclarationId) -> Option<Depth> {
        count_steps(1);
        self.depths.get(id.index()).copied().flatten()
    }

    /// The `AssignStmt` that first assigns the `state` `id` in source order, or `None` if nothing
    /// assigns it or it isn't a `state` (ADR 0003).
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn first_assignment(&self, id: DeclarationId) -> Option<NodeId> {
        count_steps(1);
        self.first_assignments.get(id.index()).copied().flatten()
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

/// A read of history, `x[n]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct HistoryRead {
    /// The `[n]` suffix node, `IndexSuffix`.
    pub suffix: NodeId,
    /// What it reads the history of.
    pub of: HistoryOf,
    /// How far back.
    pub depth: Depth,
}

/// What a read of history reads the history of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HistoryOf {
    /// A name the script declares, or a field of it, as in `peak[1]` or `daily.close[2]`.
    Declaration(DeclarationId),
    /// A built-in value, as in `close[1]`, which the VM reads from the bars themselves.
    Builtin(&'static Builtin),
    /// Any other value, such as `(a + b)[1]` or `rsi(close, 14)[3]`, which a ring of its own keeps.
    Computed,
}

/// How far back a read of history goes, in bars of the value's own clock: `daily[1].close`, for
/// `let daily = bars(1d)`, is one daily bar back, not one chart bar (ADR 0019).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Depth {
    /// A literal number of bars, any number past [`u32::MAX`] counted as [`u32::MAX`], which no
    /// script has memory for (ADR 0014, "Limits").
    Bars(u32),
    /// An index the script computes. The compiler bounds it by constants where it can, and keeps
    /// 5,000 bars where it can't (ADR 0006).
    Computed,
}
