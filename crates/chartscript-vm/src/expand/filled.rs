//! The registers that are filled before the first instruction of a run: the constants, the inputs and
//! the values of the bar that expanded code reads.
//!
//! While the script expands, each global it has keeps the register that lowering gave it. Most scripts
//! read them all. But a loop may make no passes, and then nothing would pay for the constants of its
//! body (ADR 0023). So the globals that no instruction reads are left out at the end, and every
//! register after them moves up. Inputs the user set to a bar field share the register of that
//! field, so that a run fills at most one for each field.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::colors::{Color, ColorTable};
use crate::instruction::{File, Final};
use crate::ir::{Global, Script};
use crate::program::{BarField, Fill};
use crate::settings::InputValue;
use crate::texts::SharedText;

/// The filled registers of all files.
#[derive(Debug)]
pub(super) struct FilledRegisters {
    pub(super) nums: Filled<f64>,
    pub(super) words: Filled<u32>,
    pub(super) texts: Filled<SharedText>,
}

impl FilledRegisters {
    /// Those that `code` reads of the globals of `script`, with the inputs at `inputs` and the script's colours in
    /// `colors`. `None` if an input has another type, which is a bug.
    pub(super) fn new(
        script: &Script,
        code: &[Final],
        inputs: &[Option<InputValue>],
        colors: &ColorTable,
    ) -> Option<Self> {
        let word_of =
            |value: InputValue| value.word(|color| colors.word_of(Some(Color::Written(color))));
        Some(Self {
            nums: Filled::new(&script.nums, (File::Num, code), inputs, InputValue::number)?,
            words: Filled::new(&script.words, (File::Word, code), inputs, word_of)?,
            // No input is a text yet (#25).
            texts: Filled::new(&script.texts, (File::Text, code), inputs, |_| None)?,
        })
    }

    /// The register that `register` of `file` in the expanded code ends up as ([`Filled::register`]).
    pub(super) fn register(&self, file: File, register: u32) -> u32 {
        match file {
            File::Num => self.nums.register(register),
            File::Word => self.words.register(register),
            File::Text => self.texts.register(register),
        }
    }
}

/// The filled registers of one file, and where each register of the expanded code ends up.
#[derive(Debug)]
pub(super) struct Filled<V> {
    pub(super) fills: Vec<Fill<V>>,
    /// The register of each of the script's globals, or `None` for one that nothing reads.
    places: Vec<Option<u32>>,
}

impl<V: Clone> Filled<V> {
    /// Fills a register for each of `globals` that `instructions` read in `file`, with the inputs at
    /// `inputs`, whose values `value_of` reads. `None` if an input has another type, which is a bug.
    fn new(
        globals: &[Global<V>],
        (file, instructions): (File, &[Final]),
        inputs: &[Option<InputValue>],
        value_of: impl Fn(InputValue) -> Option<V>,
    ) -> Option<Self> {
        let mut fills = Vec::new();
        let mut places = Vec::new();
        let mut fields: BTreeMap<BarField, u32> = BTreeMap::new();
        for (global, is_read) in globals.iter().zip(read_among(globals, file, instructions)) {
            if !is_read {
                places.push(None);
                continue;
            }
            let filled = fill_of(global, inputs, &value_of)?;
            let next = length(&fills);
            let place = match filled {
                Fill::Constant(_) | Fill::Account(_) => next,
                Fill::Bar(field) => *fields.entry(field).or_insert(next),
            };
            if place == next {
                fills.push(filled);
            }
            places.push(Some(place));
        }
        Some(Self { fills, places })
    }

    /// The register that `register` of the expanded code ends up as. One that isn't there becomes a
    /// register no program has, which the check of the program finds.
    fn register(&self, register: u32) -> u32 {
        if let Some(own) = register.checked_sub(length(&self.places)) {
            return length(&self.fills).saturating_add(own);
        }
        let global = usize::try_from(register).ok();
        global
            .and_then(|index| self.places.get(index).copied().flatten())
            .unwrap_or(u32::MAX)
    }
}

/// Which of `globals`, the first registers of `file`, any of `instructions` reads.
fn read_among<V>(globals: &[Global<V>], file: File, instructions: &[Final]) -> Vec<bool> {
    let mut read: Vec<bool> = globals.iter().map(|_| false).collect();
    let uses = instructions
        .iter()
        .flat_map(|instruction| instruction.uses());
    // A global is one value, so an instruction that reads several registers has none among them.
    for register in uses.filter(|used| used.file == file).map(|used| used.first) {
        let index = usize::try_from(register).unwrap_or(usize::MAX);
        if let Some(is_read) = read.get_mut(index) {
            *is_read = true;
        }
    }
    read
}

fn fill_of<V: Clone>(
    global: &Global<V>,
    inputs: &[Option<InputValue>],
    value_of: impl Fn(InputValue) -> Option<V>,
) -> Option<Fill<V>> {
    match global {
        Global::Constant(value) => Some(Fill::Constant(value.clone())),
        Global::Bar(field) => Some(Fill::Bar(*field)),
        Global::Account(field) => Some(Fill::Account(*field)),
        Global::Input(index) => match inputs.get(*index).copied().flatten()? {
            InputValue::Column(field) => Some(Fill::Bar(field)),
            value @ (InputValue::Number(_)
            | InputValue::Bool(_)
            | InputValue::Side(_)
            | InputValue::Color(_)
            | InputValue::Dash(_)
            | InputValue::PlotKind(_)
            | InputValue::Shape(_)
            | InputValue::Place(_)) => value_of(value).map(Fill::Constant),
        },
        Global::Color(color) => value_of(InputValue::Color(*color)).map(Fill::Constant),
    }
}

/// The length of `list`, which is far below the end of a `u32`: each entry comes from a byte of the
/// source.
fn length<T>(list: &[T]) -> u32 {
    u32::try_from(list.len()).unwrap_or(u32::MAX)
}
