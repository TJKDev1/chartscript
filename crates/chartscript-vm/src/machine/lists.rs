//! The items of a machine's lists (ADR 0014, "Lists").
//!
//! A list is a ring of *rows*, one for each item it can hold, with the item's values side by side. Its newest item
//! is in the row `newest`, and each older one in the row before it, going round. So `push` and `clear` cost the
//! same however many items there are.
//!
//! A `state` list has as many rows again, in which the last closed bar's items wait. The first change in a run
//! notes the list as changed. [`Lists::start_run`] puts back the lists that a tick changed, and
//! [`Lists::close_bar`] keeps those that a closing run did. Both copy only the items that are there.

use alloc::vec::Vec;
use core::{iter, mem};

use super::memory::Stored;
use crate::lists::List;
use crate::prices;
use crate::registers::Size;

/// The items of all lists.
#[derive(Clone, Debug)]
pub(super) struct Lists {
    held: Vec<Held>,
    /// The `state` lists changed since the last bar closed. It has room for all of them.
    changed: Vec<u32>,
    nums: Vec<f64>,
    words: Vec<u32>,
}

/// One list, with which of its rows hold items.
#[derive(Clone, Copy, Debug)]
struct Held {
    list: List,
    now: Filled,
    /// The same for the items that the last closed bar left, if it's a `state`.
    saved: Filled,
    is_changed: bool,
}

/// The rows of a list that hold items.
#[derive(Clone, Copy, Debug, Default)]
struct Filled {
    newest: u32,
    length: u32,
}

impl Filled {
    /// The row of the item `place` places back from the newest, if there's one, in a list that holds `capacity`.
    fn row(self, place: u32, capacity: u32) -> Option<u32> {
        if place >= self.length {
            return None;
        }
        // Going `capacity` rows on comes back to the same row, so this goes `place` rows back.
        let rows_on = capacity.checked_sub(place)?;
        self.newest.checked_add(rows_on)?.checked_rem(capacity)
    }
}

/// Which copy of a `state` list's rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Copied {
    Now,
    Saved,
}

impl Lists {
    /// Every list of `lists`, empty.
    pub(super) fn new(lists: &[List]) -> Self {
        let places = lists
            .iter()
            .filter_map(|list| list.places())
            .fold(Size::default(), Size::plus);
        let held = lists.iter().map(|list| Held {
            list: *list,
            now: Filled::default(),
            saved: Filled::default(),
            is_changed: false,
        });
        let states = lists.iter().filter(|list| list.is_state).count();
        Self {
            held: held.collect(),
            changed: Vec::with_capacity(states),
            nums: empty(places.nums),
            words: empty(places.words),
        }
    }

    /// Empties every list, without giving up the memory.
    pub(super) fn clear(&mut self) {
        self.changed.clear();
        for held in &mut self.held {
            held.now = Filled::default();
            held.saved = Filled::default();
            held.is_changed = false;
        }
    }

    /// Puts back each `state` list that a tick changed, as the last closed bar left it.
    pub(super) fn start_run(&mut self) {
        self.copy_changed(Copied::Saved);
    }

    /// Keeps each `state` list that this run changed for the next bar. The run has closed its bar.
    pub(super) fn close_bar(&mut self) {
        self.copy_changed(Copied::Now);
    }

    /// Copies the items that the copy `from` of each changed list has to its other copy.
    fn copy_changed(&mut self, from: Copied) {
        let mut changed = mem::take(&mut self.changed);
        for index in changed.drain(..) {
            let Some(held) = self.list_mut(index) else {
                continue;
            };
            held.is_changed = false;
            if from == Copied::Now {
                held.saved = held.now;
            } else {
                held.now = held.saved;
            }
            let Held { list, now, .. } = *held;
            for place in 0..now.length {
                let Some(row) = now.row(place, list.capacity) else {
                    continue;
                };
                let saved = row.saturating_add(list.capacity);
                if from == Copied::Now {
                    self.copy_row(list, row, saved);
                } else {
                    self.copy_row(list, saved, row);
                }
            }
        }
        self.changed = changed;
    }

    /// Empties the list `index` where it's declared, unless it's a `state`.
    pub(super) fn declare(&mut self, index: u32) {
        if let Some(held) = self.list_mut(index).filter(|held| !held.list.is_state) {
            held.now = Filled::default();
        }
    }

    /// How many items the list `index` has.
    pub(super) fn size(&self, index: u32) -> u32 {
        self.list(index).map_or(0, |held| held.now.length)
    }

    /// What the next change to the list `index` costs because it's a `state` list that this run hasn't changed: 1
    /// for every 8 values that it held when the last bar closed (LANGUAGE.md §8). That pays for the one copy that
    /// changing it causes.
    pub(super) fn units_of_first_change(&self, index: u32) -> u32 {
        let held = self.list(index);
        let first = held.filter(|found| found.list.is_state && !found.is_changed);
        first.map_or(0, |found| copying(found.saved.length, found.list))
    }

    /// What `remove(place)` on the list `index` costs for the items it moves, which are those older than the
    /// place: 1 for every 8 values.
    pub(super) fn units_of_moving(&self, index: u32, place: Option<u32>) -> u32 {
        self.list(index).zip(place).map_or(0, |(held, removed)| {
            let up_to_it = removed.saturating_add(1);
            copying(held.now.length.saturating_sub(up_to_it), held.list)
        })
    }

    /// Notes that this run changes the list `index`.
    fn note_change(&mut self, index: u32) {
        let first = self
            .list_mut(index)
            .filter(|held| held.list.is_state && !held.is_changed);
        if let Some(held) = first {
            held.is_changed = true;
            self.changed.push(index);
        }
    }

    /// Adds an item with these values as the newest. A full list loses its oldest.
    pub(super) fn push(&mut self, index: u32, item: (&[f64], &[u32])) {
        self.note_change(index);
        let Some(held) = self.list_mut(index) else {
            return;
        };
        let Held { list, now, .. } = *held;
        let next = now.newest.saturating_add(1).checked_rem(list.capacity);
        held.now = Filled {
            newest: next.unwrap_or(0),
            length: now.length.saturating_add(1).min(list.capacity),
        };
        let row = held.now.newest;
        self.write_row(list, row, item);
    }

    /// Replaces the item at `place`, if there's one.
    pub(super) fn set(&mut self, index: u32, place: Option<u32>, item: (&[f64], &[u32])) {
        self.note_change(index);
        if let Some((list, row)) = self.row_at(index, place) {
            self.write_row(list, row, item);
        }
    }

    /// Removes the item at `place`, if there's one, and moves each older one up a place.
    pub(super) fn remove(&mut self, index: u32, place: Option<u32>) {
        self.note_change(index);
        let Some((held, removed)) = self.list(index).copied().zip(place) else {
            return;
        };
        let Held { list, now, .. } = held;
        let Some(mut to) = now.row(removed, list.capacity) else {
            return;
        };
        for older in removed.saturating_add(1)..now.length {
            let Some(from) = now.row(older, list.capacity) else {
                continue;
            };
            self.copy_row(list, from, to);
            to = from;
        }
        if let Some(changed) = self.list_mut(index) {
            changed.now.length = now.length.saturating_sub(1);
        }
    }

    /// Removes every item.
    pub(super) fn remove_all(&mut self, index: u32) {
        self.note_change(index);
        if let Some(held) = self.list_mut(index) {
            held.now = Filled::default();
        }
    }

    /// The values of the item at `place` of the list `index`, if there's one.
    pub(super) fn at(&self, index: u32, place: Option<u32>) -> Option<(&[f64], &[u32])> {
        let (list, row) = self.row_at(index, place)?;
        let nums = self
            .nums
            .get(range(list.start.nums, list.item.nums, row)?)?;
        let words = self
            .words
            .get(range(list.start.words, list.item.words, row)?)?;
        Some((nums, words))
    }

    fn row_at(&self, index: u32, place: Option<u32>) -> Option<(List, u32)> {
        let held = self.list(index)?;
        let row = held.now.row(place?, held.list.capacity)?;
        Some((held.list, row))
    }

    fn write_row(&mut self, list: List, row: u32, (nums, words): (&[f64], &[u32])) {
        write(
            &mut self.nums,
            range(list.start.nums, list.item.nums, row),
            nums,
        );
        write(
            &mut self.words,
            range(list.start.words, list.item.words, row),
            words,
        );
    }

    fn copy_row(&mut self, list: List, from: u32, to: u32) {
        copy(&mut self.nums, (list.start.nums, list.item.nums), from, to);
        copy(
            &mut self.words,
            (list.start.words, list.item.words),
            from,
            to,
        );
    }

    fn list(&self, index: u32) -> Option<&Held> {
        self.held.get(usize::try_from(index).ok()?)
    }

    fn list_mut(&mut self, index: u32) -> Option<&mut Held> {
        self.held.get_mut(usize::try_from(index).ok()?)
    }
}

/// `count` empty values.
fn empty<V: Stored>(count: u32) -> Vec<V> {
    iter::repeat_n(V::EMPTY, usize::try_from(count).unwrap_or(0)).collect()
}

/// What copying `items` items of `list` costs.
const fn copying(items: u32, list: List) -> u32 {
    prices::copying(items.saturating_mul(list.item.values()))
}

/// The places of the row `row` in an array where a list starts at `start` and each of its items has `count`
/// values.
fn range(start: u32, count: u32, row: u32) -> Option<core::ops::Range<usize>> {
    let first = start.checked_add(row.checked_mul(count)?)?;
    let end = first.checked_add(count)?;
    Some(usize::try_from(first).ok()?..usize::try_from(end).ok()?)
}

fn write<V: Copy>(values: &mut [V], places: Option<core::ops::Range<usize>>, item: &[V]) {
    let row = places.and_then(|found| values.get_mut(found));
    for (place, value) in row.into_iter().flatten().zip(item) {
        *place = *value;
    }
}

/// Copies the row `from` of the list whose rows start at `start` and have `count` values to its row `to`.
fn copy<V: Copy>(values: &mut [V], (start, count): (u32, u32), from: u32, to: u32) {
    let rows = range(start, count, from).zip(range(start, count, to));
    if let Some((source, goal)) = rows.filter(|(a, b)| a.end.max(b.end) <= values.len()) {
        values.copy_within(source, goal.start);
    }
}
