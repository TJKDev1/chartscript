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

/// How many registers of each file something takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Size {
    pub(crate) nums: u32,
    pub(crate) words: u32,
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
