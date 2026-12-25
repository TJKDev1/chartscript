//! Which alerts and orders have fired on the bar, so that each fires once however many runs the bar has
//! (LANGUAGE.md §8).

use alloc::vec;
use alloc::vec::Vec;

use crate::texts::SharedText;

/// What each signal that fires has done.
#[derive(Clone, Debug)]
pub(super) struct Firing {
    /// The bar that each last fired on. A run that fails takes back what it wrote here.
    last: Vec<Option<usize>>,
    /// The signals that the most recent run fired, in the order it got to them, each with its message, which is empty for
    /// an order.
    fired: Vec<(u32, SharedText)>,
}

impl Firing {
    /// For `count` signals, none of which has fired.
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

    /// Fires `signal` on `bar` with `message` unless it already has, and says whether it did.
    pub(super) fn fire(&mut self, signal: u32, bar: usize, message: &SharedText) -> bool {
        let index = usize::try_from(signal).unwrap_or(usize::MAX);
        let Some(last) = self.last.get_mut(index).filter(|last| **last != Some(bar)) else {
            return false;
        };
        *last = Some(bar);
        self.fired.push((signal, message.clone()));
        true
    }

    /// Takes back what the most recent run fired, which failed.
    pub(super) fn take_back(&mut self) {
        for (signal, _) in self.fired.drain(..) {
            let index = usize::try_from(signal).unwrap_or(usize::MAX);
            if let Some(last) = self.last.get_mut(index) {
                *last = None;
            }
        }
    }

    /// The signals that the most recent run fired, each with its message.
    pub(super) fn fired(&self) -> impl Iterator<Item = (u32, &str)> + '_ {
        self.fired
            .iter()
            .map(|(signal, message)| (*signal, message.as_str()))
    }
}
