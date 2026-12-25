//! The memory a script needs besides its registers: the slots of its `state`s, the rings of what it reads
//! the history of, and its lists (ADR 0014, "Memory").
//!
//! Each copy of a function gets slots and rings of its own, in the order the copies are made. Which
//! registers of a value need a ring, and how many bars it keeps, is known at the end of the copy,
//! once every read of the value in it is expanded. What no expanded code reads keeps nothing. So an
//! instruction names a history and a register of it at first, and [`Storage::ring_of`] says which
//! ring that became.

use alloc::vec::Vec;

use super::callers;
use crate::error::{CompileError, CompileErrorKind, StoragePart};
use crate::instruction::File;
use crate::ir::{Body, History};
use crate::lists::{ItemSize, List, ListKind};
use crate::program::{CallSite, Origin, Ring};
use crate::registers::Size;
use crate::{MAX_STORAGE, prices};

/// A `state` needs a ring only when it's read at least this many bars back. One bar back is in its
/// slot.
const STATE_RING_FROM: u32 = 2;

#[derive(Debug, Default)]
pub(super) struct Storage {
    /// The slots taken so far.
    slots: Size,
    histories: Vec<KeptHistory>,
    states: Vec<(Size, Origin)>,
    /// The bytes each indicator keeps: a kernel's windows, or the rings of a `value_when`.
    windows: Vec<(u64, Origin)>,
    /// The lists, and the call that makes each.
    lists: Vec<(List, StoragePart, Origin)>,
    /// Where the items of the next list go.
    next_items: Size,
    nums: Rings,
    words: Rings,
}

/// The rings of one file.
#[derive(Debug, Default)]
struct Rings {
    rings: Vec<Ring>,
    /// The places they take together.
    places: u32,
}

/// A value whose history is read, in one copy of the code.
#[derive(Clone, Copy, Debug)]
struct KeptHistory {
    /// Its first slot in each file, if it's a `state`.
    state: Option<Size>,
    nums: ReadRegisters,
    words: ReadRegisters,
    /// The most bars back it's read, and where. All of its registers keep as many.
    depth: u32,
    deepest: Option<Origin>,
}

/// Which registers of a value in one file expanded code reads the history of.
#[derive(Clone, Copy, Debug, Default)]
struct ReadRegisters {
    /// A bit for each, of at most 64 (LANGUAGE.md §7).
    read: u64,
    /// The ring of its first run, once the copy has ended.
    first_ring: Option<u32>,
}

/// Registers side by side that share a ring.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    pub(super) ring: u32,
    /// Its first register, among the value's.
    pub(super) first: u32,
    pub(super) count: u32,
}

/// Where what a copy of a body keeps starts.
#[derive(Clone, Copy, Debug)]
pub(super) struct CopyStart {
    pub(super) slots: Size,
    /// Its first history, among all of them.
    pub(super) first_history: usize,
}

/// What a finished program keeps, and what each run pays for it.
#[derive(Debug)]
pub(super) struct Layout {
    pub(super) num_rings: Vec<Ring>,
    pub(super) word_rings: Vec<Ring>,
    pub(super) slots: Size,
    pub(super) lists: Vec<List>,
    pub(super) keeping: u32,
}

/// An entry to add among the program's lists.
#[derive(Clone, Copy, Debug)]
pub(super) struct NewList {
    pub(super) kind: ListKind,
    /// How many items it has room for.
    pub(super) rows: u32,
    pub(super) item: Size,
    /// What the error calls it if it's the largest part of what the script keeps.
    pub(super) part: StoragePart,
}

impl Storage {
    /// Makes room for the `state`s of a new copy of `body`, and starts its histories.
    pub(super) fn open(&mut self, body: &Body) -> CopyStart {
        let start = CopyStart {
            slots: self.slots,
            first_history: self.histories.len(),
        };
        for history in &body.histories {
            self.add(history, start.slots);
        }
        self.slots = self.slots.plus(body.state);
        start
    }

    /// Starts `history`, of a body whose slots start at `slots`, and gives its number.
    pub(super) fn add(&mut self, history: &History, slots: Size) -> usize {
        self.histories.push(KeptHistory {
            state: history.state.map(|slot| slots.plus(slot)),
            nums: ReadRegisters::default(),
            words: ReadRegisters::default(),
            depth: 0,
            deepest: None,
        });
        self.histories.len().saturating_sub(1)
    }

    /// Notes a `state` of `size` at `origin`.
    pub(super) fn note_state(&mut self, size: Size, origin: Origin) {
        self.states.push((size, origin));
    }

    /// Notes an indicator that keeps `bytes` in its windows, at `origin`.
    pub(super) fn note_window(&mut self, bytes: u64, origin: Origin) {
        self.windows.push((bytes, origin));
    }

    /// Makes a ring for a `value_when` at `origin` that keeps `kept` values of `size`, in each file that `size`
    /// has values in, and gives them. They count as an indicator's window, and not as history, so a run pays
    /// nothing to keep them.
    pub(super) fn add_value_when(
        &mut self,
        size: Size,
        kept: u32,
        origin: Origin,
    ) -> (Option<u32>, Option<u32>) {
        let bytes = size.bytes().saturating_mul(u64::from(kept));
        self.note_window(bytes, origin);
        (
            (size.nums > 0).then(|| self.nums.push(kept, size.nums, None)),
            (size.words > 0).then(|| self.words.push(kept, size.words, None)),
        )
    }

    /// Adds the entry `new`, made at `origin`, and gives its index.
    pub(super) fn add_list(&mut self, new: NewList, origin: Origin) -> Option<u32> {
        let NewList {
            kind,
            rows,
            item,
            part,
        } = new;
        let index = u32::try_from(self.lists.len()).ok()?;
        let list = List {
            kind,
            rows,
            item_size: ItemSize::of(item)?,
            start: self.next_items,
        };
        // A script passes the limit on storage long before these pass a `u32`.
        let taken = list.places().unwrap_or(Size {
            nums: u32::MAX,
            words: u32::MAX,
            texts: u32::MAX,
        });
        self.next_items = self.next_items.plus(taken);
        self.lists.push((list, part, origin));
        Some(index)
    }

    /// The list at `index` among the program's, if it's there.
    pub(super) fn list(&self, index: u32) -> Option<List> {
        let (list, _, _) = self.lists.get(usize::try_from(index).ok()?)?;
        Some(*list)
    }

    /// Notes that the entry `chosen` can stand for the list `from`. `None` if one of them isn't there.
    pub(super) fn note_choice(&mut self, chosen: u32, from: u32) -> Option<()> {
        let rows = self.list(from)?.rows;
        let (list, _, _) = self.lists.get_mut(usize::try_from(chosen).ok()?)?;
        list.rows = list.rows.max(rows);
        Some(())
    }

    /// Notes that `size` registers from `offset` on of `history` are read `bars` back, at `origin`.
    pub(super) fn note_read(
        &mut self,
        history: usize,
        registers: (Size, Size),
        bars: u32,
        origin: Origin,
    ) {
        let (offset, size) = registers;
        let Some(kept) = self.histories.get_mut(history) else {
            return;
        };
        kept.nums.read |= bits(offset.nums, size.nums);
        kept.words.read |= bits(offset.words, size.words);
        if bars > kept.depth || kept.deepest.is_none() {
            kept.depth = bars;
            kept.deepest = Some(origin);
        }
    }

    /// Ends `history` with the copy it's in, whose reads are all expanded: gives it a ring for each
    /// run of registers read, and says which have to be kept, those of numbers first. A ring of 0
    /// bars takes nothing, so it isn't one of them.
    pub(super) fn close(&mut self, history: usize) -> Option<(Vec<Run>, Vec<Run>)> {
        let kept = self.histories.get_mut(history)?;
        let bars = kept.ring_bars();
        let nums = self
            .nums
            .add(&mut kept.nums, bars, kept.state.map(|slot| slot.nums));
        let words = self
            .words
            .add(&mut kept.words, bars, kept.state.map(|slot| slot.words));
        Some(if bars == 0 {
            (Vec::new(), Vec::new())
        } else {
            (nums, words)
        })
    }

    /// The ring that keeps the register `register` of `history` in `file`, and which of the ring's
    /// values it is. `None` if there's none, which is a bug.
    pub(super) fn ring_of(&self, file: File, history: u32, register: u8) -> Option<(u32, u8)> {
        let kept = self.histories.get(usize::try_from(history).ok()?)?;
        let registers = match file {
            File::Num => kept.nums,
            File::Word => kept.words,
            // Nothing keeps a text yet (#25).
            File::Text => return None,
        };
        let wanted = u32::from(register);
        let run = registers
            .runs(registers.first_ring?)
            .find(|run| (run.first..run.first.saturating_add(run.count)).contains(&wanted))?;
        let value = wanted.checked_sub(run.first)?;
        Some((run.ring, u8::try_from(value).ok()?))
    }

    /// Everything that's kept, or the error if it takes more than [`MAX_STORAGE`]. `calls` are the
    /// program's.
    pub(super) fn finish(&self, calls: &[CallSite]) -> Result<Layout, CompileError> {
        self.check_limit(calls)?;
        Ok(Layout {
            num_rings: self.nums.rings.clone(),
            word_rings: self.words.rings.clone(),
            slots: self.slots,
            lists: self.lists.iter().map(|(list, _, _)| *list).collect(),
            keeping: self.price(),
        })
    }

    /// What each run pays to keep it all: 1, and 1 for every 8 values (ADR 0023, "Keeping state").
    fn price(&self) -> u32 {
        let read = self.histories.iter().map(|kept| kept.size().values());
        prices::giving(self.slots.values().saturating_add(read.sum()))
    }

    fn check_limit(&self, calls: &[CallSite]) -> Result<(), CompileError> {
        // The limit counts a `state` twice (ADR 0014).
        let states = self.states.iter().map(|(size, origin)| {
            let twice = size.bytes().saturating_mul(2);
            (twice, StoragePart::State, *origin)
        });
        let rings = self.histories.iter().filter_map(|kept| {
            let ring = kept
                .size()
                .bytes()
                .saturating_mul(u64::from(kept.ring_bars()));
            Some((ring, StoragePart::History, kept.deepest?))
        });
        let of_indicator =
            |(bytes, origin): &(u64, Origin)| (*bytes, StoragePart::Indicator, *origin);
        let windows = self.windows.iter().map(of_indicator);
        let lists = self
            .lists
            .iter()
            .map(|(list, part, origin)| (list.bytes(), *part, *origin));
        let mut total = 0_u64;
        let mut largest: Option<(u64, StoragePart, Origin)> = None;
        for part in states.chain(rings).chain(lists).chain(windows) {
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

impl Rings {
    /// Adds a ring after the others, and gives its index.
    fn push(&mut self, bars: u32, count: u32, state: Option<u32>) -> u32 {
        // Far past the limit on storage before either could pass a `u32`.
        let index = u32::try_from(self.rings.len()).unwrap_or(u32::MAX);
        self.rings.push(Ring {
            start: self.places,
            bars,
            count,
            state,
        });
        self.places = self.places.saturating_add(bars.saturating_mul(count));
        index
    }

    /// Adds a ring of `bars` for each run of `registers`, of a `state` whose first slot is `slot` if
    /// it's one.
    fn add(&mut self, registers: &mut ReadRegisters, bars: u32, slot: Option<u32>) -> Vec<Run> {
        let first_ring = u32::try_from(self.rings.len()).unwrap_or(u32::MAX);
        registers.first_ring = Some(first_ring);
        let runs: Vec<Run> = registers.runs(first_ring).collect();
        for run in &runs {
            let state = slot.map(|first| first.saturating_add(run.first));
            self.push(bars, run.count, state);
        }
        runs
    }
}

impl KeptHistory {
    /// How many bars its rings keep. This bar's value is in its register, and the bar before's of
    /// a `state` in its slot.
    const fn ring_bars(&self) -> u32 {
        if self.state.is_some() && self.depth < STATE_RING_FROM {
            0
        } else {
            self.depth
        }
    }

    /// How many registers of each file are read.
    const fn size(&self) -> Size {
        Size {
            nums: self.nums.read.count_ones(),
            words: self.words.read.count_ones(),
            // Nothing keeps a text yet (#25).
            texts: 0,
        }
    }
}

impl ReadRegisters {
    /// Each run of registers read, with rings from `first_ring` on.
    fn runs(self, first_ring: u32) -> impl Iterator<Item = Run> {
        let from = move |register: u32| self.read.checked_shr(register).unwrap_or(0);
        let is_read = move |register: u32| from(register).trailing_ones() > 0;
        let starts = (0..u64::BITS).filter(move |register| {
            let is_after_one = register.checked_sub(1).is_some_and(is_read);
            is_read(*register) && !is_after_one
        });
        (first_ring..).zip(starts).map(move |(ring, first)| Run {
            ring,
            first,
            count: from(first).trailing_ones(),
        })
    }
}

/// `count` bits from the bit `first` on. A value has at most 64 registers.
fn bits(first: u32, count: u32) -> u64 {
    let ones = u64::MAX
        .checked_shr(64_u32.saturating_sub(count))
        .unwrap_or(0);
    ones.checked_shl(first).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{ReadRegisters, Run, bits};

    #[test]
    fn registers_read_side_by_side_are_one_run() {
        for (read, expected) in [
            (0, Vec::new()),
            (0b1, Vec::from([(7, 0, 1)])),
            (0b1011, Vec::from([(7, 0, 2), (8, 3, 1)])),
            (u64::MAX, Vec::from([(7, 0, 64)])),
            (1 << 63, Vec::from([(7, 63, 1)])),
        ] {
            let registers = ReadRegisters {
                read,
                first_ring: None,
            };
            let runs = registers
                .runs(7)
                .map(|run| (run.ring, run.first, run.count));
            assert_eq!(runs.collect::<Vec<_>>(), expected, "{read:b}");
        }
    }

    #[test]
    fn bits_of_a_range() {
        assert_eq!(bits(0, 0), 0, "none");
        assert_eq!(bits(2, 3), 0b1_1100, "three from the third on");
        assert_eq!(bits(0, 64), u64::MAX, "all");
        let run = Run {
            ring: 0,
            first: 63,
            count: 1,
        };
        assert_eq!(bits(run.first, run.count), 1 << 63, "the last");
    }
}
