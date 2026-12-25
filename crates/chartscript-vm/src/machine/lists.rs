//! The items of a machine's lists (ADR 0014, "Lists").
//!
//! A list is a ring of *rows*, one for each item it can hold, with the item's values side by side. Its newest item
//! is in the row `newest`, and each older one in the row before it, going round. So `push` and `clear` cost the
//! same however many items there are.
//!
//! A `state` list has as many rows again, in which the last closed bar's items wait. The first change in a run
//! notes the list as changed. [`Lists::start_run`] puts back the lists that a tick changed, and
//! [`Lists::close_bar`] keeps those that a closing run did. Both copy only the items that are there.
//!
//! An entry for one of several lists has no rows. The machine notes which list this run chose for it.

use alloc::vec::Vec;
use core::mem;
use core::num::NonZeroU32;
use core::ops::Range;

use super::memory::{empty, index as index_of};
use crate::lists::{List, ListChange, ListKind};
use crate::prices;
use crate::registers::Size;

/// The items of all lists. What a [`Program`](crate::Program) says about them stays there, so each function takes the
/// program's `lists`, and an entry's place among them is also its place here.
#[derive(Clone, Debug)]
pub(super) struct Lists {
    held: Vec<Held>,
    /// The number of the run in progress, or of the last one. What an earlier run chose doesn't count in this one. It's
    /// never 0, so that a [`Choice`] or none takes no more room than a choice.
    run: NonZeroU32,
    /// The `state` lists changed since the last bar closed. It has room for all of them.
    changed: Vec<u32>,
    nums: Vec<f64>,
    words: Vec<u32>,
}

/// An entry, with which of its rows hold items or which list it stands for.
#[derive(Clone, Copy, Debug)]
struct Held {
    now: Occupied,
    /// The same for the items that the last closed bar left, if it's a `state`.
    saved: Occupied,
    /// The most items the list holds, which can be fewer than it has rows ([`List::rows`]). A copy gets that of the
    /// list it copies. A run never has to put it back: a `state` that's a copy gets it on every run of the first bar,
    /// and nothing changes it on a later bar.
    capacity: u32,
    is_changed: bool,
    /// For an entry that stands for one of several lists, which one it is.
    chosen: Option<Choice>,
}

/// The list that an entry stands for.
#[derive(Clone, Copy, Debug)]
struct Choice {
    list: u32,
    /// The run that chose it ([`Lists::run`]).
    run: NonZeroU32,
}

/// The rows of a list that hold items.
#[derive(Clone, Copy, Debug)]
struct Occupied {
    newest: u32,
    length: u32,
}

impl Occupied {
    /// No items yet.
    const NONE: Self = Self {
        newest: 0,
        length: 0,
    };

    /// The row of the item `place` places back from the newest, if there's one, in a list that has `rows`.
    fn row(self, place: u32, rows: u32) -> Option<u32> {
        if place >= self.length {
            return None;
        }
        // Going `rows` rows on comes back to the same row, so this goes `place` rows back.
        let rows_on = rows.checked_sub(place)?;
        self.newest.checked_add(rows_on)?.checked_rem(rows)
    }
}

/// Which way the items of a `state` list go between its two copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Save,
    Restore,
}

impl Held {
    /// The entry `list` before the first run.
    const fn none_of(list: &List) -> Self {
        Self {
            now: Occupied::NONE,
            saved: Occupied::NONE,
            capacity: list.rows,
            is_changed: false,
            chosen: None,
        }
    }
}

impl Lists {
    /// Every list of `lists`, empty.
    pub(super) fn new(lists: &[List]) -> Self {
        let places = lists
            .iter()
            .filter_map(|list| list.places())
            .fold(Size::default(), Size::plus);
        let is_state = |list: &&List| list.kind == ListKind::State;
        let states = lists.iter().filter(is_state).count();
        Self {
            held: lists.iter().map(Held::none_of).collect(),
            run: NonZeroU32::MIN,
            changed: Vec::with_capacity(states),
            nums: empty(index_of(places.nums)),
            words: empty(index_of(places.words)),
        }
    }

    /// Empties every list, without giving up the memory.
    pub(super) fn clear(&mut self, lists: &[List]) {
        self.changed.clear();
        for (held, list) in self.held.iter_mut().zip(lists) {
            *held = Held::none_of(list);
        }
        self.run = NonZeroU32::MIN;
    }

    /// Puts back each `state` list that a tick changed, as the last closed bar left it.
    pub(super) fn start_run(&mut self, lists: &[List]) {
        self.run = self.run.saturating_add(1);
        self.copy_changed(lists, Direction::Restore);
    }

    /// Keeps each `state` list that this run changed for the next bar. The run has closed its bar.
    pub(super) fn close_bar(&mut self, lists: &[List]) {
        self.copy_changed(lists, Direction::Save);
    }

    /// Copies the items of each changed list from one of its copies to the other.
    fn copy_changed(&mut self, lists: &[List], direction: Direction) {
        let mut changed = mem::take(&mut self.changed);
        for index in changed.drain(..) {
            let Some((list, held)) = self.entry_mut(lists, index) else {
                continue;
            };
            held.is_changed = false;
            if direction == Direction::Save {
                held.saved = held.now;
            } else {
                held.now = held.saved;
            }
            let now = held.now;
            for place in 0..now.length {
                let Some(row) = now.row(place, list.rows) else {
                    continue;
                };
                let saved = row.saturating_add(list.rows);
                if direction == Direction::Save {
                    self.copy_row((list, row), (list, saved));
                } else {
                    self.copy_row((list, saved), (list, row));
                }
            }
        }
        self.changed = changed;
    }

    /// Empties the list `index` where it's declared, unless it's a `state`.
    pub(super) fn declare(&mut self, lists: &[List], index: u32) {
        let own = self.entry_mut(lists, index);
        if let Some((list, held)) = own.filter(|(list, _)| list.kind == ListKind::Let) {
            held.now = Occupied::NONE;
            held.capacity = list.rows;
        }
    }

    /// Makes the entry `index` stand for the list that the entry `from` is or stands for, until the run ends.
    pub(super) fn choose(&mut self, lists: &[List], index: u32, from: u32) {
        let run = self.run;
        let found = self.resolved(lists, from);
        if let Some((_, held)) = self.entry_mut(lists, index) {
            held.chosen = found.map(|list| Choice { list, run });
        }
    }

    /// The list that the entry `index` is, or stands for in this run. An entry that this run hasn't chosen for yet
    /// stands for none.
    fn resolved(&self, lists: &[List], index: u32) -> Option<u32> {
        let (list, held) = self.entry(lists, index)?;
        if list.kind != ListKind::Chosen {
            return Some(index);
        }
        let choice = held.chosen?;
        (choice.run == self.run).then_some(choice.list)
    }

    /// What a copy of the list `from` costs besides its operation: 1 for every 8 values.
    pub(super) fn units_of_copy(&self, lists: &[List], from: u32) -> u32 {
        let source = self.resolved(lists, from);
        let found = source.and_then(|index| self.entry(lists, index));
        found.map_or(0, |(list, held)| copying(held.now.length, list))
    }

    /// Declares the list `index` as a copy of `from`, with its capacity. A copy of no list is empty.
    pub(super) fn copy(&mut self, lists: &[List], index: u32, from: u32) {
        let source = self.resolved(lists, from);
        let found = source.and_then(|list| self.entry(lists, list));
        let Some((own, _)) = self.entry(lists, index) else {
            return;
        };
        self.note_change(lists, index);
        let (now, capacity) = found.map_or((Occupied::NONE, own.rows), |(list, held)| {
            (self.copy_items((list, held.now), own), held.capacity)
        });
        if let Some((_, held)) = self.entry_mut(lists, index) {
            held.now = now;
            held.capacity = capacity;
        }
    }

    /// Copies the items of `source`, which are in the rows `held`, to the first rows of `own`, the oldest first, and
    /// gives the rows they're in.
    fn copy_items(&mut self, (source, held): (List, Occupied), own: List) -> Occupied {
        for (place, row) in (0..held.length).rev().zip(0..own.rows) {
            if let Some(from) = held.row(place, source.rows) {
                self.copy_row((source, from), (own, row));
            }
        }
        Occupied {
            newest: held.length.saturating_sub(1),
            length: held.length,
        }
    }

    /// How many items the list `index` has.
    pub(super) fn size(&self, lists: &[List], index: u32) -> u32 {
        let source = self.resolved(lists, index);
        let found = source.and_then(|list| self.entry(lists, list));
        found.map_or(0, |(_, held)| held.now.length)
    }

    /// What `change` to the list `index` costs besides its call: 1 for every 8 values that it moves or copies.
    ///
    /// The first change of a run to a `state` list pays for the items that the list held when the last bar closed
    /// (LANGUAGE.md §8), because they're put back after a tick, or saved with the new ones. A `remove` pays for the
    /// items it moves, which are those older than the place.
    pub(super) fn units_of_change(
        &self,
        lists: &[List],
        change: ListChange,
        (index, place): (u32, Option<u32>),
    ) -> u32 {
        let Some((list, held)) = self.entry(lists, index) else {
            return 0;
        };
        let is_first = list.kind == ListKind::State && !held.is_changed;
        let saved = if is_first { held.saved.length } else { 0 };
        let moved = match (change, place) {
            (ListChange::Remove, Some(removed)) => {
                let up_to_it = removed.saturating_add(1);
                held.now.length.saturating_sub(up_to_it)
            }
            (ListChange::Remove, None)
            | (ListChange::Push | ListChange::Set | ListChange::Clear, _) => 0,
        };
        copying(saved, list).saturating_add(copying(moved, list))
    }

    /// Makes `change` to the list `index`. A `push` or a `set` gives it `item`, and a `set` or a `remove` is about the
    /// item at `place`, and does nothing if there's none.
    pub(super) fn change(
        &mut self,
        lists: &[List],
        change: ListChange,
        (index, place): (u32, Option<u32>),
        item: (&[f64], &[u32]),
    ) {
        self.note_change(lists, index);
        match change {
            ListChange::Push => self.push(lists, index, item),
            ListChange::Set => self.set(lists, (index, place), item),
            ListChange::Remove => self.remove(lists, index, place),
            ListChange::Clear => self.clear_list(lists, index),
        }
    }

    /// Notes that this run changes the list `index`.
    fn note_change(&mut self, lists: &[List], index: u32) {
        let first = self
            .entry_mut(lists, index)
            .filter(|(list, held)| list.kind == ListKind::State && !held.is_changed);
        if let Some((_, held)) = first {
            held.is_changed = true;
            self.changed.push(index);
        }
    }

    /// Adds an item with these values as the newest. A full list loses its oldest.
    fn push(&mut self, lists: &[List], index: u32, item: (&[f64], &[u32])) {
        let Some((list, held)) = self.entry_mut(lists, index) else {
            return;
        };
        let now = held.now;
        let next = now.newest.saturating_add(1).checked_rem(list.rows);
        held.now = Occupied {
            newest: next.unwrap_or(0),
            length: now.length.saturating_add(1).min(held.capacity),
        };
        let row = held.now.newest;
        self.write_row(list, row, item);
    }

    /// Replaces the item at `place`, if there's one.
    fn set(&mut self, lists: &[List], at: (u32, Option<u32>), item: (&[f64], &[u32])) {
        if let Some((list, row)) = self.row_at(lists, at) {
            self.write_row(list, row, item);
        }
    }

    /// Removes the item at `place`, if there's one, and moves each older one up a place.
    fn remove(&mut self, lists: &[List], index: u32, place: Option<u32>) {
        let Some(((list, held), removed)) = self.entry(lists, index).zip(place) else {
            return;
        };
        let now = held.now;
        let Some(mut to) = now.row(removed, list.rows) else {
            return;
        };
        for older in removed.saturating_add(1)..now.length {
            let Some(from) = now.row(older, list.rows) else {
                continue;
            };
            self.copy_row((list, from), (list, to));
            to = from;
        }
        if let Some((_, changed)) = self.entry_mut(lists, index) {
            changed.now.length = now.length.saturating_sub(1);
        }
    }

    /// Removes every item.
    fn clear_list(&mut self, lists: &[List], index: u32) {
        if let Some((_, held)) = self.entry_mut(lists, index) {
            held.now.length = 0;
        }
    }

    /// The values of the item at `place` of the list `index`, if there's one.
    pub(super) fn at(
        &self,
        lists: &[List],
        (index, place): (u32, Option<u32>),
    ) -> Option<(&[f64], &[u32])> {
        let source = self.resolved(lists, index)?;
        let (list, row) = self.row_at(lists, (source, place))?;
        let nums = self
            .nums
            .get(range(list.start.nums, list.item().nums, row)?)?;
        let words = self
            .words
            .get(range(list.start.words, list.item().words, row)?)?;
        Some((nums, words))
    }

    /// The list `index`, and the row of its item at `place`, if it's there.
    fn row_at(&self, lists: &[List], (index, place): (u32, Option<u32>)) -> Option<(List, u32)> {
        let (list, held) = self.entry(lists, index)?;
        Some((list, held.now.row(place?, list.rows)?))
    }

    fn write_row(&mut self, list: List, row: u32, (nums, words): (&[f64], &[u32])) {
        write(
            &mut self.nums,
            range(list.start.nums, list.item().nums, row),
            nums,
        );
        write(
            &mut self.words,
            range(list.start.words, list.item().words, row),
            words,
        );
    }

    /// Copies the row `from` to the row `to`, each of its list. The items of the two are of one size.
    fn copy_row(&mut self, (list, from): (List, u32), (other, to): (List, u32)) {
        copy(
            &mut self.nums,
            range(list.start.nums, list.item().nums, from),
            range(other.start.nums, other.item().nums, to),
        );
        copy(
            &mut self.words,
            range(list.start.words, list.item().words, from),
            range(other.start.words, other.item().words, to),
        );
    }

    /// The entry `index`: what the program says about it, and what it holds.
    fn entry(&self, lists: &[List], index: u32) -> Option<(List, Held)> {
        let place = usize::try_from(index).ok()?;
        Some((*lists.get(place)?, *self.held.get(place)?))
    }

    fn entry_mut(&mut self, lists: &[List], index: u32) -> Option<(List, &mut Held)> {
        let place = usize::try_from(index).ok()?;
        Some((*lists.get(place)?, self.held.get_mut(place)?))
    }
}

/// What copying `items` items of `list` costs.
fn copying(items: u32, list: List) -> u32 {
    prices::copying(items.saturating_mul(list.item().values()))
}

/// The places of the row `row` in an array where a list starts at `start` and each of its items has `count`
/// values.
fn range(start: u32, count: u32, row: u32) -> Option<Range<usize>> {
    let first = start.checked_add(row.checked_mul(count)?)?;
    let end = first.checked_add(count)?;
    Some(usize::try_from(first).ok()?..usize::try_from(end).ok()?)
}

fn write<V: Copy>(values: &mut [V], places: Option<Range<usize>>, item: &[V]) {
    let row = places.and_then(|found| values.get_mut(found));
    for (place, value) in row.into_iter().flatten().zip(item) {
        *place = *value;
    }
}

/// Copies the values at the places `from` to the places `to`, which are as many.
fn copy<V: Copy>(values: &mut [V], from: Option<Range<usize>>, to: Option<Range<usize>>) {
    let fit = |(a, b): &(Range<usize>, Range<usize>)| {
        a.len() == b.len() && a.end.max(b.end) <= values.len()
    };
    if let Some((source, goal)) = from.zip(to).filter(fit) {
        values.copy_within(source, goal.start);
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use super::{List, Lists, copy};
    use crate::lists::{ItemSize, ListChange, ListKind};
    use crate::registers::Size;

    /// Lists of numbers with room for two, one after the other.
    fn lists_of(kinds: &[ListKind]) -> Vec<List> {
        let mut start = Size::default();
        let mut lists = vec![];
        for kind in kinds {
            let list = List {
                kind: *kind,
                rows: 2,
                item_size: ItemSize::of(Size::NUM).unwrap(),
                start,
            };
            start = start.plus(list.places().unwrap());
            lists.push(list);
        }
        lists
    }

    // ADR 0014, "Lists": a run notes each `state` list that it changes once, and never a `let` list. So the notes
    // stay in the room they got when the machine was made.
    #[test]
    fn a_run_notes_a_changed_state_list_once() {
        let known = lists_of(&[ListKind::State, ListKind::Let, ListKind::State]);
        let mut lists = Lists::new(&known);
        let room = lists.changed.capacity();
        for run in 0..100 {
            lists.start_run(&known);
            assert!(lists.changed.is_empty(), "nothing yet in run {run}");
            for index in [1, 2, 1, 0, 2, 0] {
                lists.change(&known, ListChange::Push, (index, None), (&[1.0], &[]));
                lists.change(&known, ListChange::Remove, (index, Some(0)), (&[], &[]));
                lists.change(&known, ListChange::Clear, (index, None), (&[], &[]));
                lists.copy(&known, index, 1);
            }
            assert_eq!(lists.changed, [2, 0], "each once, in run {run}");
            if run % 2 == 0 {
                lists.close_bar(&known);
                assert!(lists.changed.is_empty(), "kept after run {run}");
            }
        }
        assert_eq!(lists.changed.capacity(), room, "the room it began with");
    }

    // ADR 0014, "Lists": what a run reads through an entry never depends on what an earlier run chose for it.
    #[test]
    fn an_entry_that_this_run_has_not_chosen_for_is_empty() {
        let known = lists_of(&[
            ListKind::State,
            ListKind::Chosen,
            ListKind::Chosen,
            ListKind::Let,
        ]);
        let mut lists = Lists::new(&known);
        lists.start_run(&known);
        lists.change(&known, ListChange::Push, (0, None), (&[7.0], &[]));
        assert_eq!(lists.size(&known, 1), 0, "before the first choice");
        lists.choose(&known, 1, 0);
        lists.choose(&known, 2, 1);
        assert_eq!(
            (lists.size(&known, 1), lists.size(&known, 2)),
            (1, 1),
            "in the same run"
        );
        assert_eq!(
            lists.at(&known, (2, Some(0))),
            Some((&[7.0][..], &[][..])),
            "its item"
        );
        lists.copy(&known, 3, 2);
        assert_eq!(lists.size(&known, 3), 1, "a copy of it");
        lists.close_bar(&known);
        lists.start_run(&known);
        assert_eq!(
            (lists.size(&known, 0), lists.size(&known, 1)),
            (1, 0),
            "in the next run"
        );
        assert_eq!(lists.at(&known, (1, Some(0))), None, "no item");
        assert_eq!(lists.units_of_copy(&known, 1), 0, "nothing to copy");
        lists.choose(&known, 2, 1);
        assert_eq!(lists.size(&known, 2), 0, "one that stands for it");
        lists.copy(&known, 3, 1);
        assert_eq!(lists.size(&known, 3), 0, "a copy of nothing");
        lists.choose(&known, 1, 0);
        assert_eq!(lists.size(&known, 1), 1, "chosen again");
        lists.clear(&known);
        lists.start_run(&known);
        assert_eq!(lists.size(&known, 1), 0, "in the first run after a restart");
    }

    // It leaves the values alone where `copy_within` would panic or write past the row. No sound program gets there.
    #[test]
    fn only_rows_that_fit_are_copied() {
        for (from, to, expected) in [
            (0..2, 2..4, [1, 2, 1, 2]),
            // One row is longer than the other.
            (0..2, 2..3, [1, 2, 3, 4]),
            (0..1, 1..3, [1, 2, 3, 4]),
            // One row isn't all there.
            (3..5, 0..2, [1, 2, 3, 4]),
            (0..2, 3..5, [1, 2, 3, 4]),
        ] {
            let mut values = [1_u32, 2, 3, 4];
            copy(&mut values, Some(from.clone()), Some(to.clone()));
            assert_eq!(values, expected, "{from:?} to {to:?}");
        }
    }
}
