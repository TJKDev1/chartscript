//! The registers of the `text` file.
//!
//! A register that a run doesn't write keeps what an earlier run left there. For a number that's nothing, but a
//! text can be 1 KiB, and a script can write other registers on each bar. So each run starts by emptying those that
//! the last one wrote, and the registers never hold more than one run made and what the script keeps (ADR 0014,
//! "Text").

use alloc::vec::Vec;

use super::memory::index;
use crate::texts::SharedText;

#[derive(Clone, Debug)]
pub(super) struct Texts {
    registers: Vec<Register>,
    /// The registers that the run in progress put a text in, each once.
    written: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
struct Register {
    text: SharedText,
    /// Whether it's among [`Texts::written`].
    is_noted: bool,
}

impl Texts {
    /// `count` registers, the first of which hold `constants` and are never written again.
    pub(super) fn new(count: u32, constants: &[SharedText]) -> Self {
        let constant = |text: &SharedText| Register {
            text: text.clone(),
            is_noted: false,
        };
        let mut registers: Vec<Register> = constants.iter().map(constant).collect();
        registers.resize(index(count), Register::default());
        Self {
            // Each is noted at most once in a run, so this is all the room it needs.
            written: Vec::with_capacity(registers.len()),
            registers,
        }
    }

    /// Empties the registers that the last run wrote. That run has paid for each.
    pub(super) fn start_run(&mut self) {
        for register in self.written.drain(..) {
            if let Some(found) = self.registers.get_mut(index(register)) {
                *found = Register::default();
            }
        }
    }

    pub(super) fn get(&self, register: u32) -> &str {
        let found = self.registers.get(index(register));
        found.map_or("", |held| held.text.as_str())
    }

    /// The text in `register`, or an empty one if there's no such register.
    pub(super) fn shared(&self, register: u32) -> SharedText {
        let found = self.registers.get(index(register));
        found.map(|held| held.text.clone()).unwrap_or_default()
    }

    pub(super) fn set(&mut self, register: u32, text: SharedText) {
        let Some(found) = self.registers.get_mut(index(register)) else {
            return;
        };
        // An empty text has nothing to let go of.
        if !found.is_noted && !text.is_empty() {
            found.is_noted = true;
            self.written.push(register);
        }
        found.text = text;
    }

    /// The registers that hold a text, constants included, and the texts.
    #[cfg(test)]
    pub(super) fn held(&self) -> impl Iterator<Item = (u32, &str)> + '_ {
        let all = (0..).zip(&self.registers);
        all.map(|(register, held)| (register, held.text.as_str()))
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

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::Texts;
    use crate::texts::SharedText;

    fn held(texts: &Texts) -> Vec<&str> {
        texts
            .registers
            .iter()
            .map(|held| held.text.as_str())
            .collect()
    }

    // ADR 0014, "Text": a run starts without the texts of the last one, and constants stay.
    #[test]
    fn a_run_starts_without_the_texts_of_the_last_one() {
        let mut texts = Texts::new(4, &[SharedText::new("constant")]);
        texts.set(1, SharedText::new("a"));
        texts.copy(2, 0, 1);
        assert_eq!(held(&texts), ["constant", "a", "constant", ""]);
        texts.start_run();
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
            texts.start_run();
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
}
