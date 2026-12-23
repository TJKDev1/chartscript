//! What a script keeps from bar to bar: the slots of its `state`s and the rings of the series
//! whose history it reads (ADR 0014, "Memory").
//!
//! Each copy of a function gets slots and series of its own, in the order the copies are made. How
//! many bars a series keeps is known once all the reads of it are expanded, so the program names
//! a series by its number, and a table says where its ring is.

use alloc::vec::Vec;

use super::callers;
use crate::error::{CompileError, CompileErrorKind, Storage as Part};
use crate::ir::{Body, Series};
use crate::program::{CallSite, Origin, Ring};
use crate::registers::Size;
use crate::{MAX_STORAGE, prices};

/// The bytes the limit counts for a number (ADR 0014, "Limits checked before the first bar").
const NUM_BYTES: u64 = 8;

/// The bytes it counts for a word.
const WORD_BYTES: u64 = 4;

/// The least bars a `state`'s ring is for: the bar before is in its slot.
const STATE_RING_FROM: u32 = 2;

#[derive(Debug, Default)]
pub(super) struct Storage<'a> {
    /// The slots taken so far.
    slots: Size,
    /// How many series there are so far.
    series: Size,
    names: Vec<Kept<'a>>,
    states: Vec<(Size, Origin)>,
}

/// A value whose history is kept, in one copy of the code: a series for each register of it that's
/// read.
#[derive(Clone, Copy, Debug)]
struct Kept<'a> {
    /// Its first series in each file.
    first: Size,
    /// How many it has.
    count: Size,
    /// The `state` it's the history of, and its first slot.
    state: Option<(&'a Series, Size)>,
    /// The most bars back it's read, and where.
    depth: u32,
    deepest: Option<Origin>,
}

/// Where what a copy of a body keeps starts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Kepts {
    pub(super) slots: Size,
    /// Its first series, an index into the names kept.
    pub(super) series: usize,
}

/// The rings of a finished program, and what each run pays for what's kept.
#[derive(Debug, Default)]
pub(super) struct Rings {
    pub(super) nums: Vec<Ring>,
    pub(super) words: Vec<Ring>,
    pub(super) slots: Size,
    pub(super) keeping: u32,
}

impl<'a> Storage<'a> {
    /// Makes room for what a new copy of `body` keeps.
    pub(super) fn open(&mut self, body: &'a Body) -> Kepts {
        let opened = Kepts {
            slots: self.slots,
            series: self.names.len(),
        };
        for series in &body.series {
            self.add_name(series, opened.slots);
        }
        self.slots = self.slots.plus(body.state);
        opened
    }

    /// Makes room for the history of `series`, whose body's slots start at `slots`.
    pub(super) fn add_name(&mut self, series: &'a Series, slots: Size) {
        let count = Size {
            nums: length(&series.nums),
            words: length(&series.words),
        };
        let state = series.state.map(|slot| (series, slots.plus(slot)));
        self.add(count, state);
    }

    /// Makes room for the history of a value of `size` that has no name, and gives its number.
    pub(super) fn add_computed(&mut self, size: Size) -> usize {
        self.add(size, None);
        self.names.len().saturating_sub(1)
    }

    fn add(&mut self, count: Size, state: Option<(&'a Series, Size)>) {
        self.names.push(Kept {
            first: self.series,
            count,
            state,
            depth: 0,
            deepest: None,
        });
        self.series = self.series.plus(count);
    }

    /// Notes a `state` of `size` at `origin`.
    pub(super) fn note_state(&mut self, size: Size, origin: Origin) {
        self.states.push((size, origin));
    }

    /// Notes that the value `kept` is read `bars` back at `origin`.
    pub(super) fn note_read(&mut self, kept: usize, bars: u32, origin: Origin) {
        if let Some(found) = self.names.get_mut(kept)
            && (bars > found.depth || found.deepest.is_none())
        {
            found.depth = bars;
            found.deepest = Some(origin);
        }
    }

    /// The first series of the value `kept` in each file.
    pub(super) fn first_of(&self, kept: usize) -> Option<Size> {
        self.names.get(kept).map(|found| found.first)
    }

    /// The rings, or the error if all of it takes more than [`MAX_STORAGE`]. `calls` are the
    /// program's.
    pub(super) fn finish(&self, calls: &[CallSite]) -> Result<Rings, CompileError> {
        self.check_limit(calls)?;
        let mut rings = Rings {
            slots: self.slots,
            keeping: self.price(),
            ..Rings::default()
        };
        let mut start = Size::default();
        for kept in &self.names {
            let bars = kept.ring_bars();
            for (count, rows, next, file) in [
                (kept.count.nums, &mut rings.nums, &mut start.nums, File::Num),
                (
                    kept.count.words,
                    &mut rings.words,
                    &mut start.words,
                    File::Word,
                ),
            ] {
                for index in 0..count {
                    rows.push(Ring {
                        start: *next,
                        bars,
                        state: kept.slot_of(file, index),
                    });
                    *next = next.saturating_add(bars);
                }
            }
        }
        Ok(rings)
    }

    /// What each run pays to keep it all: 1, and 1 for every 8 values (ADR 0023, "Keeping state").
    fn price(&self) -> u32 {
        let values = self.slots.values().saturating_add(self.series.values());
        prices::giving(values)
    }

    fn check_limit(&self, calls: &[CallSite]) -> Result<(), CompileError> {
        // A run works on a copy of every `state`.
        let states = self
            .states
            .iter()
            .map(|(size, origin)| (bytes(*size).saturating_mul(2), Part::State, *origin));
        let rings = self.names.iter().filter_map(|kept| {
            let ring = bytes(kept.count).saturating_mul(u64::from(kept.ring_bars()));
            Some((ring, Part::History, kept.deepest?))
        });
        let mut total = 0_u64;
        let mut largest: Option<(u64, Part, Origin)> = None;
        for part in states.chain(rings) {
            total = total.saturating_add(part.0);
            if largest.is_none_or(|(most, _, _)| part.0 > most) {
                largest = Some(part);
            }
        }
        match largest {
            Some((_, part, origin)) if total > MAX_STORAGE => Err(CompileError {
                calls: callers(calls, origin.call).collect(),
                ..CompileError::new(
                    origin.span,
                    CompileErrorKind::TooMuchStorage {
                        bytes: total,
                        largest: part,
                    },
                )
            }),
            Some(_) | None => Ok(()),
        }
    }
}

/// A register file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum File {
    Num,
    Word,
}

impl Kept<'_> {
    /// How many bars its rings keep. This bar's value is in its register, and the bar before's of
    /// a `state` in its slot.
    const fn ring_bars(&self) -> u32 {
        if self.state.is_some() && self.depth < STATE_RING_FROM {
            0
        } else {
            self.depth
        }
    }

    /// The slot of its series `index` of `file`, if it's a `state`.
    fn slot_of(&self, file: File, index: u32) -> Option<u32> {
        let (series, slot) = self.state?;
        let (registers, first) = match file {
            File::Num => (&series.nums, slot.nums),
            File::Word => (&series.words, slot.words),
        };
        let register = registers.get(usize::try_from(index).ok()?)?;
        Some(first.saturating_add(*register))
    }
}

/// The bytes the limit counts for values of `size`.
fn bytes(size: Size) -> u64 {
    let nums = u64::from(size.nums).saturating_mul(NUM_BYTES);
    nums.saturating_add(u64::from(size.words).saturating_mul(WORD_BYTES))
}

/// The length of a list of a value's registers, at most 64.
fn length(registers: &[u32]) -> u32 {
    u32::try_from(registers.len()).unwrap_or(u32::MAX)
}
