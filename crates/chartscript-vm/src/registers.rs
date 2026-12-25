//! Where values live: registers in one file for each kind of value (ADR 0014, "Values").
//!
//! `num` holds numbers, fractions and multiples of the stop, `word` bools, sides and the other
//! types that are an index into a table, and `text` texts.

use core::fmt;

use crate::texts::MAX_TEXT_BYTES;

/// The bytes a register of the `text` file takes in WASM, where the plugin runs, rounded up: 8 for where its characters
/// are, 4 for the note that a run wrote it, and a bit that says whether there's a note.
///
/// It's the same number on every target, so that they all accept the same programs. A 64-bit machine takes more, and no
/// limit is about that.
pub(crate) const BYTES_PER_TEXT_REGISTER: u64 = 13;

/// A register of the `num` file. `P` says how it's addressed: by a [`Address`](crate::ir::Address) in
/// a function's own code, and by its index in the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Num<P>(pub(crate) P);

/// A register of the `word` file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Word<P>(pub(crate) P);

/// A register of the `text` file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Text<P>(pub(crate) P);

/// Which list an instruction is about: the number of its entry ([`List`](crate::lists::List)) among those of the
/// program, or of a body before it's expanded. `P` says how it's addressed, as for [`Num`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ListId<P>(pub(crate) P);

/// Where a value starts in each file. A record's fields sit side by side in theirs, sorted by
/// name, so a copy is one instruction for each file. A value that has nothing in a file has an
/// address there that nothing reads. For a list, all three addresses are the number of its entry, and no register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Registers<P> {
    pub(crate) num: Num<P>,
    pub(crate) word: Word<P>,
    pub(crate) text: Text<P>,
}

/// Where a value without texts starts in the other files. Every byte that an instruction takes counts, because a
/// script can have 250,000 operations (ADR 0023, "Consequences").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Textless<P> {
    pub(crate) num: Num<P>,
    pub(crate) word: Word<P>,
}

impl<P> Textless<P> {
    /// Where the value of `size` at `registers` starts, or `None` if it has a text.
    pub(crate) fn of(registers: Registers<P>, size: Size) -> Option<Self> {
        (size.texts == 0).then_some(Self {
            num: registers.num,
            word: registers.word,
        })
    }
}

/// How many registers of each file something takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) nums: u32,
    pub(crate) words: u32,
    pub(crate) texts: u32,
}

/// A number in 8 bytes that can start at any address. With an `f64` in one of them, every instruction would take a
/// multiple of 8 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PackedNum([u8; 8]);

impl PackedNum {
    pub(crate) const fn of(number: f64) -> Self {
        Self(number.to_le_bytes())
    }

    pub(crate) const fn number(self) -> f64 {
        f64::from_le_bytes(self.0)
    }
}

/// A [`Size`] in 9 bytes, for an instruction. Each count takes 3, which is enough for a value from each byte of a
/// script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PackedSize([[u8; 3]; 3]);

impl PackedSize {
    /// The same as `size`, or `None` for more than fits, which no script has.
    pub(crate) fn of(size: Size) -> Option<Self> {
        let [nums, words, texts] = [size.nums, size.words, size.texts].map(|count| {
            let [first, second, third, last] = count.to_le_bytes();
            (last == 0).then_some([first, second, third])
        });
        Some(Self([nums?, words?, texts?]))
    }

    pub(crate) fn unpacked(self) -> Size {
        let [nums, words, texts] = self
            .0
            .map(|[first, second, third]| u32::from_le_bytes([first, second, third, 0]));
        Size { nums, words, texts }
    }
}

impl Size {
    /// One number.
    pub(crate) const NUM: Self = Self {
        nums: 1,
        words: 0,
        texts: 0,
    };
    /// One word.
    pub(crate) const WORD: Self = Self {
        nums: 0,
        words: 1,
        texts: 0,
    };
    /// One text.
    pub(crate) const TEXT: Self = Self {
        nums: 0,
        words: 0,
        texts: 1,
    };

    pub(crate) const fn without_texts(nums: u32, words: u32) -> Self {
        Self {
            nums,
            words,
            texts: 0,
        }
    }

    /// Both together. The registers of a script are far below the end of a `u32`: each comes from
    /// a byte of its source or from an operation.
    pub(crate) const fn plus(self, other: Self) -> Self {
        Self {
            nums: self.nums.saturating_add(other.nums),
            words: self.words.saturating_add(other.words),
            texts: self.texts.saturating_add(other.texts),
        }
    }

    /// The larger of the two in each file.
    pub(crate) fn max(self, other: Self) -> Self {
        Self {
            nums: self.nums.max(other.nums),
            words: self.words.max(other.words),
            texts: self.texts.max(other.texts),
        }
    }

    /// The bytes it counts where it's kept: 8 for a number, 4 for a word and 1,024 for a text (ADR 0014, "Limits
    /// checked before the first bar").
    pub(crate) fn bytes(self) -> u64 {
        self.bytes_with(u64::from(MAX_TEXT_BYTES))
    }

    /// The bytes its registers take, without the characters of texts.
    pub(crate) fn register_bytes(self) -> u64 {
        self.bytes_with(BYTES_PER_TEXT_REGISTER)
    }

    /// The bytes it takes if a text takes `for_text`.
    fn bytes_with(self, for_text: u64) -> u64 {
        let nums = u64::from(self.nums).saturating_mul(8);
        let words = u64::from(self.words).saturating_mul(4);
        let texts = u64::from(self.texts).saturating_mul(for_text);
        nums.saturating_add(words).saturating_add(texts)
    }

    /// How many values it holds.
    pub(crate) const fn values(self) -> u32 {
        self.nums
            .saturating_add(self.words)
            .saturating_add(self.texts)
    }
}

impl fmt::Display for Num<u32> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "n{}", self.0)
    }
}

impl fmt::Display for Word<u32> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "w{}", self.0)
    }
}

impl fmt::Display for Text<u32> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "t{}", self.0)
    }
}

impl fmt::Display for ListId<u32> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "l{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{Num, PackedSize, Registers, Size, Text, Textless, Word};

    #[test]
    fn a_packed_size_is_the_same_size_or_none() {
        let most = 0x00ff_ffff;
        for (nums, words, texts) in [(0, 0, 0), (1, 256, 65_536), (most, 0, most)] {
            let size = Size { nums, words, texts };
            assert_eq!(PackedSize::of(size).map(PackedSize::unpacked), Some(size));
        }
        for (nums, words, texts) in [(most + 1, 0, 0), (0, most + 1, 0), (0, 0, most + 1)] {
            let size = Size { nums, words, texts };
            assert_eq!(PackedSize::of(size), None, "{size:?}");
        }
    }

    #[test]
    fn only_a_value_without_texts_leaves_them_out() {
        let registers = Registers {
            num: Num(1),
            word: Word(2),
            text: Text(3),
        };
        let without = Textless {
            num: Num(1),
            word: Word(2),
        };
        for (size, expected) in [
            (Size::default(), Some(without)),
            (Size::without_texts(64, 64), Some(without)),
            (Size::TEXT, None),
            (Size::NUM.plus(Size::TEXT), None),
        ] {
            assert_eq!(Textless::of(registers, size), expected, "{size:?}");
        }
    }

    // ADR 0014, "Limits checked before the first bar": a number counts 8 bytes, a word 4 and a text 1,024.
    #[test]
    fn what_is_kept_counts_its_bytes() {
        let size = |nums, words, texts| Size { nums, words, texts };
        assert_eq!(size(3, 0, 0).bytes(), 24);
        assert_eq!(size(0, 3, 0).bytes(), 12);
        assert_eq!(size(0, 0, 3).bytes(), 3_072);
        assert_eq!(size(1, 1, 1).bytes(), 1_036);
        assert_eq!(size(1, 1, 1).register_bytes(), 25);
    }
}
