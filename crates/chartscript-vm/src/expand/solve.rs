//! Which colours each value of the expanded code can have, and the table of all of them (ADR 0027).
//!
//! The values and their inputs make a graph. [`solve`] visits it depth first, with Tarjan's algorithm,
//! which gives the values that lead back to each other as one group, after every group they get colours
//! from. So the set of each value is worked out once, from finished ones.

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
        done: vec![false; colors.values.len()],
        fades: BTreeMap::new(),
        too_many: None,
        feeds_back: None,
        past_fades: None,
    };
    solver.write_written();
    let mut search = Search::new(colors.values.len());
    for value in 0..colors.values.len() {
        search.visit(u32::try_from(value).unwrap_or(u32::MAX), &mut solver);
    }
    if let Some((from, repeated_by)) = solver.feeds_back {
        return Err(solver.refused(from, CompileErrorKind::MixFeedsBack { repeated_by }));
    }
    if let Some(from) = solver.too_many {
        return Err(solver.refused(from, CompileErrorKind::TooManyColors));
    }
    Ok(solver.solved)
}

struct Solver<'a> {
    colors: &'a Colors,
    solved: Solved,
    /// Whether each value has its set.
    done: Vec<bool>,
    /// The colour that each colour of the table is at an opacity, by the bits of the opacity.
    fades: BTreeMap<u64, Vec<Option<ColorId>>>,
    /// The maker of the first colour that didn't fit in the table.
    too_many: Option<u32>,
    /// The maker of the first `mix` that takes its own colour, and the loop that repeats it, if it's a
    /// loop.
    feeds_back: Option<(u32, Option<Span>)>,
    /// The search through the groups with their `fade`s left out, once there's one.
    past_fades: Option<Search>,
}

impl Solver<'_> {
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
        for (place, value) in self.colors.values.iter().enumerate() {
            let ColorValue::Written { from } = *value else {
                continue;
            };
            let Some(Made::Written(color)) = self.made(from) else {
                continue;
            };
            let mut set = ColorSet::default();
            if let Some(id) = self.place(Color::Written(color), from) {
                set.insert(id);
            }
            if let Some(known) = self.solved.sets.get_mut(place) {
                *known = set;
            }
        }
    }

    fn made(&self, maker: u32) -> Option<Made> {
        self.colors.makers.get(index(maker)).map(|found| found.made)
    }

    /// The opacity or the share of `maker`.
    fn number(&self, maker: u32) -> f64 {
        match self.made(maker) {
            Some(Made::With(number)) => number,
            // Only a `fade` and a `mix` are asked for one.
            Some(Made::Written(_) | Made::ByLoop) | None => f64::NAN,
        }
    }

    fn value(&self, place: u32) -> ColorValue {
        let found = self.colors.values.get(index(place));
        found.copied().unwrap_or(ColorValue::Nothing)
    }

    fn set(&self, value: u32) -> ColorSet {
        let found = self.solved.sets.get(index(value));
        found.copied().unwrap_or_default()
    }

    /// Every input of the value at `place`.
    fn inputs(&self, place: u32) -> impl Iterator<Item = u32> {
        let mut after = None;
        core::iter::from_fn(move || {
            let (input, next) = self.input(place, after)?;
            after = Some(next);
            Some(input)
        })
    }

    fn finish_one(&mut self, value: u32) {
        let mut set = self.set(value);
        match self.value(value) {
            // They have theirs from the start.
            ColorValue::Nothing | ColorValue::Written { .. } => {}
            ColorValue::Either(..) | ColorValue::Kept { .. } | ColorValue::Repeated { .. } => {
                // One can lead straight back to itself, which adds nothing.
                set.add_all(self.union_of_done(value));
            }
            ColorValue::Fade { x, from } => set = self.faded(self.set(x), from),
            ColorValue::Mix { a, b, from } => set = self.mixed(self.set(a), self.set(b), from),
        }
        self.put(value, set);
    }

    /// Notes the first `mix` of `group` as one that feeds back, and says whether there's one.
    fn find_mix(&mut self, group: &[u32]) -> bool {
        let makers = group.iter().filter_map(|value| match self.value(*value) {
            ColorValue::Mix { from, .. } => Some(from),
            ColorValue::Nothing
            | ColorValue::Written { .. }
            | ColorValue::Either(..)
            | ColorValue::Kept { .. }
            | ColorValue::Repeated { .. }
            | ColorValue::Fade { .. } => None,
        });
        let Some(first) = makers.min() else {
            return false;
        };
        if self.feeds_back.is_none_or(|(known, _)| first < known) {
            self.feeds_back = Some((first, self.repeated_by(group)));
        }
        true
    }

    /// The outermost loop whose passes lead from a value of `group` back to it, unless history does.
    fn repeated_by(&self, group: &[u32]) -> Option<Span> {
        let mut outermost = None;
        for value in group {
            match self.value(*value) {
                ColorValue::Kept { .. } => return None,
                // The loops around one start before it.
                ColorValue::Repeated { from, .. } => {
                    outermost = Some(outermost.map_or(from, |known: u32| known.min(from)));
                }
                ColorValue::Nothing
                | ColorValue::Written { .. }
                | ColorValue::Either(..)
                | ColorValue::Fade { .. }
                | ColorValue::Mix { .. } => {}
            }
        }
        let found = self.colors.makers.get(index(outermost?))?;
        Some(found.origin.span)
    }

    /// Works out the sets of values that lead back to each other. Without a `mix`, a colour that comes in
    /// from outside reaches all of them, but only at the opacity of a `fade` if it can't get past one. So
    /// each `fade` has all of those colours at its opacity, and the others get colours from outside and from
    /// the `fade`s that lead to them without another between.
    fn finish_group(&mut self, group: &[u32]) {
        if self.find_mix(group) {
            return;
        }
        let mut outside = ColorSet::default();
        for value in group {
            outside.add_all(self.union_of_done(*value));
        }
        for value in group {
            if let ColorValue::Fade { from, .. } = self.value(*value) {
                let set = self.faded(outside, from);
                self.put(*value, set);
                self.set_done(*value);
            }
        }
        // No value is in two groups, so one search does for all of them.
        let mut search = self
            .past_fades
            .take()
            .unwrap_or_else(|| Search::new(self.colors.values.len()));
        for value in group {
            if !self.is_done(*value) {
                search.visit(*value, &mut PastFades(self));
            }
        }
        self.past_fades = Some(search);
    }

    /// The colours of the inputs of `value` that have their sets.
    fn union_of_done(&self, value: u32) -> ColorSet {
        let mut set = ColorSet::default();
        for input in self.inputs(value).filter(|input| self.is_done(*input)) {
            set.add_all(self.set(input));
        }
        set
    }

    /// The colours of `set` at the opacity of the `fade` `maker`.
    fn faded(&mut self, set: ColorSet, maker: u32) -> ColorSet {
        let opacity = self.number(maker);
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
    fn mixed(&mut self, a: ColorSet, b: ColorSet, maker: u32) -> ColorSet {
        let pairs = a.len().saturating_mul(b.len());
        // Each pair is a colour of its own, so more than the table holds don't fit.
        if usize::try_from(pairs).unwrap_or(usize::MAX) > MAX_COLORS {
            self.too_many.get_or_insert(maker);
            return ColorSet::default();
        }
        let share = self.number(maker);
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

    fn is_done(&self, value: u32) -> bool {
        self.done.get(index(value)).copied().unwrap_or_default()
    }

    fn set_done(&mut self, value: u32) {
        if let Some(done) = self.done.get_mut(index(value)) {
            *done = true;
        }
    }

    fn put(&mut self, value: u32, set: ColorSet) {
        if let Some(known) = self.solved.sets.get_mut(index(value)) {
            *known = set;
        }
    }
}

/// What [`Search`] goes through.
trait Graph {
    /// The next input of `value`, and what to ask with for the one after it: `None` for the first.
    fn input(&self, value: u32, after: Option<u32>) -> Option<(u32, u32)>;

    /// Called for each group of values that lead back to each other, after the groups that lead to it.
    fn finish(&mut self, group: &[u32]);
}

impl Graph for Solver<'_> {
    fn input(&self, value: u32, after: Option<u32>) -> Option<(u32, u32)> {
        let kind = self.value(value);
        let next = after.unwrap_or_else(|| Colors::first_input(kind));
        self.colors.input(kind, next)
    }

    fn finish(&mut self, group: &[u32]) {
        if self.too_many.is_none() {
            if let [alone] = group {
                self.finish_one(*alone);
            } else {
                self.finish_group(group);
            }
        } else if group.len() > 1 {
            self.find_mix(group);
        }
        for value in group {
            self.set_done(*value);
        }
    }
}

/// The values that aren't done yet: those of one group without its `fade`s.
struct PastFades<'s, 'a>(&'s mut Solver<'a>);

impl Graph for PastFades<'_, '_> {
    fn input(&self, value: u32, after: Option<u32>) -> Option<(u32, u32)> {
        let mut found = self.0.input(value, after)?;
        while self.0.is_done(found.0) {
            found = self.0.input(value, Some(found.1))?;
        }
        Some(found)
    }

    fn finish(&mut self, group: &[u32]) {
        let mut all = ColorSet::default();
        for value in group {
            all.add_all(self.0.union_of_done(*value));
        }
        for value in group {
            self.0.put(*value, all);
            self.0.set_done(*value);
        }
    }
}

/// A depth-first search for the groups of values that lead back to each other.
#[derive(Debug)]
struct Search {
    /// For each value 0 until the search gets to it, then the smallest number of a value on the way that
    /// it's known to lead to, and [`FINISHED`] once its group is.
    lowest: Vec<u32>,
    /// The values the search got to whose group isn't finished.
    open: Vec<u32>,
    /// The way from the start to where the search is.
    way: Vec<Visit>,
    visited: u32,
}

const FINISHED: u32 = u32::MAX;

#[derive(Clone, Copy, Debug)]
struct Visit {
    value: u32,
    /// Its place in the order the search got to them, from 1.
    number: u32,
    /// Which input comes next.
    after: Option<u32>,
}

impl Search {
    fn new(values: usize) -> Self {
        Self {
            lowest: vec![0; values],
            open: Vec::new(),
            way: Vec::new(),
            visited: 0,
        }
    }

    /// Finishes the group of `start`, and every group that leads to it and isn't finished yet.
    fn visit(&mut self, start: u32, graph: &mut impl Graph) {
        if self.lowest_of(start) == 0 {
            self.enter(start);
        }
        while let Some(visit) = self.way.last_mut() {
            let value = visit.value;
            if let Some((input, next)) = graph.input(value, visit.after) {
                visit.after = Some(next);
                match self.lowest_of(input) {
                    0 => self.enter(input),
                    FINISHED => {}
                    known => self.lower(value, known),
                }
                continue;
            }
            let number = visit.number;
            self.way.pop();
            let lowest = self.lowest_of(value);
            if let Some(from) = self.way.last().map(|before| before.value)
                && lowest < number
            {
                self.lower(from, lowest);
            }
            if lowest == number {
                self.finish(value, graph);
            }
        }
    }

    fn enter(&mut self, value: u32) {
        self.visited = self.visited.saturating_add(1);
        if let Some(lowest) = self.lowest.get_mut(index(value)) {
            *lowest = self.visited;
        }
        self.open.push(value);
        self.way.push(Visit {
            value,
            number: self.visited,
            after: None,
        });
    }

    /// Finishes the group of `first`, the one of it that the search got to first.
    fn finish(&mut self, first: u32, graph: &mut impl Graph) {
        let start = self.open.iter().rposition(|value| *value == first);
        let group = self.open.split_off(start.unwrap_or_default());
        graph.finish(&group);
        for value in group {
            if let Some(lowest) = self.lowest.get_mut(index(value)) {
                *lowest = FINISHED;
            }
        }
    }

    fn lowest_of(&self, value: u32) -> u32 {
        self.lowest.get(index(value)).copied().unwrap_or(FINISHED)
    }

    fn lower(&mut self, value: u32, to: u32) {
        if let Some(lowest) = self.lowest.get_mut(index(value)) {
            *lowest = to.min(*lowest);
        }
    }
}

fn index(place: u32) -> usize {
    usize::try_from(place).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests;
