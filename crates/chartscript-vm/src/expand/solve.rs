//! Which colours each value of the expanded code can have, and the table of all of them (ADR 0027).
//!
//! The values and their inputs make a graph. [`solve`] visits it depth first, with Tarjan's algorithm in
//! the form that needs the least memory (Pearce, 2016). It gives the values that lead back to each other
//! as one group, after every group they get colours from. So the set of each value is worked out once,
//! from finished ones.

use alloc::collections::BTreeMap;
use alloc::vec;
use alloc::vec::Vec;

use chartscript_syntax::Span;

use super::colors::{ColorValue, Colors, Made};
use crate::colors::{Color, ColorId, ColorSet, ColorTable, MAX_COLORS};
use crate::error::CompileErrorKind;
use crate::program::Origin;

/// Every colour of a script, and the ones each value can have.
#[derive(Debug)]
pub(super) struct Solved {
    pub(super) table: ColorTable,
    /// By value.
    pub(super) sets: Vec<ColorSet>,
}

/// Why the colours of a script can't be worked out, and where.
#[derive(Debug)]
pub(super) struct Refused {
    pub(super) origin: Origin,
    pub(super) kind: CompileErrorKind,
}

/// Works out the colours of every value of `colors`.
pub(super) fn solve(colors: &Colors) -> Result<Solved, Refused> {
    let mut solver = Solver {
        colors,
        solved: Solved {
            table: ColorTable::default(),
            sets: vec![ColorSet::default(); colors.values.len()],
        },
        lowest: vec![0; colors.values.len()],
        fades: BTreeMap::new(),
        too_many: None,
        feeds_back: None,
    };
    solver.write_written();
    let every = 0..u32::try_from(colors.values.len()).unwrap_or(u32::MAX);
    solver.search(every, Solver::finish);
    if let Some(from) = solver.feeds_back {
        return Err(solver.refused(from, CompileErrorKind::MixFeedsBack));
    }
    if let Some(from) = solver.too_many {
        return Err(solver.refused(from, CompileErrorKind::TooManyColors));
    }
    Ok(solver.solved)
}

struct Solver<'a> {
    colors: &'a Colors,
    solved: Solved,
    /// For each value 0 until a search gets to it, then the smallest number of a value that it's known to
    /// lead to, and [`DONE`] once it has its set.
    lowest: Vec<u32>,
    /// The colour that each colour of the table is at an opacity, by the bits of the opacity.
    fades: BTreeMap<u64, Vec<Option<ColorId>>>,
    /// The maker of the first colour that didn't fit in the table.
    too_many: Option<u32>,
    /// The maker of the first `mix` that takes its own colour.
    feeds_back: Option<u32>,
}

const DONE: u32 = u32::MAX;

/// A value on the way from the start of a search to where it is.
#[derive(Clone, Copy, Debug)]
struct Visit {
    value: u32,
    /// What to ask with for its next input.
    after: u32,
    /// Whether it leads to no value that the search got to before it.
    is_first: bool,
}

/// Where a search is.
struct Search<'a> {
    way: Vec<Visit>,
    /// The values it has left, whose group isn't finished. A value is here or on the way.
    left: Vec<u32>,
    /// How many values it has got to.
    visited: u32,
    /// What it gives each group to, which leaves the group's values done.
    finish: fn(&mut Solver<'a>, &[u32]),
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
    /// to each other to `finish`, after the groups it gets colours from. `finish` leaves them done. Those
    /// that are done already are left out.
    fn search(&mut self, starts: impl Iterator<Item = u32>, finish: fn(&mut Self, &[u32])) {
        let mut search = Search {
            way: Vec::new(),
            left: Vec::new(),
            visited: 0,
            finish,
        };
        for start in starts {
            if self.lowest_of(start) == 0 {
                self.visit(&mut search, start);
            }
            while let Some(visit) = search.way.last().copied() {
                self.go_on(&mut search, visit);
            }
        }
    }

    /// Puts `value` at the end of the way.
    fn visit(&mut self, search: &mut Search<'a>, value: u32) {
        search.visited = search.visited.saturating_add(1);
        self.set_lowest(value, search.visited);
        search.way.push(Visit {
            value,
            after: Colors::first_input(self.value(value)),
            is_first: true,
        });
    }

    /// Looks at the next input of `visit`, the last on the way, or leaves it after the last input.
    fn go_on(&mut self, search: &mut Search<'a>, visit: Visit) {
        let Visit { value, .. } = visit;
        let known = self.lowest_of(value);
        if let Some((input, after)) = self.colors.input(self.value(value), visit.after) {
            let lowest = self.lowest_of(input);
            if lowest == 0 {
                // It asks for the same input again once that has been visited.
                self.visit(search, input);
                return;
            }
            let leads_back = lowest < known;
            if leads_back {
                self.set_lowest(value, lowest);
            }
            if let Some(last) = search.way.last_mut() {
                last.after = after;
                last.is_first = visit.is_first && !leads_back;
            }
            return;
        }
        search.way.pop();
        search.left.push(value);
        if visit.is_first {
            // The values that lead back to this one were left after it was visited, and so have a number
            // that isn't lower.
            let others = search
                .left
                .iter()
                .rposition(|other| self.lowest_of(*other) < known);
            let group = search
                .left
                .split_off(others.map_or(0, |last| last.saturating_add(1)));
            (search.finish)(self, &group);
        }
    }

    /// Works out the sets of `group`, whose inputs outside it are done.
    fn finish(&mut self, group: &[u32]) {
        if let [alone] = group {
            if self.too_many.is_none() {
                let set = self.set_of(*alone);
                self.put(*alone, set);
            }
        } else if !self.find_mix(group) && self.too_many.is_none() {
            self.finish_fades(group);
        }
        for value in group {
            self.set_lowest(*value, DONE);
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

    /// Notes the first `mix` of `group` as one that feeds back, and says whether there's one.
    fn find_mix(&mut self, group: &[u32]) -> bool {
        let makers = group.iter().filter_map(|value| match self.value(*value) {
            ColorValue::Made(from) => Some(from),
            ColorValue::Nothing | ColorValue::Either(..) | ColorValue::Name { .. } => None,
        });
        let first = makers
            .filter(|from| matches!(self.made(*from), Some(Made::Mix { .. })))
            .min();
        if let Some(from) = first {
            self.feeds_back = Some(self.feeds_back.map_or(from, |known| known.min(from)));
        }
        first.is_some()
    }

    /// Works out the sets of values that lead back to each other, none of them a `mix`. A colour that comes
    /// in from outside reaches all of them, but only at the opacity of a `fade` if it can't get past one. So
    /// each `fade` has all of those colours at its opacity, and the others get colours from outside and from
    /// the `fade`s that lead to them without another between.
    fn finish_fades(&mut self, group: &[u32]) {
        let mut outside = ColorSet::default();
        for value in group {
            outside.add_all(self.union_of_done(*value));
        }
        for value in group {
            let fade = match self.value(*value) {
                ColorValue::Made(from) => self.made(from).map(|made| (made, from)),
                ColorValue::Nothing | ColorValue::Either(..) | ColorValue::Name { .. } => None,
            };
            if let Some((Made::Fade { opacity, .. }, from)) = fade {
                let set = self.faded(outside, opacity, from);
                self.put(*value, set);
                self.set_lowest(*value, DONE);
            } else {
                self.set_lowest(*value, 0);
            }
        }
        // The `fade`s are done, so this finds the values that lead back to each other without one.
        self.search(group.iter().copied(), Solver::finish_equal);
    }

    /// Gives each value of `group` the same set: everything that comes in from outside it.
    fn finish_equal(&mut self, group: &[u32]) {
        let mut all = ColorSet::default();
        for value in group {
            all.add_all(self.union_of_done(*value));
        }
        for value in group {
            self.put(*value, all);
            self.set_lowest(*value, DONE);
        }
    }

    /// The colours of the inputs of `value` that have their sets.
    fn union_of_done(&self, value: u32) -> ColorSet {
        let kind = self.value(value);
        let mut set = ColorSet::default();
        let mut after = Colors::first_input(kind);
        while let Some((input, next)) = self.colors.input(kind, after) {
            if self.lowest_of(input) == DONE {
                set.add_all(self.set(input));
            }
            after = next;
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
            if entries.len() <= place {
                entries.resize(place.saturating_add(1), None);
            }
            if let Some(entry) = entries.get_mut(place) {
                *entry = Some(added);
            }
        }
        faded
    }

    /// Every colour that the `mix` `maker` makes of one of `a` and one of `b`.
    fn mixed(&mut self, (a, b): (ColorSet, ColorSet), share: f64, maker: u32) -> ColorSet {
        let pairs = a.len().saturating_mul(b.len());
        // Each pair is a colour of its own, so more than the table holds don't fit.
        if usize::try_from(pairs).unwrap_or(usize::MAX) > MAX_COLORS {
            self.too_many.get_or_insert(maker);
            return ColorSet::default();
        }
        // Thousands of `mix`es can make the same colours, and going through the table once for each is
        // quicker than looking up every pair.
        let mut mixed = self.solved.table.mixes_of(a, b, share);
        if mixed.len() == pairs {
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

    fn made(&self, maker: u32) -> Option<Made> {
        self.colors.makers.get(index(maker)).map(|found| found.made)
    }

    fn value(&self, place: u32) -> ColorValue {
        let found = self.colors.values.get(index(place));
        found.copied().unwrap_or(ColorValue::Nothing)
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
