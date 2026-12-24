//! Which alerts and orders have fired on the bar, so that each fires once however many runs the bar has
//! (LANGUAGE.md §8).

use alloc::vec;
use alloc::vec::Vec;

/// What each statement that fires has done.
#[derive(Clone, Debug)]
pub(super) struct Firing {
    /// The bar that each last fired on. A run that fails takes back what it wrote here.
    last: Vec<Option<usize>>,
    /// The statements that the most recent run fired, in the order it got to them.
    fired: Vec<u32>,
}

impl Firing {
    /// For `count` statements, none of which has fired.
    pub(super) fn new(count: usize) -> Self {
        Self {
            last: vec![None; count],
            // Each fires at most once in a run, so this is all the room it needs.
            fired: Vec::with_capacity(count),
        }
    }

    /// Goes back to before the first bar.
    pub(super) fn clear(&mut self) {
        self.last.fill(None);
        self.fired.clear();
    }

    /// Starts a run.
    pub(super) fn start(&mut self) {
        self.fired.clear();
    }

    /// Fires `statement` on the bar `bar`, and says whether it hadn't fired on it before.
    pub(super) fn fire(&mut self, statement: u32, bar: usize) -> bool {
        let index = usize::try_from(statement).unwrap_or(usize::MAX);
        let Some(last) = self.last.get_mut(index).filter(|last| **last != Some(bar)) else {
            return false;
        };
        *last = Some(bar);
        self.fired.push(statement);
        true
    }

    /// Takes back what the most recent run fired, which failed.
    pub(super) fn take_back(&mut self) {
        for statement in self.fired.drain(..) {
            let index = usize::try_from(statement).unwrap_or(usize::MAX);
            if let Some(last) = self.last.get_mut(index) {
                *last = None;
            }
        }
    }

    /// The statements that the most recent run fired.
    pub(super) fn fired(&self) -> &[u32] {
        &self.fired
    }
}
