//! Texts as a machine holds them, and those that a run makes: the ones with a `{…}` (LANGUAGE.md §4).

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
            Self::Literal(_) => Size {
                nums: 0,
                words: 0,
                texts: 0,
            },
            Self::Number | Self::Decimals(_) => Size::NUM,
            Self::Bool => Size::WORD,
            Self::Text => Size::TEXT,
        }
    }
}
