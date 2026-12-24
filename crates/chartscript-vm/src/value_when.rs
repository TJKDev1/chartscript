//! `value_when` (BUILTINS.md §9), which keeps values of any type, so ChartScript has it and not the engine
//! (ADR 0012).
//!
//! It keeps them in rings, as history does. The place of a value in its ring counts the bars where the condition
//! held, not all bars.

/// The values that one copy of a call keeps: those of the last `occurrence + 1` bars where its condition held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ValueWhenCall {
    pub(crate) occurrence: u32,
    /// The ring of its numbers and that of its words, if it has any.
    pub(crate) nums: Option<u32>,
    pub(crate) words: Option<u32>,
}

impl ValueWhenCall {
    /// How many places before the next free one in its rings the value is. If the condition `holds` on this bar,
    /// the bar takes that place, so 0 is its own `src`. If not, the most recent value is 1 back.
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
