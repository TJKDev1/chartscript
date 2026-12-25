//! What a program says about its lists (LANGUAGE.md §5, BUILTINS.md §12; ADR 0014, "Lists").
//!
//! A program has an *entry* for each list that a copy of its code makes. All the items share two arrays, one for each
//! file, and the entry says which part of them the list has. An `if` expression or a call that gives a list has an
//! entry too, without items: at run time, it stands for the list that was chosen.
//!
//! An instruction names an entry, and no register ever holds one. So nothing else can be taken for a list.

use core::fmt;

use crate::registers::Size;

/// An entry among a program's lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct List {
    pub(crate) kind: ListKind,
    /// How many items there's room for, or for a [`ListKind::Chosen`] the most that a list it can stand for has room
    /// for. A list may hold fewer, because a copy has the capacity of the list it copies, which can be one of several.
    pub(crate) rows: u32,
    /// The values of an item ([`List::item`]).
    pub(crate) item_size: ItemSize,
    /// Where its part of each array starts.
    pub(crate) start: Size,
}

/// How many values an item has in each file. A record has at most 64 (LANGUAGE.md §7). A program can have an entry for
/// every operation, so this is as small as it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ItemSize {
    nums: u8,
    words: u8,
    texts: u8,
}

impl ItemSize {
    /// The same as `size`, or `None` for more than an item can have.
    pub(crate) fn of(size: Size) -> Option<Self> {
        Some(Self {
            nums: u8::try_from(size.nums).ok()?,
            words: u8::try_from(size.words).ok()?,
            texts: u8::try_from(size.texts).ok()?,
        })
    }
}

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListKind {
    /// A list that starts empty, or as a copy, wherever its declaration runs.
    Let,
    /// A list that's kept from bar to bar. It has a second copy right after the first, which holds the items as the
    /// last closed bar left them.
    State,
    /// One of the lists that an `if` expression or a call can give.
    Chosen,
}

impl ListKind {
    /// How many copies of its items it has.
    const fn copies(self) -> u32 {
        match self {
            Self::Let => 1,
            Self::State => 2,
            Self::Chosen => 0,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Let => "let",
            Self::State => "state",
            Self::Chosen => "chosen",
        }
    }
}

/// Writes the list as a line of [`Program::listing`](crate::Program::listing) has it.
impl fmt::Display for List {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} of", self.kind.name(), self.rows)?;
        if self.item().nums > 0 {
            write!(f, " {}n", self.item().nums)?;
        }
        if self.item().words > 0 {
            write!(f, " {}w", self.item().words)?;
        }
        Ok(())
    }
}

impl List {
    /// The values of an item.
    pub(crate) fn item(self) -> Size {
        Size {
            nums: self.item_size.nums.into(),
            words: self.item_size.words.into(),
            texts: self.item_size.texts.into(),
        }
    }

    /// How many values it takes in each file, or `None` for more than a `u32` holds.
    pub(crate) fn places(self) -> Option<Size> {
        let items = self.rows.checked_mul(self.kind.copies())?;
        Some(Size {
            nums: items.checked_mul(self.item().nums)?,
            words: items.checked_mul(self.item().words)?,
            texts: items.checked_mul(self.item().texts)?,
        })
    }

    /// The bytes it takes (ADR 0014, "Limits checked before the first bar").
    pub(crate) fn bytes(self) -> u64 {
        let copies = u64::from(self.kind.copies());
        let items = u64::from(self.rows).saturating_mul(copies);
        self.item().bytes().saturating_mul(items)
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
    /// The change that a call of the list method `name` makes, if it makes one.
    pub(crate) fn named(name: &str) -> Option<Self> {
        let all = [Self::Push, Self::Set, Self::Remove, Self::Clear];
        all.into_iter().find(|change| change.name() == name)
    }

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

#[cfg(test)]
mod tests {
    use super::{ItemSize, List, ListKind};
    use crate::registers::Size;

    #[test]
    fn an_item_has_its_size_or_no_entry() {
        let size = |nums, words, texts| Size { nums, words, texts };
        for whole in [size(1, 2, 3), size(255, 255, 255)] {
            let list = ItemSize::of(whole).map(|item_size| List {
                kind: ListKind::Let,
                rows: 1,
                item_size,
                start: Size::default(),
            });
            assert_eq!(list.map(List::item), Some(whole));
        }
        for too_large in [size(256, 0, 0), size(0, 256, 0), size(0, 0, 256)] {
            assert_eq!(ItemSize::of(too_large), None, "{too_large:?}");
        }
    }
}
