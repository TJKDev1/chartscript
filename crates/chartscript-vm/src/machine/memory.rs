//! What a machine holds of one kind of value: its registers, the slots of `state`, and the rings of
//! what's read with history or kept by `value_when` (ADR 0014, "Memory").

use alloc::vec::Vec;
use core::iter;

use crate::program::Ring;

/// A value that memory holds. Its empty value is what there is before the data (ADR 0005).
pub(super) trait Stored: Copy {
    const EMPTY: Self;
}

impl Stored for f64 {
    const EMPTY: Self = chartscript_maths::NA;
}

impl Stored for u32 {
    const EMPTY: Self = 0;
}

/// The registers, slots and rings of one kind of value.
#[derive(Clone, Debug)]
pub(super) struct Memory<V> {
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
    /// The first of the registers that hold them on this bar.
    pub(super) now: u32,
    /// The first of the ring's columns to read. A ring has one for each value it keeps of a bar.
    pub(super) column: u32,
    pub(super) count: u32,
    /// The number of this bar, counted as the ring counts its bars ([`Ring`]).
    pub(super) bar: usize,
    /// How many bars back, or `None` for an index that no bar has.
    pub(super) back: Option<u32>,
}

impl<V: Stored> Memory<V> {
    /// Empty memory with this many registers and slots, and room for `rings`.
    pub(super) fn new(registers: u32, slots: u32, rings: &[Ring]) -> Self {
        let kept = rings
            .iter()
            .map(|ring| index(ring.bars).saturating_mul(index(ring.count)))
            .fold(0, usize::saturating_add);
        Self {
            registers: empty(index(registers)),
            slots: empty(index(slots)),
            rings: empty(kept),
        }
    }

    /// Empties everything, without giving up the memory.
    pub(super) fn clear(&mut self) {
        self.registers.fill(V::EMPTY);
        self.slots.fill(V::EMPTY);
        self.rings.fill(V::EMPTY);
    }

    pub(super) fn get(&self, register: u32) -> V {
        value_at(&self.registers, index(register))
    }

    /// The `count` registers from `first` on, or none if one of them isn't there.
    pub(super) fn slice(&self, first: u32, count: u32) -> &[V] {
        let places = index(first)..index(first).saturating_add(index(count));
        self.registers.get(places).unwrap_or_default()
    }

    pub(super) fn set(&mut self, register: u32, value: V) {
        put(&mut self.registers, index(register), value);
    }

    /// Puts `values` in the `count` registers from `first` on, and the empty value in those left over.
    pub(super) fn fill(&mut self, first: u32, count: u32, values: impl Iterator<Item = V>) {
        let padded = values.chain(iter::repeat(V::EMPTY));
        for (register, value) in (first..first.saturating_add(count)).zip(padded) {
            self.set(register, value);
        }
    }

    /// Copies `count` registers from `from` on to `to` on. The two don't overlap.
    pub(super) fn copy(&mut self, to: u32, from: u32, count: u32) {
        for by in 0..count {
            self.set(to.saturating_add(by), self.get(from.saturating_add(by)));
        }
    }

    /// Puts the `count` values of `state` at `slot` in the registers from `to` on. `initial` is given
    /// on the first bar only. The values are then what the registers from there on hold, which counts
    /// as what the bar before left (ADR 0003). On every other bar they're what the last closed bar
    /// left.
    pub(super) fn start(&mut self, to: u32, initial: Option<u32>, slot: u32, count: u32) {
        if let Some(from) = initial {
            self.save(slot, from, count);
        }
        for by in 0..count {
            let value = value_at(&self.slots, index(slot.saturating_add(by)));
            self.set(to.saturating_add(by), value);
        }
    }

    /// The value in the slot `slot`.
    pub(super) fn slot(&self, slot: u32) -> V {
        value_at(&self.slots, index(slot))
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
    /// ring of a `state` first gets its initial value for every bar before it. It reads that value from
    /// the slots, so a `state` is kept before it's saved.
    pub(super) fn keep(&mut self, ring: Ring, from: u32, bar: usize) {
        if let Some(slot) = ring.state.filter(|_| bar == 0) {
            for column in 0..ring.count {
                let initial = value_at(&self.slots, index(slot.saturating_add(column)));
                let start = start_of(ring, column);
                let part = start..start.saturating_add(index(ring.bars));
                if let Some(places) = self.rings.get_mut(part) {
                    places.fill(initial);
                }
            }
        }
        for column in 0..ring.count {
            if let Some(place) = place_in(ring, column, bar) {
                let kept = self.get(from.saturating_add(column));
                put(&mut self.rings, place, kept);
            }
        }
    }

    /// Reads the history that `ring` keeps, as `read` says.
    pub(super) fn read(&mut self, ring: Ring, read: Read) {
        for by in 0..read.count {
            let found = match read.back {
                Some(0) => self.get(read.now.saturating_add(by)),
                Some(back) => self.earlier(ring, read.column.saturating_add(by), read.bar, back),
                None => V::EMPTY,
            };
            self.set(read.to.saturating_add(by), found);
        }
    }

    /// Reads as `read` says, and then keeps this bar's values if `keeps`. The read comes first, because the
    /// keep takes the place of the oldest.
    pub(super) fn read_and_keep(&mut self, ring: Ring, read: Read, keeps: bool) {
        self.read(ring, read);
        if keeps {
            self.keep(ring, read.now, read.bar);
        }
    }

    /// What the column `column` of `ring` held `back` bars before the bar `bar`, at least 1.
    fn earlier(&self, ring: Ring, column: u32, bar: usize, back: u32) -> V {
        // Before its first bar, a `state` has its initial value, which the first bar puts in the slot
        // (ADR 0003).
        let is_in_slot = back == 1 || (bar == 0 && back <= ring.bars);
        if let Some(slot) = ring.state.filter(|_| is_in_slot) {
            return value_at(&self.slots, index(slot.saturating_add(column)));
        }
        if back > ring.bars {
            return V::EMPTY;
        }
        // One round of the ring is added, so that a bar before the first has a place too.
        let earlier_bar = bar
            .saturating_add(index(ring.bars))
            .saturating_sub(index(back));
        place_in(ring, column, earlier_bar).map_or(V::EMPTY, |place| value_at(&self.rings, place))
    }
}

/// `count` empty values.
pub(super) fn empty<V: Stored>(count: usize) -> Vec<V> {
    iter::repeat_n(V::EMPTY, count).collect()
}

/// Where the part of `ring` for its column `column` starts.
fn start_of(ring: Ring, column: u32) -> usize {
    let before = index(column).saturating_mul(index(ring.bars));
    index(ring.start).saturating_add(before)
}

/// Where `ring` keeps the column `column` of the bar `bar`, if it keeps any bars.
fn place_in(ring: Ring, column: u32, bar: usize) -> Option<usize> {
    let position = bar.checked_rem(index(ring.bars))?;
    start_of(ring, column).checked_add(position)
}

/// The value at `place`, or the empty value if there's none.
fn value_at<V: Stored>(values: &[V], place: usize) -> V {
    values.get(place).copied().unwrap_or(V::EMPTY)
}

fn put<V>(values: &mut [V], place: usize, value: V) {
    if let Some(found) = values.get_mut(place) {
        *found = value;
    }
}

/// `number` as an index. A target whose `usize` is smaller has no memory for one that doesn't fit.
pub(super) fn index(number: u32) -> usize {
    usize::try_from(number).unwrap_or(usize::MAX)
}
