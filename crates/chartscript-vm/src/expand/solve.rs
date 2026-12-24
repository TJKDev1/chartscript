//! Which colours each value of the expanded code can have, and the table of all of them (ADR 0027).
//!
//! The values and their inputs make a graph. [`solve`] visits it depth first and gives the values that lead
//! back to each other as one group, a strongly connected component, after every group they get colours
//! from. So the set of each value is worked out once, from finished ones. The search is Tarjan's in the form
//! of Pearce, "A Space-Efficient Algorithm for Finding Strongly Connected Components" (2016), which keeps
//! one number for each value and two lists.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use chartscript_syntax::Span;

use super::colors::{ColorValue, Colors, Input, Made, NOTHING};
use crate::colors::{Color, ColorId, ColorSet, ColorTable};
use crate::error::CompileErrorKind;
use crate::program::Origin;

/// Every colour of a script, and the ones each value can have.
#[derive(Debug)]
pub(super) struct Solved {
    pub(super) table: ColorTable,
    /// By value.
    pub(super) sets: Vec<ColorSet>,
    /// The bytes of everything the search kept, which the tests check.
    #[cfg(test)]
    pub(super) bytes_kept: usize,
}

/// Why the colours of a script can't be worked out, and where.
#[derive(Debug)]
pub(super) struct Refused {
    pub(super) origin: Origin,
    pub(super) kind: CompileErrorKind,
}

/// Works out the colours of every value of `colors`.
pub(super) fn solve(colors: &Colors) -> Result<Solved, Refused> {
    let count = colors.values.len();
    let mut solver = Solver {
        colors,
        solved: Solved {
            table: ColorTable::default(),
            sets: vec![ColorSet::default(); count],
            #[cfg(test)]
            bytes_kept: 0,
        },
        lowest: vec![0; count],
        // A search has each value in one of the two lists, and one inside a group has the group's again.
        path: Vec::with_capacity(count),
        left: Vec::with_capacity(count.saturating_mul(2)),
        fades: BTreeMap::new(),
        asks_left: most_asks(colors),
        lost_count: false,
        too_many: None,
        feeds_back: None,
    };
    solver.write_written();
    solver.search(&Starts::Every, Solver::finish);
    if solver.lost_count {
        return Err(solver.refused(u32::MAX, CompileErrorKind::Internal));
    }
    if let Some(from) = solver.feeds_back {
        return Err(solver.refused(from, CompileErrorKind::MixFeedsBack));
    }
    if let Some(from) = solver.too_many {
        return Err(solver.refused(from, CompileErrorKind::TooManyColors));
    }
    #[cfg(test)]
    {
        solver.solved.bytes_kept = solver.bytes();
    }
    Ok(solver.solved)
}

/// The most times that working out `colors` asks for an input of a value, or for the end of its inputs. A
/// value has two inputs at most, or its links. A search asks for each twice, and working out a set once. A
/// group with a `fade` has two searches, and its sets take two more.
pub(super) fn most_asks(colors: &Colors) -> usize {
    let inputs_and_ends = colors
        .values
        .len()
        .saturating_mul(3)
        .saturating_add(colors.links.len());
    inputs_and_ends.saturating_mul(6)
}

struct Solver<'a> {
    colors: &'a Colors,
    solved: Solved,
    /// 0 until a search gets to the value. Then the lowest number of a value it's known to lead to, where
    /// values are numbered in the order the search gets to them. [`DONE`] once it has its set.
    lowest: Vec<u32>,
    /// The values from the start of the search to where it is. A search inside a group goes on after the
    /// path of the one around it.
    path: Vec<Visit>,
    /// The values the search has left, whose group isn't finished. A value is here or on the path. A search
    /// inside a group leaves its own after that group, which is at the end.
    left: Vec<u32>,
    /// The colour that each colour of the table is at an opacity, by the bits of the opacity.
    fades: BTreeMap<u64, Vec<Option<ColorId>>>,
    /// How many times it may still ask for an input. This ends the work if a bug ever makes it go round.
    asks_left: usize,
    lost_count: bool,
    /// The maker of the first colour that didn't fit in the table.
    too_many: Option<u32>,
    /// The maker of the first `mix` that takes its own colour.
    feeds_back: Option<u32>,
}

const DONE: u32 = u32::MAX;

/// A value on the path of a search.
#[derive(Clone, Copy, Debug)]
struct Visit {
    value: u32,
    /// Where [`Colors::input`] goes on.
    cursor: u32,
    /// Whether it leads to no value that the search got to before it.
    is_first: bool,
}

/// Where a search starts.
enum Starts {
    /// At every value.
    Every,
    /// At the values of the group at these places of [`Solver::left`].
    Group(Range<usize>),
}

/// A search that's going on.
struct Search<'a> {
    /// How many values it has got to.
    visited: u32,
    /// Where its values start in [`Solver::left`].
    first_left: usize,
    /// What it gives each group to, as places of [`Solver::left`]. It leaves the group's values done.
    finish: fn(&mut Solver<'a>, Range<usize>),
}

impl<'a> Solver<'a> {
    fn refused(&self, maker: u32, kind: CompileErrorKind) -> Refused {
        let nowhere = Origin {
            span: Span::new(0, 0),
            call: None,
        };
        let found = self.colors.makers.get(index(maker));
        Refused {
            origin: found.map_or(nowhere, |made| made.origin),
            kind,
        }
    }

    /// Puts the colours that the script and the settings write in the table, in the order the code reads
    /// them.
    fn write_written(&mut self) {
        let colors = self.colors;
        for (from, maker) in (0_u32..).zip(&colors.makers) {
            if let Made::Written(color) = maker.made {
                self.place(Color::Written(color), from);
            }
        }
    }

    /// Goes from each of `starts` to every value it leads to, and gives each group of values that lead back
    /// to each other to `finish`, after the groups it gets colours from. Values that are done are left out.
    fn search(&mut self, starts: &Starts, finish: fn(&mut Self, Range<usize>)) {
        let mut search = Search {
            visited: 0,
            first_left: self.left.len(),
            finish,
        };
        let first_visit = self.path.len();
        let every = match starts {
            Starts::Every => 0..self.colors.values.len(),
            Starts::Group(group) => group.clone(),
        };
        for place in every {
            if self.lost_count {
                return;
            }
            let start = match starts {
                Starts::Every => u32::try_from(place).unwrap_or(u32::MAX),
                Starts::Group(_) => self.member(place),
            };
            if self.lowest_of(start) == 0 {
                self.visit(&mut search, start);
            }
            while self.path.len() > first_visit {
                let Some(visit) = self.path.pop() else {
                    break;
                };
                self.go_on(&mut search, visit);
            }
        }
    }

    /// Puts `value` at the end of the path.
    fn visit(&mut self, search: &mut Search<'a>, value: u32) {
        search.visited = search.visited.saturating_add(1);
        self.set_lowest(value, search.visited);
        self.path.push(Visit {
            value,
            cursor: Colors::first_input(self.value(value)),
            is_first: true,
        });
    }

    /// Looks at the next input of `visit`, which was the last on the path, and puts it back there, or leaves it
    /// after the last input.
    fn go_on(&mut self, search: &mut Search<'a>, visit: Visit) {
        let Visit { value, cursor, .. } = visit;
        let known = self.lowest_of(value);
        if let Some(input) = self.ask(self.value(value), cursor) {
            let lowest = self.lowest_of(input.value);
            if lowest == 0 {
                // It asks for the same input again once that has been visited.
                self.path.push(visit);
                self.visit(search, input.value);
                return;
            }
            let leads_back = lowest < known;
            if leads_back {
                self.set_lowest(value, lowest);
            }
            self.path.push(Visit {
                value,
                cursor: input.next,
                is_first: visit.is_first && !leads_back,
            });
            return;
        }
        self.left.push(value);
        if visit.is_first {
            // The values that lead back to this one were left after it was visited, and so have a number
            // that isn't lower.
            let own = self.left.get(search.first_left..).unwrap_or_default();
            let others = own.iter().rposition(|other| self.lowest_of(*other) < known);
            let before = others.map_or(0, |last| last.saturating_add(1));
            let start = search.first_left.saturating_add(before);
            (search.finish)(self, start..self.left.len());
            self.left.truncate(start);
        }
    }

    /// Works out the sets of `group`, whose inputs outside it are done. It goes on after an error, because one
    /// that comes later can be the one to report.
    fn finish(&mut self, group: Range<usize>) {
        // A value alone can't lead to itself: only a name gets colours from later values, and
        // `Colors::add_link` leaves out a link from a name to itself.
        if group.len() == 1 {
            let alone = self.member(group.start);
            let set = self.set_of(alone);
            self.put(alone, set);
        } else {
            self.find_mix(group.clone());
            self.finish_fades(group.clone());
        }
        for place in group {
            self.set_lowest(self.member(place), DONE);
        }
    }

    /// The colours of a value whose inputs are done.
    fn set_of(&mut self, value: u32) -> ColorSet {
        if let ColorValue::Made(from) = self.value(value) {
            match self.made(from) {
                Some(Made::Written(color)) => {
                    let mut set = ColorSet::default();
                    if let Some(id) = self.place(Color::Written(color), from) {
                        set.insert(id);
                    }
                    return set;
                }
                Some(Made::Fade { x, opacity }) => return self.faded(self.set(x), opacity, from),
                Some(Made::Mix { a, b, share }) => {
                    return self.mixed((self.set(a), self.set(b)), share, from);
                }
                None => {}
            }
        }
        self.union_of_done(value)
    }

    /// Notes the first `mix` of `group`, if there's one, as one that feeds back.
    fn find_mix(&mut self, group: Range<usize>) {
        let first = group
            .filter_map(|place| match self.value(self.member(place)) {
                ColorValue::Made(from) => Some(from),
                ColorValue::Nothing
                | ColorValue::Either(..)
                | ColorValue::Name { .. }
                | ColorValue::List(_) => None,
            })
            .filter(|from| matches!(self.made(*from), Some(Made::Mix { .. })))
            .min();
        if let Some(from) = first {
            self.feeds_back = Some(self.feeds_back.map_or(from, |known| known.min(from)));
        }
    }

    /// Works out the sets of values that lead back to each other. If one is a `mix` there's an error, and what
    /// this gives doesn't matter.
    ///
    /// Otherwise a colour that comes in from outside reaches all of them, but only at the opacity of a `fade`
    /// if it can't get past one. So each `fade` has all of those colours at its opacity, and the others get
    /// colours from outside and from the `fade`s that lead to them without another between.
    ///
    /// With `a = fade(b[1], 50%)` and `b = a[1]`, where `a` starts as `up` and `b` as `down`, the colours from
    /// outside are `up` and `down`. The `fade` has both at 50%. `a` has those and `up`, and `b` has what `a`
    /// has and `down`.
    fn finish_fades(&mut self, group: Range<usize>) {
        let mut outside = ColorSet::default();
        for place in group.clone() {
            let value = self.member(place);
            outside.add_all(self.union_of_done(value));
        }
        for place in group.clone() {
            let value = self.member(place);
            let fade = match self.value(value) {
                ColorValue::Made(from) => self.made(from).map(|made| (made, from)),
                ColorValue::Nothing
                | ColorValue::Either(..)
                | ColorValue::Name { .. }
                | ColorValue::List(_) => None,
            };
            if let Some((Made::Fade { opacity, .. }, from)) = fade {
                let set = self.faded(outside, opacity, from);
                self.put(value, set);
                self.set_lowest(value, DONE);
            } else {
                self.set_lowest(value, 0);
            }
        }
        // The `fade`s are done, so this finds the values that lead back to each other without one. It counts
        // from 1 again inside the first search, whose numbers it can't meet: everything the group leads to
        // outside it is done.
        self.search(&Starts::Group(group), Self::finish_equal);
    }

    /// Gives each value of `group` the same set: everything that comes in from outside it.
    fn finish_equal(&mut self, group: Range<usize>) {
        let mut all = ColorSet::default();
        for place in group.clone() {
            let value = self.member(place);
            all.add_all(self.union_of_done(value));
        }
        for place in group {
            let value = self.member(place);
            self.put(value, all);
            self.set_lowest(value, DONE);
        }
    }

    /// The colours of the inputs of `value` that have their sets.
    fn union_of_done(&mut self, value: u32) -> ColorSet {
        let kind = self.value(value);
        let mut set = ColorSet::default();
        let mut cursor = Colors::first_input(kind);
        while let Some(input) = self.ask(kind, cursor) {
            if self.lowest_of(input.value) == DONE {
                set.add_all(self.set(input.value));
            }
            cursor = input.next;
        }
        set
    }

    /// The colours of `set` at `opacity`, which the `fade` `maker` makes.
    fn faded(&mut self, set: ColorSet, opacity: f64, maker: u32) -> ColorSet {
        let mut faded = ColorSet::default();
        for color in set.iter() {
            let place = index(color.index());
            // Thousands of `fade`s can have one opacity, and looking a colour up takes longer than this.
            let known = self.fades.entry(opacity.to_bits()).or_default();
            if let Some(found) = known.get(place).copied().flatten() {
                faded.insert(found);
                continue;
            }
            let Some(made) = self.solved.table.faded(color, opacity) else {
                continue;
            };
            let Some(added) = self.place(made, maker) else {
                return faded;
            };
            faded.insert(added);
            let entries = self.fades.entry(opacity.to_bits()).or_default();
            if let Some(entry) = entries.get_mut(place) {
                *entry = Some(added);
            } else {
                entries.resize(place, None);
                entries.push(Some(added));
            }
        }
        faded
    }

    /// Every colour that the `mix` `maker` makes of one of `a` and one of `b`.
    fn mixed(&mut self, (a, b): (ColorSet, ColorSet), share: f64, maker: u32) -> ColorSet {
        // Thousands of `mix`es can make the same colours, and going through the table once for each is
        // quicker than looking up every pair.
        let mut mixed = self.solved.table.mixes_of(a, b, share);
        if mixed.len() == a.len().saturating_mul(b.len()) {
            return mixed;
        }
        for first in a.iter() {
            for second in b.iter() {
                let color = Color::Mix {
                    a: first,
                    b: second,
                    share,
                    opacity: None,
                };
                let Some(added) = self.place(color, maker) else {
                    return mixed;
                };
                mixed.insert(added);
            }
        }
        mixed
    }

    /// The place of `color`, which `maker` makes, or `None` if the table is full.
    fn place(&mut self, color: Color, maker: u32) -> Option<ColorId> {
        let place = self.solved.table.place(color);
        if place.is_none() {
            self.too_many.get_or_insert(maker);
        }
        place
    }

    /// The bytes that its lists have room for: a set and a number for each value, and the two lists of the
    /// search. The colours at each opacity aren't here, because the table bounds them: at most 256 opacities
    /// with 256 colours each.
    #[cfg(test)]
    const fn bytes(&self) -> usize {
        self.solved
            .sets
            .capacity()
            .strict_mul(size_of::<ColorSet>())
            .strict_add(self.lowest.capacity().strict_mul(size_of::<u32>()))
            .strict_add(self.path.capacity().strict_mul(size_of::<Visit>()))
            .strict_add(self.left.capacity().strict_mul(size_of::<u32>()))
    }

    /// [`Colors::input`], as long as it has asks left.
    fn ask(&mut self, value: ColorValue, cursor: u32) -> Option<Input> {
        let Some(left) = self.asks_left.checked_sub(1) else {
            self.lost_count = true;
            self.path.clear();
            return None;
        };
        self.asks_left = left;
        self.colors.input(value, cursor)
    }

    fn made(&self, maker: u32) -> Option<Made> {
        self.colors.makers.get(index(maker)).map(|found| found.made)
    }

    fn value(&self, place: u32) -> ColorValue {
        let found = self.colors.values.get(index(place));
        found.copied().unwrap_or(ColorValue::Nothing)
    }

    /// The value at `place` of [`Self::left`]. One that isn't there is [`NOTHING`].
    fn member(&self, place: usize) -> u32 {
        self.left.get(place).copied().unwrap_or(NOTHING)
    }

    fn set(&self, value: u32) -> ColorSet {
        let found = self.solved.sets.get(index(value));
        found.copied().unwrap_or_default()
    }

    fn put(&mut self, value: u32, set: ColorSet) {
        if let Some(known) = self.solved.sets.get_mut(index(value)) {
            *known = set;
        }
    }

    fn lowest_of(&self, value: u32) -> u32 {
        self.lowest.get(index(value)).copied().unwrap_or(DONE)
    }

    fn set_lowest(&mut self, value: u32, lowest: u32) {
        if let Some(known) = self.lowest.get_mut(index(value)) {
            *known = lowest;
        }
    }
}

fn index(place: u32) -> usize {
    usize::try_from(place).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests;
