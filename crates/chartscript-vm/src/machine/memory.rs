//! One file of a machine's memory: its registers, the slots of `state`, and the rings of the values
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
    /// The values of earlier bars, each ring in its own part ([`Ring`]). Only a run that closes its
    /// bar writes here.
    rings: Vec<V>,
}

/// A read of history: `count` values into the registers from `to` on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Read {
    pub(super) to: u32,
    /// The registers that hold them on this bar.
    pub(super) now: u32,
    /// The first of them among the ring's values.
    pub(super) value: u32,
    pub(super) count: u32,
    /// The row of this bar.
    pub(super) bar: usize,
    /// How many bars back, or `None` for an index that no bar has.
    pub(super) back: Option<u32>,
}

impl<V: Cell> File<V> {
    /// An empty file with this many registers and slots, and room for `rings`.
    pub(super) fn new(registers: u32, slots: u32, rings: &[Ring]) -> Self {
        let empty = |count: usize| iter::repeat_n(V::EMPTY, count).collect::<Vec<V>>();
        let kept = rings
            .iter()
            .map(|ring| index(ring.bars).saturating_mul(index(ring.count)))
            .sum();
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

    /// Puts the `count` values of `state` at `slot` in the registers from `to` on. On the first bar
    /// that's what the registers from `first` on hold, which then counts as what the bar before left
    /// (ADR 0003). On every other it's what the last closed bar left.
    pub(super) fn start(&mut self, to: u32, first: Option<u32>, slot: u32, count: u32) {
        if let Some(from) = first {
            self.save(slot, from, count);
        }
        for by in 0..count {
            let value = value_at(&self.slots, index(slot.saturating_add(by)));
            self.set(to.saturating_add(by), value);
        }
    }

    /// Leaves the `count` values in the registers from `from` on in the slots from `slot` on, for the
    /// next bar.
    pub(super) fn save(&mut self, slot: u32, from: u32, count: u32) {
        for by in 0..count {
            let value = self.get(from.saturating_add(by));
            put(&mut self.slots, index(slot.saturating_add(by)), value);
        }
    }

    /// Adds the values in the registers from `from` on to `ring`, as those of the bar `bar`. They take
    /// the place of the oldest, which nothing reads after this in the same run. On the first bar, the
    /// ring of a `state` first gets its initial value for every bar before it, so its slots may only
    /// be saved after this.
    pub(super) fn keep(&mut self, ring: Ring, from: u32, bar: usize) {
        if let Some(slot) = ring.state.filter(|_| bar == 0) {
            for value in 0..ring.count {
                let initial = value_at(&self.slots, index(slot.saturating_add(value)));
                let start = start_of(ring, value);
                let part = start..start.saturating_add(index(ring.bars));
                if let Some(places) = self.rings.get_mut(part) {
                    places.fill(initial);
                }
            }
        }
        for value in 0..ring.count {
            if let Some(place) = place_in(ring, value, bar) {
                let kept = self.get(from.saturating_add(value));
                put(&mut self.rings, place, kept);
            }
        }
    }

    /// Reads the history that `ring` keeps, as `read` says.
    pub(super) fn read(&mut self, ring: Ring, read: Read) {
        for by in 0..read.count {
            let found = match read.back {
                Some(0) => self.get(read.now.saturating_add(by)),
                Some(back) => self.earlier(ring, read.value.saturating_add(by), read.bar, back),
                None => V::EMPTY,
            };
            self.set(read.to.saturating_add(by), found);
        }
    }

    /// The value `value` of `ring` as it was `back` bars before the bar `bar`, at least 1.
    fn earlier(&self, ring: Ring, value: u32, bar: usize, back: u32) -> V {
        // Before its first bar, a `state` has its initial value, which the first bar puts in the slot
        // (ADR 0003).
        let is_in_slot = back == 1 || (bar == 0 && back <= ring.bars);
        if let Some(slot) = ring.state.filter(|_| is_in_slot) {
            return value_at(&self.slots, index(slot.saturating_add(value)));
        }
        if back > ring.bars {
            return V::EMPTY;
        }
        // Counted from one round of the ring later, so that a bar before the first has a place too.
        let since = bar
            .saturating_add(index(ring.bars))
            .saturating_sub(index(back));
        place_in(ring, value, since).map_or(V::EMPTY, |place| value_at(&self.rings, place))
    }
}

/// Where the part of `ring` for its value `value` starts.
fn start_of(ring: Ring, value: u32) -> usize {
    let before = index(value).saturating_mul(index(ring.bars));
    index(ring.start).saturating_add(before)
}

/// Where `ring` keeps its value `value` of the bar `bar`, if it keeps any.
fn place_in(ring: Ring, value: u32, bar: usize) -> Option<usize> {
    let position = bar.checked_rem(index(ring.bars))?;
    start_of(ring, value).checked_add(position)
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
