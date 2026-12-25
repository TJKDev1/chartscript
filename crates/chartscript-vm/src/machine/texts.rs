//! The registers of the `text` file.
//!
//! A register that a run doesn't write keeps what an earlier run left there. A number takes 8 bytes whatever it is, but
//! the characters of a text can take 1 KiB, and a script can write other registers on each bar. So each run starts by
//! emptying those that the last one wrote. The registers then hold the script's own texts, and those that one run put
//! there (ADR 0014, "Text").

use alloc::vec;
use alloc::vec::Vec;

use super::memory::index;
use crate::texts::SharedText;

#[derive(Clone, Debug)]
pub(super) struct Texts {
    registers: Vec<SharedText>,
    /// The registers that the run in progress put a text in, each once.
    written: Vec<u32>,
    /// A bit for each register, which says whether it's among `written`. They're not in the registers, because a
    /// script can have millions of those ([`BYTES_PER_TEXT_REGISTER`](crate::registers::BYTES_PER_TEXT_REGISTER)).
    is_noted: Vec<u32>,
}

impl Texts {
    /// `count` registers, the first of which hold `constants` and are never written again.
    pub(super) fn new(count: u32, constants: &[SharedText]) -> Self {
        let mut registers = constants.to_vec();
        registers.resize(index(count), SharedText::default());
        Self {
            // Each is noted at most once in a run, so this is all the room it needs.
            written: Vec::with_capacity(registers.len()),
            is_noted: vec![0; index(count.div_ceil(u32::BITS))],
            registers,
        }
    }

    /// Empties the registers that the last run wrote. That run has paid for each.
    pub(super) fn drop_written(&mut self) {
        for register in self.written.drain(..) {
            if let Some(found) = self.registers.get_mut(index(register)) {
                *found = SharedText::default();
            }
            let (place, bit) = note_of(register);
            if let Some(bits) = self.is_noted.get_mut(place) {
                *bits &= !bit;
            }
        }
    }

    pub(super) fn get(&self, register: u32) -> &str {
        let found = self.registers.get(index(register));
        found.map_or("", SharedText::as_str)
    }

    /// The text in `register`, or an empty one if there's no such register.
    pub(super) fn shared(&self, register: u32) -> SharedText {
        let found = self.registers.get(index(register));
        found.cloned().unwrap_or_default()
    }

    pub(super) fn set(&mut self, register: u32, text: SharedText) {
        let Some(found) = self.registers.get_mut(index(register)) else {
            return;
        };
        let is_empty = text.is_empty();
        *found = text;
        // An empty text has nothing to let go of.
        if is_empty {
            return;
        }
        let (place, bit) = note_of(register);
        if let Some(bits) = self
            .is_noted
            .get_mut(place)
            .filter(|bits| **bits & bit == 0)
        {
            *bits |= bit;
            self.written.push(register);
        }
    }

    /// The registers that hold a text, constants included, and the texts.
    #[cfg(test)]
    pub(super) fn held(&self) -> impl Iterator<Item = (u32, &str)> + '_ {
        let all = (0..).zip(&self.registers);
        all.map(|(register, text)| (register, text.as_str()))
            .filter(|(_, text)| !text.is_empty())
    }

    /// Copies `count` registers from `from` on to `to` on. The two don't overlap.
    pub(super) fn copy(&mut self, to: u32, from: u32, count: u32) {
        for by in 0..count {
            let text = self.shared(from.saturating_add(by));
            self.set(to.saturating_add(by), text);
        }
    }
}

/// Where the bit of `register` is in [`Texts::is_noted`].
fn note_of(register: u32) -> (usize, u32) {
    // 32 of them to a `u32`.
    let (word, place) = (register >> 5, register & 31);
    (index(word), 1 << place)
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::Texts;
    #[cfg(target_arch = "wasm32")]
    use crate::registers::BYTES_PER_TEXT_REGISTER;
    use crate::texts::SharedText;

    fn held(texts: &Texts) -> Vec<&str> {
        texts.registers.iter().map(SharedText::as_str).collect()
    }

    // ADR 0014, "Text": a run starts without the texts of the last one, and constants stay.
    #[test]
    fn a_run_starts_without_the_texts_of_the_last_one() {
        let mut texts = Texts::new(4, &[SharedText::new("constant")]);
        texts.set(1, SharedText::new("a"));
        texts.copy(2, 0, 1);
        assert_eq!(held(&texts), ["constant", "a", "constant", ""]);
        texts.drop_written();
        assert_eq!(held(&texts), ["constant", "", "", ""]);
        texts.set(3, SharedText::new("b"));
        assert_eq!(held(&texts), ["constant", "", "", "b"], "the next run");
    }

    // The room for the notes is made with the machine, so a run never asks for more, however often it writes.
    #[test]
    fn a_register_is_noted_once_in_a_run() {
        let mut texts = Texts::new(3, &[]);
        let room = texts.written.capacity();
        for _ in 0..2 {
            texts.drop_written();
            texts.set(0, SharedText::new(""));
            assert!(texts.written.is_empty(), "an empty text is nothing to note");
            for _ in 0..100 {
                texts.set(0, SharedText::new("a"));
                texts.set(0, SharedText::new(""));
                texts.set(2, SharedText::new("b"));
            }
            assert_eq!(texts.written, [0, 2]);
        }
        assert_eq!(texts.written.capacity(), room);
        assert!(room >= 3, "a note for each register: {room}");
    }

    // Registers whose notes are in one word or in two, up to the last.
    #[test]
    fn each_register_has_a_note_of_its_own() {
        let mut texts = Texts::new(65, &[]);
        for _ in 0..2 {
            for register in [0, 31, 32, 63, 64, 31, 64, 0] {
                texts.set(register, SharedText::new("a"));
            }
            assert_eq!(texts.written, [0, 31, 32, 63, 64]);
            texts.drop_written();
            assert_eq!(texts.held().count(), 0, "all are empty again");
            assert_eq!(texts.is_noted, [0, 0, 0], "and without a note");
        }
        texts.set(65, SharedText::new("a"));
        assert!(texts.written.is_empty(), "no such register");
    }

    // The limits count this many, so that a program that fits them fits the plugin (ADR 0014, "What the plugin holds").
    #[cfg(target_arch = "wasm32")]
    #[test]
    fn a_register_takes_the_bytes_that_count_in_wasm() {
        let bits = 8 * (size_of::<SharedText>() + size_of::<u32>()) + 1;
        let counted = usize::try_from(BYTES_PER_TEXT_REGISTER).unwrap();
        assert_eq!(bits.div_ceil(8), counted);
    }
}
