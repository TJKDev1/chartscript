//! Texts as a machine holds them, and those that a run makes: with a `{…}` (LANGUAGE.md §4) or by joining two (§7).

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;

use chartscript_maths::{Fixed, MAX_PLACES, Shortest};

use crate::registers::Size;

/// The most bytes a text has (ADR 0014, "Text").
pub(crate) const MAX_TEXT_BYTES: u32 = 1_024;

/// A text that never changes. Every copy shares its characters, so copying one costs a reference count.
///
/// The empty text has no characters to share, and [`new`](Self::new) is the only way to make one from characters. So
/// it's held in one way, and two texts are the same only if their characters are.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct SharedText(Option<Arc<str>>);

impl SharedText {
    pub(crate) fn new(characters: &str) -> Self {
        Self((!characters.is_empty()).then(|| Arc::from(characters)))
    }

    pub(crate) fn as_str(&self) -> &str {
        self.0.as_deref().unwrap_or_default()
    }

    /// How many bytes it has, at most [`MAX_TEXT_BYTES`].
    pub(crate) fn bytes(&self) -> u32 {
        u32::try_from(self.as_str().len()).unwrap_or(u32::MAX)
    }

    /// This text with `other` after it. If either is empty, gives the one that isn't, without a copy. The caller has
    /// checked that the two fit in [`MAX_TEXT_BYTES`]. `making` is a buffer for the characters, and what it held may be
    /// lost.
    pub(crate) fn joined(self, other: Self, making: &mut String) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        making.clear();
        making.push_str(self.as_str());
        making.push_str(other.as_str());
        Self::new(making)
    }

    /// Whether it's the empty text.
    pub(crate) const fn is_empty(&self) -> bool {
        self.0.is_none()
    }
}

/// A text of the script with a `{…}`, whose characters a run works out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Template {
    pub(crate) pieces: Vec<Piece>,
}

/// A piece of a [`Template`]. Each that prints a value takes the next one of its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    /// Characters written out.
    Literal(String),
    /// `{x}`, a number.
    Number,
    /// `{x:2}`, a number with this many decimals.
    Decimals(u8),
    /// `{x}`, a bool.
    Bool,
    /// `{x}`, a text.
    Text,
}

impl Template {
    /// How many values it prints.
    pub(crate) fn size(&self) -> Size {
        self.pieces
            .iter()
            .map(Piece::size)
            .fold(Size::default(), Size::plus)
    }

    /// Whether none of its numbers has more decimals than can print.
    pub(crate) fn can_print(&self) -> bool {
        self.pieces.iter().all(|piece| match piece {
            Piece::Decimals(places) => *places <= MAX_PLACES,
            Piece::Literal(_) | Piece::Number | Piece::Bool | Piece::Text => true,
        })
    }

    /// Writes the text to `to`, with the values that `num`, `word` and `text` give for each place among those of
    /// their file. Fails only if `to` does.
    pub(crate) fn write<'t>(
        &self,
        to: &mut impl fmt::Write,
        num: impl Fn(u32) -> f64,
        word: impl Fn(u32) -> u32,
        text: impl Fn(u32) -> &'t str,
    ) -> fmt::Result {
        let mut next = Size::default();
        for piece in &self.pieces {
            match piece {
                Piece::Literal(written) => to.write_str(written)?,
                Piece::Number => write!(to, "{}", Shortest::new(num(next.nums)))?,
                // `Lowerer::piece` and the check of the program let no more than `MAX_PLACES` through, so there's
                // always a number.
                Piece::Decimals(places) => {
                    if let Some(printed) = Fixed::new(num(next.nums), *places) {
                        write!(to, "{printed}")?;
                    }
                }
                Piece::Bool => write!(to, "{}", word(next.words) != 0)?,
                Piece::Text => to.write_str(text(next.texts))?,
            }
            next = next.plus(piece.size());
        }
        Ok(())
    }
}

impl fmt::Display for Template {
    /// As in a listing: `"C {num:2} {bool}"`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"")?;
        for piece in &self.pieces {
            match piece {
                // On one line, whatever its characters are.
                Piece::Literal(text) => write!(f, "{}", text.escape_debug())?,
                Piece::Number => f.write_str("{num}")?,
                Piece::Decimals(places) => write!(f, "{{num:{places}}}")?,
                Piece::Bool => f.write_str("{bool}")?,
                Piece::Text => f.write_str("{text}")?,
            }
        }
        f.write_str("\"")
    }
}

impl Piece {
    /// How many values it prints.
    pub(crate) const fn size(&self) -> Size {
        match self {
            Self::Literal(_) => Size::without_texts(0, 0),
            Self::Number | Self::Decimals(_) => Size::NUM,
            Self::Bool => Size::WORD,
            Self::Text => Size::TEXT,
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::sync::Arc;

    use super::SharedText;

    // ADR 0014, "Text": there's one way to hold the empty text, and joining it to another copies nothing.
    #[test]
    fn a_join_with_an_empty_text_shares_the_other() {
        let (text, empty) = (SharedText::new("a text"), SharedText::new(""));
        let mut making = String::new();
        for (which, a, b) in [("the second", &text, &empty), ("the first", &empty, &text)] {
            let joined = a.clone().joined(b.clone(), &mut making);
            let both = joined.0.as_ref().zip(text.0.as_ref());
            let is_shared = both.is_some_and(|(made, given)| Arc::ptr_eq(made, given));
            assert!(is_shared, "{which} is empty");
        }
        let none = empty.clone().joined(empty, &mut making);
        assert!(none.is_empty(), "both are empty");
    }

    #[test]
    fn a_join_has_the_characters_of_both() {
        let mut making = String::from("what it held before");
        let joined = SharedText::new("é-").joined(SharedText::new("ab"), &mut making);
        assert_eq!((joined.as_str(), joined.bytes()), ("é-ab", 5));
    }
}
