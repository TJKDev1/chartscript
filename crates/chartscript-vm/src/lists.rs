//! What a program says about its lists (LANGUAGE.md §5, BUILTINS.md §12; ADR 0014, "Lists").
//!
//! Each copy of the code that declares a list has one of its own. All the items of a script's lists share two
//! arrays, one for each file, and [`List`] says which part of them a list has.
//!
//! A *handle* is a word that says which list something is: its index among the program's. A name that holds a list
//! keeps its handle, and what only reads a list takes it.

use core::fmt;

use crate::registers::Size;

/// One list, in one copy of the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct List {
    /// The most items it holds.
    pub(crate) capacity: u32,
    /// The values of an item.
    pub(crate) item: Size,
    /// Where its part of each array starts.
    pub(crate) start: Size,
    /// Whether it's a `state`. It then has a second copy right after the first, which holds the items as the
    /// last closed bar left them.
    pub(crate) is_state: bool,
}

/// Writes the list as a line of [`Program::listing`](crate::Program::listing) has it.
impl fmt::Display for List {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = if self.is_state { "state" } else { "let" };
        write!(f, "{kind} {} of", self.capacity)?;
        if self.item.nums > 0 {
            write!(f, " {}n", self.item.nums)?;
        }
        if self.item.words > 0 {
            write!(f, " {}w", self.item.words)?;
        }
        Ok(())
    }
}

impl List {
    /// How many values it takes in each file, or `None` for more than a `u32` holds.
    pub(crate) fn places(self) -> Option<Size> {
        let items = self.capacity.checked_mul(self.copies())?;
        Some(Size {
            nums: items.checked_mul(self.item.nums)?,
            words: items.checked_mul(self.item.words)?,
        })
    }

    /// The bytes it takes (ADR 0014, "Limits checked before the first bar").
    pub(crate) fn bytes(self) -> u64 {
        let items = u64::from(self.capacity).saturating_mul(u64::from(self.copies()));
        self.item.bytes().saturating_mul(items)
    }

    const fn copies(self) -> u32 {
        if self.is_state { 2 } else { 1 }
    }
}

/// A call that changes a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListChange {
    /// `xs.push(item)`
    Push,
    /// `xs.set(i, item)`
    Set,
    /// `xs.remove(i)`
    Remove,
    /// `xs.clear()`
    Clear,
}

impl ListChange {
    /// Whether it says which item it's about.
    pub(crate) const fn has_place(self) -> bool {
        match self {
            Self::Set | Self::Remove => true,
            Self::Push | Self::Clear => false,
        }
    }

    /// Whether it gives the list an item.
    pub(crate) const fn has_item(self) -> bool {
        match self {
            Self::Push | Self::Set => true,
            Self::Remove | Self::Clear => false,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Push => "push",
            Self::Set => "set",
            Self::Remove => "remove",
            Self::Clear => "clear",
        }
    }
}
