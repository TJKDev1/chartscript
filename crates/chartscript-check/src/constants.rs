//! Constants: the arguments that must be constants, their values, and the inputs passed as them
//! (BUILTINS.md §2, §11 and §12; LANGUAGE.md §3 and §9; ADR 0006).
//!
//! [`check_constants`] walks the tree once, in source order, after [`check_placement`]. It checks:
//!
//! - that each argument a built-in takes as a constant is one: its lengths, `offset:`, `hline`'s
//!   price, `fade`'s opacity and `mix`'s share (BUILTINS.md §2), and that `tf` and `symbol:` are a
//!   literal or an input (BUILTINS.md §11);
//! - each such constant's value, worked out with the inputs' defaults: a length is a whole number
//!   in its range, an offset a whole number, and a constant list place or index `x[n]` a whole
//!   number, 0 or more, and not `na` (LANGUAGE.md §3, BUILTINS.md §12);
//! - each input passed as a length, an offset, an index or a place: its `from … to` fits the
//!   range, and its default, `from`, `to` and `step` are whole numbers (BUILTINS.md §2);
//! - that every call passes a constant to a function's parameter that needs one: one that bounds a
//!   `for` the compiler unrolls, or sets a built-in's constant argument, directly or through the
//!   functions it calls, and that a constant passed on unchanged as a length is in its range
//!   (ADR 0006).
//!
//! A constant is a literal, an input whose default isn't a series, a parameter that every call
//! passes one for, or `+`, `-`, `*`, `/`, `mod`, a leading `-` and brackets on them. Everywhere
//! but a loop's bounds, a `let` that holds a constant and that no statement assigns counts too,
//! so a Pine port's `length = 14` then `ema(close, length)` needs no input. `tf` and `symbol:`
//! take only a literal or an input. The evaluator is [`fold`], which [`check_placement`] shares
//! for loop bounds.
//!
//! The result is [`Constants`]: each constant argument, index and place with its value for the
//! compiler, which reserves every window before the first bar, the range each input gets in the
//! settings window, and the errors ([ADR 0014](../../docs/adr/0014-the-vm.md), "Compiling").
//!
//! A parameter used as an index or a list place, and one passed on as a length through
//! arithmetic, as in `f(n * 2)`, is checked here only for being a constant. The compiler checks
//! its value in each copy of the function it makes (ADR 0006, ADR 0014).
//!
//! The walk keeps an explicit stack, one entry per node open, so a script at the nesting limit
//! needs no deep native stack.
//!
//! [`check_placement`]: crate::check_placement

pub(crate) mod fold;
mod walker;

use alloc::vec::Vec;

use chartscript_syntax::{NodeId, SyntaxTree};

use crate::errors::CheckError;
use crate::history::History;
use crate::names::{DeclarationId, Names};
use crate::placement::Placement;
use crate::types::Types;

/// Checks the constants in `tree`, given what the earlier passes found: its names `names`, its
/// types `types`, its reads of history `history` and the loops `placement` unrolls.
///
/// At most [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS) errors are kept, in source order, and
/// the rest are counted.
#[must_use]
pub fn check_constants(
    tree: &SyntaxTree,
    names: &Names,
    types: &Types,
    history: &History,
    placement: &Placement,
) -> Constants {
    walker::Walker::new(tree, names, types, history, placement).run()
}

/// A script's constants, and the errors in them.
#[derive(Clone, Debug, PartialEq)]
pub struct Constants {
    /// In node order.
    values: Vec<FoldedConstant>,
    /// Sorted by declaration.
    input_limits: Vec<(DeclarationId, InputLimits)>,
    /// In source order, at most `MAX_ERRORS`.
    errors: Vec<CheckError>,
    more_errors: usize,
}

impl Constants {
    /// Every constant the script passes where one is needed, in the order of their nodes: each
    /// constant argument of a built-in or a function's parameter that needs one, and each constant
    /// index `x[n]` and list place that isn't a number written out.
    #[must_use]
    pub fn values(&self) -> &[FoldedConstant] {
        &self.values
    }

    /// The value of the constant expression `node`, if it's in [`values`](Self::values).
    #[must_use]
    pub fn value_of(&self, node: NodeId) -> Option<Folded> {
        let found = self.values.binary_search_by_key(&node, |value| value.node);
        found
            .ok()
            .and_then(|index| self.values.get(index))
            .map(|value| value.value)
    }

    /// The whole numbers the input `id` takes because it's passed as a length, an offset, an
    /// index or a place, or `None` if it's passed as none (BUILTINS.md §2). The settings window
    /// gives it this range, or its own `from … to` within it.
    #[must_use]
    pub fn input_limits(&self, id: DeclarationId) -> Option<InputLimits> {
        let found = self
            .input_limits
            .binary_search_by_key(&id, |(input, _)| *input);
        found
            .ok()
            .and_then(|index| self.input_limits.get(index))
            .map(|(_, limits)| *limits)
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

/// A constant expression and its value.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FoldedConstant {
    /// The expression: an argument's value or an index.
    pub node: NodeId,
    /// Its value.
    pub value: Folded,
}

/// A constant's value, as far as the checker can work it out.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Folded {
    /// A finite number worked out from literals alone, the same for every setting.
    Number(f64),
    /// `na`, from literals alone, or a result that isn't finite (ADR 0013).
    Na,
    /// A constant that isn't a number, such as `1d`, which the compiler reads as written.
    Written,
    /// A value worked out from the inputs. The compiler works it out with the node's settings,
    /// and checks it before it reserves anything (BUILTINS.md §2).
    Settings,
    /// A value worked out from a function's parameters, which the compiler works out in each copy
    /// of the function (ADR 0006).
    Parameters,
}

/// The whole numbers an input passed as a length, an offset, an index or a place takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct InputLimits {
    /// The least, or `None` for an offset, which takes any whole number.
    pub from: Option<u32>,
    /// The most, or `None` for an index or a place, which have no most.
    pub to: Option<u32>,
}
