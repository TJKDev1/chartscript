//! Where each colour value of the expanded code gets its colours from (ADR 0027).
//!
//! The expander tells [`Colors`] about each instruction and each [`ColorStep`] as it writes them. It
//! notes a *value* for each colour that's written or made, for each choice between two values, and for
//! each name that a statement assigns again. A copy is the same value again. [`solve`](super::solve) goes
//! through all of them once the script is expanded.
//!
//! An operation adds fewer than 8 values and 8 links for each unit it costs, because it costs 1 more for
//! every 8 values that it copies (ADR 0023). So the 250,000 operations bound the memory.

use alloc::vec::Vec;

use super::constants::Constants;
use crate::colors::WrittenColor;
use crate::instruction::{Access, File, Final, Instruction, Use};
use crate::ir::{ColorStep, Global};
use crate::program::Origin;
use crate::settings::InputValue;

/// The value without colours: a number's register, a bool, or `na`.
pub(super) const NOTHING: u32 = 0;

/// The end of a name's links.
const NO_LINK: u32 = u32::MAX;

/// What a colour value gets its colours from. Other values are places in [`Colors::values`].
#[derive(Clone, Copy, Debug)]
pub(super) enum ColorValue {
    Nothing,
    /// The operation at this place in [`Colors::makers`] makes them.
    Made(u32),
    /// Either of two values.
    Either(u32, u32),
    /// A name that a statement assigns again: its declaration and each assignment are a [`Link`].
    Name {
        newest_link: u32,
    },
}

/// An operation that makes colours.
#[derive(Clone, Copy, Debug)]
pub(super) struct Maker {
    pub(super) origin: Origin,
    pub(super) made: Made,
}

/// What a [`Maker`] makes its colours of.
#[derive(Clone, Copy, Debug)]
pub(super) enum Made {
    /// One colour, which the script or a setting writes.
    Written(WrittenColor),
    Fade {
        x: u32,
        opacity: f64,
    },
    Mix {
        a: u32,
        b: u32,
        share: f64,
    },
}

/// A value that a name is given, and the link noted before this one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Link {
    from: u32,
    next: u32,
}

/// The words of a list's items in [`Colors::list_words`].
#[derive(Clone, Copy, Debug)]
struct ListWords {
    first: u32,
    count: u32,
}

/// A value that another gets colours from, and the cursor of the input after it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Input {
    pub(super) value: u32,
    pub(super) next: u32,
}

/// The colour values of the code expanded so far.
#[derive(Debug)]
pub(super) struct Colors {
    pub(super) values: Vec<ColorValue>,
    pub(super) makers: Vec<Maker>,
    pub(super) links: Vec<Link>,
    /// The value in each word register.
    held: Vec<u32>,
    /// The colour of each global word register, if it has one that no expanded code has read yet.
    unread: Vec<Option<WrittenColor>>,
    /// The value in each place of the bodies being expanded.
    places: Vec<u32>,
    /// For each word of the items of each list, the value that has the colours of everything the script puts there, or
    /// [`NOTHING`] until something reads or writes the word. That's a name, unless the entry stands for one of
    /// several lists.
    list_words: Vec<u32>,
    /// The words of each list there.
    lists: Vec<ListWords>,
    /// How many times something asked for an input, which the tests check.
    #[cfg(test)]
    pub(super) asked: core::cell::Cell<usize>,
}

impl ColorValue {
    /// A name that has no value yet.
    pub(super) const NAME: Self = Self::Name {
        newest_link: NO_LINK,
    };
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
            Global::Constant(_) | Global::Bar(_) | Global::Account(_) => None,
        });
        Self {
            values: Vec::from([ColorValue::Nothing]),
            makers: Vec::new(),
            links: Vec::new(),
            held: Vec::new(),
            unread: unread.collect(),
            places: Vec::new(),
            list_words: Vec::new(),
            lists: Vec::new(),
            #[cfg(test)]
            asked: core::cell::Cell::new(0),
        }
    }

    /// Notes what `instruction`, of the operation at `origin`, leaves in the registers it writes.
    pub(super) fn note(&mut self, instruction: Final, constants: &Constants, origin: Origin) {
        let in_words =
            |access| move |used: &Use<u32>| used.file == File::Word && used.access == access;
        for used in instruction.uses().filter(in_words(Access::Read)) {
            for register in registers(used.first, used.count) {
                self.read(register, origin);
            }
        }
        if let Some((to, from, count)) = copied(instruction) {
            for by in 0..count {
                let value = self.in_register(from.saturating_add(by));
                self.set(to.saturating_add(by), value);
            }
            return;
        }
        if let Instruction::ChangeList {
            list, item, words, ..
        } = instruction
        {
            self.put_in_list(list.0, item.word.0, words.into());
        }
        if let Instruction::CopyList { list, from } = instruction {
            self.copy_list(list.0, from.0);
        }
        if let Instruction::ChooseList { list, from } = instruction {
            self.choose_list(list.0, from.0);
        }
        if let Some((list, to, first, count)) = read_from_list(instruction) {
            for by in 0..count {
                let value = self.word_of_list(list, first.saturating_add(by));
                self.set(to.saturating_add(by), value);
            }
            return;
        }
        let made = self.made_by(instruction, constants, origin);
        for used in instruction.uses().filter(in_words(Access::Write)) {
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
        // The compiler has checked that both are constants from 0 to 1.
        let constant = |register| constants.value(register).unwrap_or(f64::NAN);
        if let Instruction::Fade { x, opacity, .. } = instruction {
            let made = Made::Fade {
                x: self.in_register(x.0),
                opacity: constant(opacity.0),
            };
            return self.make(made, origin);
        }
        if let Instruction::Mix { a, b, share, .. } = instruction {
            let made = Made::Mix {
                a: self.in_register(a.0),
                b: self.in_register(b.0),
                share: constant(share.0),
            };
            return self.make(made, origin);
        }
        NOTHING
    }

    /// Adds the next of the program's lists, whose items have `count` words.
    pub(super) fn add_list(&mut self, count: u32) {
        let first = length(&self.list_words);
        self.lists.push(ListWords { first, count });
        let end = index(first).saturating_add(index(count));
        self.list_words.resize(end, NOTHING);
    }

    /// Notes that the items of the list `from` go into the list `list`.
    fn copy_list(&mut self, list: u32, from: u32) {
        for word in 0..self.words_of(list).count {
            let value = self.word_of_list(from, word);
            let name = self.word_of_list(list, word);
            self.add_link(name, value);
        }
    }

    /// Notes that the entry `list` can stand for the list `from`. Nothing changes a list through such an entry, so its
    /// words need no names: each is the value of one of the lists, or a choice between them.
    fn choose_list(&mut self, list: u32, from: u32) {
        let ListWords { first, count } = self.words_of(list);
        for word in 0..count {
            let value = self.word_of_list(from, word);
            let place = first.saturating_add(word);
            let either = self.either(at(&self.list_words, place), value);
            put(&mut self.list_words, place, either);
        }
    }

    /// The words of the list `list`, which are none for one that isn't there.
    fn words_of(&self, list: u32) -> ListWords {
        let found = self.lists.get(index(list)).copied();
        found.unwrap_or(ListWords { first: 0, count: 0 })
    }

    /// Notes that the `count` words from the register `from` on go into an item of the list `list`.
    fn put_in_list(&mut self, list: u32, from: u32, count: u32) {
        for by in 0..count {
            let value = self.in_register(from.saturating_add(by));
            // What has no colours, such as a bool, needs no name.
            if value != NOTHING {
                let name = self.word_of_list(list, by);
                self.add_link(name, value);
            }
        }
    }

    /// The value for the word `word` of the items of the list `list`. All items share it, because each has the
    /// colours of everything that's put in the list, wherever that stands (ADR 0027).
    fn word_of_list(&mut self, list: u32, word: u32) -> u32 {
        let ListWords { first, count } = self.words_of(list);
        if word >= count {
            return NOTHING;
        }
        let place = first.saturating_add(word);
        let known = at(&self.list_words, place);
        if known != NOTHING {
            return known;
        }
        let name = self.add(ColorValue::NAME);
        put(&mut self.list_words, place, name);
        name
    }

    /// Notes what `step` says about the places of a body, whose first is `base`, with its registers from
    /// `register` on.
    pub(super) fn step(&mut self, step: ColorStep, base: u32, register: u32) {
        let (ColorStep::Name { place, count, .. }
        | ColorStep::Assign { place, count, .. }
        | ColorStep::Clear { place, count }
        | ColorStep::Add { place, count, .. }
        | ColorStep::Recall { place, count, .. }) = step;
        let first = base.saturating_add(place);
        for (at_place, at_register) in registers(first, count).zip(registers(register, count)) {
            let value = self.in_register(at_register);
            let known = at(&self.places, at_place);
            match step {
                ColorStep::Name { .. } => {
                    let name = self.add(ColorValue::NAME);
                    self.add_link(name, value);
                    put(&mut self.places, at_place, name);
                    self.set(at_register, name);
                }
                ColorStep::Assign { .. } => {
                    self.add_link(known, value);
                    self.set(at_register, known);
                }
                ColorStep::Clear { .. } => put(&mut self.places, at_place, NOTHING),
                ColorStep::Add { .. } => {
                    let either = self.either(known, value);
                    put(&mut self.places, at_place, either);
                }
                ColorStep::Recall { .. } => self.set(at_register, known),
            }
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

    /// The input of `value` at `cursor`, which is [`Self::first_input`] for the first, and `None` after the
    /// last. The cursor of a name is the place of its next link, and of anything else how many inputs it has
    /// given.
    pub(super) fn input(&self, value: ColorValue, cursor: u32) -> Option<Input> {
        #[cfg(test)]
        self.asked.update(|asked| asked.strict_add(1));
        let inputs = match value {
            ColorValue::Nothing => return None,
            ColorValue::Name { .. } => {
                let link = self.links.get(index(cursor))?;
                return Some(Input {
                    value: link.from,
                    next: link.next,
                });
            }
            ColorValue::Either(a, b) => [Some(a), Some(b)],
            ColorValue::Made(maker) => match self.makers.get(index(maker))?.made {
                Made::Written(_) => return None,
                Made::Fade { x, .. } => [Some(x), None],
                Made::Mix { a, b, .. } => [Some(a), Some(b)],
            },
        };
        Some(Input {
            value: inputs.get(index(cursor)).copied().flatten()?,
            next: cursor.saturating_add(1),
        })
    }

    /// The cursor of the first input of `value`, for [`Self::input`].
    pub(super) const fn first_input(value: ColorValue) -> u32 {
        match value {
            ColorValue::Name { newest_link } => newest_link,
            ColorValue::Nothing | ColorValue::Made(_) | ColorValue::Either(..) => 0,
        }
    }

    /// Makes the value of a global register that's read for the first time.
    fn read(&mut self, register: u32, origin: Origin) {
        let global = self.unread.get_mut(index(register));
        if let Some(color) = global.and_then(Option::take) {
            let written = self.make(Made::Written(color), origin);
            self.set(register, written);
        }
    }

    /// A value with the colours of both `a` and `b`.
    pub(super) fn either(&mut self, a: u32, b: u32) -> u32 {
        if a == b || b == NOTHING {
            return a;
        }
        if a == NOTHING {
            return b;
        }
        self.add(ColorValue::Either(a, b))
    }

    /// A value with the colours that the operation at `origin` makes.
    pub(super) fn make(&mut self, made: Made, origin: Origin) -> u32 {
        let maker = length(&self.makers);
        self.makers.push(Maker { origin, made });
        self.add(ColorValue::Made(maker))
    }

    pub(super) fn add(&mut self, value: ColorValue) -> u32 {
        let place = length(&self.values);
        self.values.push(value);
        place
    }

    /// Notes that the name at `name` is given the value `from`.
    pub(super) fn add_link(&mut self, name: u32, from: u32) {
        if from == NOTHING || from == name {
            return;
        }
        let link = length(&self.links);
        if let Some(ColorValue::Name { newest_link }) = self.values.get_mut(index(name)) {
            let next = core::mem::replace(newest_link, link);
            self.links.push(Link { from, next });
        }
    }

    /// The bytes that its lists have room for.
    #[cfg(test)]
    pub(super) const fn bytes(&self) -> usize {
        self.values
            .capacity()
            .strict_mul(size_of::<ColorValue>())
            .strict_add(self.links.capacity().strict_mul(size_of::<Link>()))
            .strict_add(self.makers.capacity().strict_mul(size_of::<Maker>()))
            .strict_add(self.held.capacity().strict_mul(size_of::<u32>()))
            .strict_add(self.places.capacity().strict_mul(size_of::<u32>()))
            .strict_add(self.list_words.capacity().strict_mul(size_of::<u32>()))
            .strict_add(self.lists.capacity().strict_mul(size_of::<ListWords>()))
    }

    fn set(&mut self, register: u32, value: u32) {
        put(&mut self.held, register, value);
    }
}

/// The words that `instruction` copies: where to, where from and how many. A read of history or a `value_when`
/// gives what the value has now, because a value has the same colours on every bar.
fn copied(instruction: Final) -> Option<(u32, u32, u32)> {
    if let Instruction::CopyWords { to, from, count } = instruction {
        return Some((to.0, from.0, count));
    }
    if let Instruction::StartWords {
        to, first, count, ..
    } = instruction
    {
        return Some((to.0, first.0, count));
    }
    if let Instruction::WordHistory { to, now, count, .. } = instruction {
        return Some((to.0, now.0, u32::from(count)));
    }
    if let Instruction::ValueWhen {
        to, args, words, ..
    } = instruction
    {
        // The condition comes first.
        return Some((to.word.0, args.word.0.saturating_add(1), u32::from(words)));
    }
    None
}

/// The words of an item that `instruction` reads from a list: the list, where they go, the first of them in the item
/// and how many.
fn read_from_list(instruction: Final) -> Option<(u32, u32, u32, u32)> {
    if let Instruction::ListAt {
        to,
        list,
        first: (_, first_word),
        words,
        ..
    } = instruction
    {
        return Some((list.0, to.word.0, first_word.into(), words.into()));
    }
    if let Instruction::ListNext {
        list, to, words, ..
    } = instruction
    {
        return Some((list.0, to.word.0, 0, words.into()));
    }
    None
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

/// The length of `list`, which the operations keep far below the end of a `u32`.
fn length<T>(list: &[T]) -> u32 {
    u32::try_from(list.len()).unwrap_or(u32::MAX)
}
