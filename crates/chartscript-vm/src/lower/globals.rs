//! The registers that hold one value for a whole run: constants, inputs and values of the bar.
//! Every body reads the same ones, so a constant takes one register however often it's written.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use crate::colors::{Paint, WrittenColor};
use crate::ir::{Address, Global};
use crate::program::BarField;
use crate::registers::{Num, Text, Word};
use crate::strategy::AccountField;
use crate::texts::SharedText;

#[derive(Debug, Default)]
pub(super) struct Globals {
    pub(super) nums: Vec<Global<f64>>,
    pub(super) words: Vec<Global<u32>>,
    pub(super) texts: Vec<Global<SharedText>>,
    num_at: BTreeMap<Key, u32>,
    word_at: BTreeMap<Key, u32>,
    text_at: BTreeMap<SharedText, u32>,
}

/// What tells one global value from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    /// The bits of a number, or a word.
    Constant(u64),
    Input(usize),
    Bar(BarField),
    Account(AccountField),
    /// A colour and the bits of its opacity.
    Color(Paint, u64),
}

impl Globals {
    /// The register of the number `global`.
    pub(super) fn num(&mut self, global: Global<f64>) -> Num<Address> {
        let key = key_of(global, f64::to_bits);
        Num(register(&mut self.nums, &mut self.num_at, global, key))
    }

    /// The register of the word `global`.
    pub(super) fn word(&mut self, global: Global<u32>) -> Word<Address> {
        let key = key_of(global, u64::from);
        Word(register(&mut self.words, &mut self.word_at, global, key))
    }

    /// The register of the text `constant`.
    pub(super) fn text(&mut self, constant: SharedText) -> Text<Address> {
        let global = Global::Constant(constant.clone());
        Text(register(
            &mut self.texts,
            &mut self.text_at,
            global,
            constant,
        ))
    }
}

fn key_of<V>(global: Global<V>, bits: impl Fn(V) -> u64) -> Key {
    match global {
        Global::Constant(value) => Key::Constant(bits(value)),
        Global::Input(index) => Key::Input(index),
        Global::Bar(field) => Key::Bar(field),
        Global::Account(field) => Key::Account(field),
        Global::Color(WrittenColor { paint, opacity }) => Key::Color(paint, opacity.to_bits()),
    }
}

/// The place of `global` in `file`, which gets it if it isn't there yet.
fn register<V, K: Ord>(
    file: &mut Vec<Global<V>>,
    places: &mut BTreeMap<K, u32>,
    global: Global<V>,
    key: K,
) -> Address {
    // A script of 1 MiB has far fewer constants than a `u32` counts.
    let next = u32::try_from(file.len()).unwrap_or(u32::MAX);
    let index = *places.entry(key).or_insert(next);
    if index == next {
        file.push(global);
    }
    Address::Global(index)
}
