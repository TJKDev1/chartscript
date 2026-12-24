//! The texts that a run makes: those with a `{…}` (LANGUAGE.md §4).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use chartscript_maths::{Fixed, MAX_PLACES, Shortest};
use chartscript_syntax::Span;

use crate::registers::Size;

/// The most bytes a text has (ADR 0014, "Text").
pub(crate) const MAX_TEXT_BYTES: u32 = 1_024;

/// A text of the script with a `{…}`, whose characters a run works out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Template {
    /// The text, for the error when it's too long.
    pub(crate) span: Span,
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
            Piece::Literal(_) | Piece::Number | Piece::Bool => true,
        })
    }

    /// Writes the text to `to`, with the values that `num` and `word` give for each place among those of their
    /// file. Fails only if `to` does.
    pub(crate) fn write(
        &self,
        to: &mut impl fmt::Write,
        num: impl Fn(u32) -> f64,
        word: impl Fn(u32) -> u32,
    ) -> fmt::Result {
        let mut next = Size::default();
        for piece in &self.pieces {
            match piece {
                Piece::Literal(text) => to.write_str(text)?,
                Piece::Number => write!(to, "{}", Shortest::new(num(next.nums)))?,
                // `Lowerer::piece` and the check of the program let no more than `MAX_PLACES` through, so there's
                // always a number.
                Piece::Decimals(places) => {
                    if let Some(printed) = Fixed::new(num(next.nums), *places) {
                        write!(to, "{printed}")?;
                    }
                }
                Piece::Bool => write!(to, "{}", word(next.words) != 0)?,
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
            }
        }
        f.write_str("\"")
    }
}

impl Piece {
    /// How many values it prints.
    pub(crate) const fn size(&self) -> Size {
        match self {
            Self::Literal(_) => Size { nums: 0, words: 0 },
            Self::Number | Self::Decimals(_) => Size::NUM,
            Self::Bool => Size::WORD,
        }
    }
}
