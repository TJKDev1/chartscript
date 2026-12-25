//! Where values live: registers in one file for each kind of value (ADR 0014, "Values").
//!
//! `num` holds numbers, fractions and multiples of the stop, and `word` bools, sides and the other
//! types that are an index into a table. The text file comes with values of type
//! `text` (#25).

use core::fmt;

/// A register of the `num` file. `P` says how it's addressed: by a [`Address`](crate::ir::Address) in
/// a function's own code, and by its index in the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Num<P>(pub(crate) P);

/// A register of the `word` file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Word<P>(pub(crate) P);

/// Which list an instruction is about: the number of its entry ([`List`](crate::lists::List)) among those of the
/// program, or of a body before it's expanded. `P` says how it's addressed, as for [`Num`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ListId<P>(pub(crate) P);

/// Where a value starts in each file. A record's fields sit side by side in theirs, sorted by
/// name, so a copy is one instruction for each file. A value that has nothing in a file has an
/// address there that nothing reads. For a list, both addresses are the number of its entry, and no register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Registers<P> {
    pub(crate) num: Num<P>,
    pub(crate) word: Word<P>,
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

/// How many registers of each file something takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) nums: u32,
    pub(crate) words: u32,
}

/// A [`Size`] in 6 bytes, for an instruction. Each count takes 3, which is enough for a value from each byte of a
/// script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PackedSize([[u8; 3]; 2]);

impl PackedSize {
    /// The same as `size`, or `None` for more than fits, which no script has.
    pub(crate) fn of(size: Size) -> Option<Self> {
        let [nums, words] = [size.nums, size.words].map(|count| {
            let [first, second, third, last] = count.to_le_bytes();
            (last == 0).then_some([first, second, third])
        });
        Some(Self([nums?, words?]))
    }

    pub(crate) fn size(self) -> Size {
        let [nums, words] = self
            .0
            .map(|[first, second, third]| u32::from_le_bytes([first, second, third, 0]));
        Size { nums, words }
    }
}

impl Size {
    /// One number.
    pub(crate) const NUM: Self = Self { nums: 1, words: 0 };
    /// One word.
    pub(crate) const WORD: Self = Self { nums: 0, words: 1 };

    /// Both together. The registers of a script are far below the end of a `u32`: each comes from
    /// a byte of its source or from an operation.
    pub(crate) const fn plus(self, other: Self) -> Self {
        Self {
            nums: self.nums.saturating_add(other.nums),
            words: self.words.saturating_add(other.words),
        }
    }

    /// The larger of the two in each file.
    pub(crate) fn max(self, other: Self) -> Self {
        Self {
            nums: self.nums.max(other.nums),
            words: self.words.max(other.words),
        }
    }

    /// The bytes it takes: 8 for a number and 4 for a word (ADR 0014, "Limits checked before the
    /// first bar").
    pub(crate) fn bytes(self) -> u64 {
        let nums = u64::from(self.nums).saturating_mul(8);
        nums.saturating_add(u64::from(self.words).saturating_mul(4))
    }

    /// How many values it holds.
    pub(crate) const fn values(self) -> u32 {
        self.nums.saturating_add(self.words)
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

impl fmt::Display for ListId<u32> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "l{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::{PackedSize, Size};

    #[test]
    fn a_packed_size_is_the_same_size_or_none() {
        let most = 0x00ff_ffff;
        for (nums, words) in [(0, 0), (1, 256), (65_536, most), (most, 0)] {
            let size = Size { nums, words };
            assert_eq!(PackedSize::of(size).map(PackedSize::size), Some(size));
        }
        for (nums, words) in [(most + 1, 0), (0, most + 1)] {
            let size = Size { nums, words };
            assert_eq!(PackedSize::of(size), None, "{size:?}");
        }
    }
}
