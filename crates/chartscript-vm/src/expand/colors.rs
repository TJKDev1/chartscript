//! Where each colour value of the expanded code gets its colours from (ADR 0027).
//!
//! The expander tells [`Colors`] about each instruction and each [`ColorStep`] as it writes them. It
//! notes a *value* for whatever can have colours of its own: a written colour, a `fade`, a `mix`, a
//! place where ways through the code meet, and a name's colours from bar to bar or from pass to
//! pass. A copy is the same value again. So the values and the ways between them make a graph, which
//! [`solve`](super::solve) goes through once the script is expanded.

use alloc::vec::Vec;

use super::constants::Constants;
use crate::colors::WrittenColor;
use crate::instruction::{Access, File, Final, Instruction};
use crate::ir::{ColorStep, Global};
use crate::program::Origin;
use crate::settings::InputValue;

/// The most values and ways between them that the compiler keeps, 4 for each operation a script can have.
/// Working them out takes about 100 bytes for each, so it bounds the memory (ADR 0027).
pub(super) const MOST_VALUES: usize = 1_000_000;

/// The value without colours: a number's register, a bool, or `na`.
pub(super) const NOTHING: u32 = 0;

/// No way.
const NONE: u32 = u32::MAX;

/// What a colour value gets its colours from. Other values are places in [`Colors::values`], and `from`
/// is one in [`Colors::makers`].
#[derive(Clone, Copy, Debug)]
pub(super) enum ColorValue {
    Nothing,
    /// One colour, which the script or a setting writes.
    Written {
        from: u32,
    },
    /// Either of two.
    Either(u32, u32),
    /// What a name has at the end of a run, for the bars after it.
    Kept {
        first_way: u32,
    },
    /// What a name has at the start of a pass of a loop.
    Repeated {
        first_way: u32,
        from: u32,
    },
    Fade {
        x: u32,
        from: u32,
    },
    Mix {
        a: u32,
        b: u32,
        from: u32,
    },
}

impl ColorValue {
    /// A kept one that gets no colours yet.
    pub(super) const fn kept() -> Self {
        Self::Kept { first_way: NONE }
    }

    /// One that the loop `from` repeats, which gets no colours yet.
    pub(super) const fn repeated(from: u32) -> Self {
        Self::Repeated {
            first_way: NONE,
            from,
        }
    }
}

/// The operation that makes a colour, or the loop that repeats one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Maker {
    pub(super) origin: Origin,
    pub(super) made: Made,
}

/// What a [`Maker`] makes its colours with.
#[derive(Clone, Copy, Debug)]
pub(super) enum Made {
    Written(WrittenColor),
    /// The opacity of a `fade` or the share of a `mix`.
    With(f64),
    ByLoop,
}

/// Another value that a kept or a repeated one gets colours from, and the way after this one.
#[derive(Clone, Copy, Debug)]
struct Way {
    from: u32,
    next: u32,
}

/// The colour values of the code expanded so far.
#[derive(Debug)]
pub(super) struct Colors {
    pub(super) values: Vec<ColorValue>,
    pub(super) makers: Vec<Maker>,
    ways: Vec<Way>,
    /// The value in each word register.
    held: Vec<u32>,
    /// The colour of each global word register, if it has one that no expanded code has read yet.
    unread: Vec<Option<WrittenColor>>,
    /// The value in each place of the bodies being expanded.
    places: Vec<u32>,
    /// The value in each word slot of the `state`s.
    slots: Vec<u32>,
    /// How many times something asked for an input, which the tests check.
    #[cfg(test)]
    pub(super) asked: core::cell::Cell<usize>,
}

impl Colors {
    /// Starts with the global registers `globals`, with the inputs at `inputs`.
    pub(super) fn new(globals: &[Global<u32>], inputs: &[Option<InputValue>]) -> Self {
        let unread = globals.iter().map(|global| match global {
            Global::Color(color) => Some(*color),
            Global::Input(index) => match inputs.get(*index).copied().flatten() {
                Some(InputValue::Color(color)) => Some(color),
                _ => None,
            },
            Global::Constant(_) | Global::Bar(_) => None,
        });
        Self {
            values: Vec::from([ColorValue::Nothing]),
            makers: Vec::new(),
            ways: Vec::new(),
            held: Vec::new(),
            unread: unread.collect(),
            places: Vec::new(),
            slots: Vec::new(),
            #[cfg(test)]
            asked: core::cell::Cell::new(0),
        }
    }

    /// Whether there are more values and ways than the compiler keeps.
    pub(super) const fn is_full(&self) -> bool {
        self.size() > MOST_VALUES
    }

    /// How many values and ways there are.
    pub(super) const fn size(&self) -> usize {
        self.values.len().saturating_add(self.ways.len())
    }

    /// Notes what `instruction`, of the operation at `origin`, leaves in the registers it writes.
    pub(super) fn note(&mut self, instruction: Final, constants: &Constants, origin: Origin) {
        let words = |access| {
            move |used: &crate::instruction::Use<u32>| {
                used.file == File::Word && used.access == access
            }
        };
        for used in instruction.uses().filter(words(Access::Read)) {
            for register in registers(used.first, used.count) {
                self.read(register, origin);
            }
        }
        if let Instruction::CopyWords { to, from, count } = instruction {
            for by in 0..count {
                let value = self.in_register(from.0.saturating_add(by));
                self.set(to.0.saturating_add(by), value);
            }
            return;
        }
        if let Instruction::StartWords {
            to,
            first,
            slot,
            count,
        } = instruction
        {
            for by in 0..count {
                let initial = self.in_register(first.0.saturating_add(by));
                let state = self.add(ColorValue::kept());
                self.add_way(state, initial);
                put(&mut self.slots, slot.saturating_add(by), state);
                self.set(to.0.saturating_add(by), state);
            }
            return;
        }
        if let Instruction::SaveWords { slot, from, count } = instruction {
            for by in 0..count {
                let state = at(&self.slots, slot.saturating_add(by));
                self.add_way(state, self.in_register(from.0.saturating_add(by)));
            }
            return;
        }
        let made = self.made_by(instruction, constants, origin);
        for used in instruction.uses().filter(words(Access::Write)) {
            for register in registers(used.first, used.count) {
                self.set(register, made);
            }
        }
    }

    /// The colour value `instruction` works out, if it works out one.
    fn made_by(&mut self, instruction: Final, constants: &Constants, origin: Origin) -> u32 {
        if let Instruction::CoalesceColors { a, b, .. } = instruction {
            return self.either(self.in_register(a.0), self.in_register(b.0));
        }
        // The compiler has checked that both are constants.
        let with = |register| Made::With(constants.value(register).unwrap_or(f64::NAN));
        if let Instruction::Fade { x, opacity, .. } = instruction {
            let faded = self.in_register(x.0);
            let from = self.maker(origin, with(opacity.0));
            return self.add(ColorValue::Fade { x: faded, from });
        }
        if let Instruction::Mix { a, b, share, .. } = instruction {
            let (first, second) = (self.in_register(a.0), self.in_register(b.0));
            let from = self.maker(origin, with(share.0));
            return self.add(ColorValue::Mix {
                a: first,
                b: second,
                from,
            });
        }
        NOTHING
    }

    /// Notes what `step`, at `origin`, says about the places of a body, whose first is `base`, with its
    /// registers from `register` on.
    pub(super) fn step(&mut self, step: ColorStep, base: u32, register: u32, origin: Origin) {
        let place_at = |place: u32| base.saturating_add(place);
        match step {
            ColorStep::Recall { place, count, .. } => {
                for by in 0..count {
                    let value = self.in_place(place_at(place).saturating_add(by));
                    self.set(register.saturating_add(by), value);
                }
            }
            ColorStep::Note { place, count, .. } | ColorStep::Add { place, count, .. } => {
                let is_added = matches!(step, ColorStep::Add { .. });
                for by in 0..count {
                    let to = place_at(place).saturating_add(by);
                    let from = register.saturating_add(by);
                    self.read(from, origin);
                    let value = self.in_register(from);
                    let known = if is_added { self.in_place(to) } else { NOTHING };
                    let result = self.either(known, value);
                    put(&mut self.places, to, result);
                }
            }
            ColorStep::Clear { place, count } => {
                for to in registers(place_at(place), count) {
                    put(&mut self.places, to, NOTHING);
                }
            }
            ColorStep::Keep { place, count } => {
                for to in registers(place_at(place), count) {
                    let kept = self.add(ColorValue::kept());
                    put(&mut self.places, to, kept);
                }
            }
            ColorStep::Copy { place, from, count } => {
                self.each_pair((place_at(place), place_at(from), count), |_, _, value| {
                    value
                });
            }
            ColorStep::Join { place, with, count } => {
                self.each_pair((place_at(place), place_at(with), count), Self::either);
            }
            ColorStep::Repeat { place, count } => self.repeat(place_at(place), count, origin),
            ColorStep::Again { place, end, count } => {
                self.each_pair(
                    (place_at(place), place_at(end), count),
                    |colors, value, from| {
                        colors.add_way(value, from);
                        value
                    },
                );
            }
        }
    }

    /// Has the passes of the loop at `origin` add to the `count` places from `first` on.
    fn repeat(&mut self, first: u32, count: u32, origin: Origin) {
        let from = self.maker(origin, Made::ByLoop);
        for to in registers(first, count) {
            let before = self.in_place(to);
            let repeated = self.add(ColorValue::repeated(from));
            self.add_way(repeated, before);
            put(&mut self.places, to, repeated);
        }
    }

    /// Gives each of `count` places from `to` on what `change` makes of what's in it and in the place as
    /// far from `from`.
    fn each_pair(
        &mut self,
        (to, from, count): (u32, u32, u32),
        change: impl Fn(&mut Self, u32, u32) -> u32,
    ) {
        for by in 0..count {
            let place = to.saturating_add(by);
            let known = self.in_place(place);
            let other = self.in_place(from.saturating_add(by));
            let value = change(self, known, other);
            put(&mut self.places, place, value);
        }
    }

    /// Notes what a read of history leaves in `to`. It reads the values at `now`, or as they are at the
    /// end of a run, which is at the place `end` if that's something else. `back` is how many bars ago it
    /// reads, if that's a constant.
    pub(super) fn note_history(
        &mut self,
        (to, now, count): (u32, u32, u32),
        end: Option<u32>,
        back: Option<f64>,
    ) {
        for by in 0..count {
            let value = self.in_register(now.saturating_add(by));
            let last = end.map_or(value, |place| self.in_place(place.saturating_add(by)));
            let read = match back {
                Some(bars) if bars < 1.0 => value,
                Some(_) => last,
                None => self.either(value, last),
            };
            self.set(to.saturating_add(by), read);
        }
    }

    /// Forgets the places from `base` on, of a body that has ended.
    pub(super) fn close(&mut self, base: u32) {
        self.places.truncate(index(base));
    }

    /// The value in the word register `register`.
    pub(super) fn in_register(&self, register: u32) -> u32 {
        at(&self.held, register)
    }

    /// The next value that the one at `value` gets colours from, after the place `after` of the one
    /// before, or the first for [`Self::first_input`].
    pub(super) fn input(&self, value: ColorValue, after: u32) -> Option<(u32, u32)> {
        #[cfg(test)]
        self.asked.update(|asked| asked.strict_add(1));
        let inputs = match value {
            ColorValue::Nothing | ColorValue::Written { .. } => return None,
            ColorValue::Kept { .. } | ColorValue::Repeated { .. } => {
                let way = self.ways.get(usize::try_from(after).ok()?)?;
                return Some((way.from, way.next));
            }
            ColorValue::Either(a, b) | ColorValue::Mix { a, b, .. } => [Some(a), Some(b)],
            ColorValue::Fade { x, .. } => [Some(x), None],
        };
        let input = inputs
            .get(usize::try_from(after).ok()?)
            .copied()
            .flatten()?;
        Some((input, after.saturating_add(1)))
    }

    /// Where the inputs of `value` start, for [`Self::input`].
    pub(super) const fn first_input(value: ColorValue) -> u32 {
        match value {
            ColorValue::Kept { first_way } | ColorValue::Repeated { first_way, .. } => first_way,
            ColorValue::Nothing
            | ColorValue::Written { .. }
            | ColorValue::Either(..)
            | ColorValue::Fade { .. }
            | ColorValue::Mix { .. } => 0,
        }
    }

    /// Makes the value of a global register that's read for the first time.
    fn read(&mut self, register: u32, origin: Origin) {
        let global = self.unread.get_mut(index(register));
        if let Some(color) = global.and_then(Option::take) {
            let from = self.maker(origin, Made::Written(color));
            let written = self.add(ColorValue::Written { from });
            self.set(register, written);
        }
    }

    /// A value with the colours of both `a` and `b`.
    fn either(&mut self, a: u32, b: u32) -> u32 {
        if a == b || b == NOTHING {
            return a;
        }
        if a == NOTHING {
            return b;
        }
        self.add(ColorValue::Either(a, b))
    }

    fn add(&mut self, value: ColorValue) -> u32 {
        let place = length(&self.values);
        self.values.push(value);
        place
    }

    fn maker(&mut self, origin: Origin, made: Made) -> u32 {
        let place = length(&self.makers);
        self.makers.push(Maker { origin, made });
        place
    }

    /// Notes that `value`, a kept or a repeated one, gets the colours of `from` too.
    pub(super) fn add_way(&mut self, value: u32, from: u32) {
        if from == NOTHING || from == value {
            return;
        }
        let way = length(&self.ways);
        if let Some(ColorValue::Kept { first_way } | ColorValue::Repeated { first_way, .. }) =
            self.values.get_mut(index(value))
        {
            let next = core::mem::replace(first_way, way);
            self.ways.push(Way { from, next });
        }
    }

    fn set(&mut self, register: u32, value: u32) {
        put(&mut self.held, register, value);
    }

    fn in_place(&self, place: u32) -> u32 {
        at(&self.places, place)
    }
}

/// The `count` registers or places from `first` on.
fn registers(first: u32, count: u32) -> impl Iterator<Item = u32> {
    first..first.saturating_add(count)
}

/// The value at `place` of `list`, which is nothing if it never got one.
fn at(list: &[u32], place: u32) -> u32 {
    list.get(index(place)).copied().unwrap_or(NOTHING)
}

/// Puts `value` at `place` of `list`, and makes the list longer for a value that needs it.
fn put(list: &mut Vec<u32>, place: u32, value: u32) {
    let position = index(place);
    if position >= list.len() {
        if value == NOTHING {
            return;
        }
        list.resize(position.saturating_add(1), NOTHING);
    }
    if let Some(found) = list.get_mut(position) {
        *found = value;
    }
}

fn index(place: u32) -> usize {
    usize::try_from(place).unwrap_or(usize::MAX)
}

/// The length of `list`, which [`MOST_VALUES`] or the operations keep far below the end of a `u32`.
fn length<T>(list: &[T]) -> u32 {
    u32::try_from(list.len()).unwrap_or(u32::MAX)
}
