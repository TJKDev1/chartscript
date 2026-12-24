//! `value_when` (BUILTINS.md §9), which keeps values of any type, so ChartScript has it and not the engine
//! (ADR 0012).
//!
//! It keeps them in rings, as history does. The place of a value in its ring counts the bars where the condition
//! held, not all bars.

use crate::ir::Address;
use crate::registers::{Num, Registers, Size};

/// A call of `value_when`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MomentsStep {
    /// The size of its `src`, and of what it gives.
    pub(crate) size: Size,
    /// Its `occurrence:`, a constant in each copy.
    pub(crate) occurrence: Num<Address>,
    /// Where its `cond` is, and right after it its `src`.
    pub(crate) args: Registers<Address>,
    pub(crate) to: Registers<Address>,
}

/// The values that one copy of a call keeps: those of the last `occurrence + 1` bars where its condition held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Moments {
    pub(crate) occurrence: u32,
    /// The ring of its numbers and that of its words, if it has any.
    pub(crate) nums: Option<u32>,
    pub(crate) words: Option<u32>,
}

impl Moments {
    /// How far back the value is, counted in bars where the condition held from this bar on. `holds` says
    /// whether it holds on this one.
    pub(crate) const fn back(self, holds: bool) -> u32 {
        if holds {
            self.occurrence
        } else {
            self.occurrence.saturating_add(1)
        }
    }

    /// How many values its rings hold.
    pub(crate) const fn kept(occurrence: u32) -> u32 {
        occurrence.saturating_add(1)
    }
}
