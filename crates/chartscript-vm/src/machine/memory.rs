//! One file of a machine's memory: its registers, the slots of `state`, and the rings of the series
//! whose history is read (ADR 0014, "Memory").

use alloc::vec::Vec;
use core::iter;

use crate::program::Ring;

/// A value a file holds. Its empty value is what there is before the data (ADR 0005).
pub(super) trait Cell: Copy {
    const EMPTY: Self;
}

impl Cell for f64 {
    const EMPTY: Self = chartscript_maths::NA;
}

impl Cell for u32 {
    const EMPTY: Self = 0;
}

#[derive(Clone, Debug)]
pub(super) struct File<V> {
    registers: Vec<V>,
    /// What the last closed bar left of each `state`. Only a run that closes its bar writes here, and
    /// the first bar's runs, which start each `state`.
    slots: Vec<V>,
    /// The earlier values of every series, each in its own part ([`Ring`]). Only a run that closes
    /// its bar writes here.
    rings: Vec<V>,
}

/// The bar a read of history is on, and how far back it goes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Reach {
    /// The row of the bar.
    pub(super) bar: usize,
    /// Bars back, at least 1.
    pub(super) back: u32,
}

impl<V: Cell> File<V> {
    /// An empty file with this many registers and slots, and room for `rings`.
    pub(super) fn new(registers: u32, slots: u32, rings: &[Ring]) -> Self {
        let empty = |count: usize| iter::repeat_n(V::EMPTY, count).collect::<Vec<V>>();
        let kept = rings.iter().map(|ring| index(ring.bars)).sum();
        Self {
            registers: empty(index(registers)),
            slots: empty(index(slots)),
            rings: empty(kept),
        }
    }

    pub(super) fn get(&self, register: u32) -> V {
        value_at(&self.registers, index(register))
    }

    pub(super) fn set(&mut self, register: u32, value: V) {
        put(&mut self.registers, index(register), value);
    }

    /// Copies `count` registers from `from` on to `to` on. The two don't overlap.
    pub(super) fn copy(&mut self, to: u32, from: u32, count: u32) {
        for by in 0..count {
            self.set(to.saturating_add(by), self.get(from.saturating_add(by)));
        }
    }

    /// Puts the `state` at `slot` in `to`: `first` on the first bar, which then counts as what the
    /// bar before left (ADR 0003), and what the last closed bar left on every other.
    pub(super) fn start(&mut self, to: u32, first: u32, slot: u32, is_first_bar: bool) {
        if is_first_bar {
            let value = self.get(first);
            put(&mut self.slots, index(slot), value);
        }
        self.set(to, value_at(&self.slots, index(slot)));
    }

    /// Leaves the value in `from` in `slot`, for the next bar.
    pub(super) fn save(&mut self, slot: u32, from: u32) {
        let value = self.get(from);
        put(&mut self.slots, index(slot), value);
    }

    /// Adds the value in `from` to the series that `ring` keeps, as the one of the bar `bar`. The
    /// place it takes is that of the oldest value, which nothing reads after this in the same run.
    /// On the first bar, a `state` first gets its initial value for every bar before it, so its slot
    /// may only be saved after this.
    pub(super) fn keep(&mut self, ring: Ring, from: u32, bar: usize) {
        if let Some(slot) = ring.state.filter(|_| bar == 0) {
            let initial = value_at(&self.slots, index(slot));
            let start = index(ring.start);
            let part = start..start.saturating_add(index(ring.bars));
            if let Some(places) = self.rings.get_mut(part) {
                places.fill(initial);
            }
        }
        if let Some(place) = place_in(ring, bar) {
            let value = self.get(from);
            put(&mut self.rings, place, value);
        }
    }

    /// The value of the series that `ring` keeps, as far back as `reach` says.
    pub(super) fn history(&self, ring: Ring, reach: Reach) -> V {
        let Reach { bar, back } = reach;
        if let Some(slot) = ring.state {
            let last = value_at(&self.slots, index(slot));
            // Before its first bar, a `state` has its initial value, which the first bar puts in the
            // slot (ADR 0003).
            if back == 1 || (bar == 0 && back <= ring.bars) {
                return last;
            }
        }
        if back > ring.bars {
            return V::EMPTY;
        }
        // `back` is at most `bars`, so this counts from a bar the ring has.
        let since = bar
            .saturating_add(index(ring.bars))
            .saturating_sub(index(back));
        place_in(ring, since).map_or(V::EMPTY, |place| value_at(&self.rings, place))
    }
}

/// Where `ring` keeps the value of the bar `bar`, if it keeps any.
fn place_in(ring: Ring, bar: usize) -> Option<usize> {
    let position = bar.checked_rem(index(ring.bars))?;
    index(ring.start).checked_add(position)
}

/// The value at `place`, or the empty value if there's none.
fn value_at<V: Cell>(values: &[V], place: usize) -> V {
    values.get(place).copied().unwrap_or(V::EMPTY)
}

fn put<V>(values: &mut [V], place: usize, value: V) {
    if let Some(found) = values.get_mut(place) {
        *found = value;
    }
}

/// `number` as an index. A target whose `usize` is smaller has no memory for one that doesn't fit.
fn index(number: u32) -> usize {
    usize::try_from(number).unwrap_or(usize::MAX)
}
