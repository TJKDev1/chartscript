//! Making a text and paying for it (LANGUAGE.md §8).

use alloc::string::String;
use core::fmt;

use crate::prices;
use crate::texts::MAX_TEXT_BYTES;

/// Writes a text and pays for its bytes as they come, so a run stops as soon as its fuel is gone.
pub(super) struct Printer<'a> {
    /// The text so far. Nothing is added once it would pass [`MAX_TEXT_BYTES`].
    text: &'a mut String,
    /// How many bytes were written, with those left out of `text`.
    bytes: u32,
    fuel: &'a mut u32,
}

impl<'a> Printer<'a> {
    /// Starts a text in `text`, which it empties first, and pays from `fuel`.
    pub(super) fn new(text: &'a mut String, fuel: &'a mut u32) -> Self {
        text.clear();
        Self {
            text,
            bytes: 0,
            fuel,
        }
    }

    /// How many bytes the text would have.
    pub(super) const fn bytes(&self) -> u32 {
        self.bytes
    }
}

impl fmt::Write for Printer<'_> {
    /// Fails if the fuel runs out, and then none is left.
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let paid = prices::text_bytes(self.bytes);
        let length = u32::try_from(s.len()).unwrap_or(u32::MAX);
        self.bytes = self.bytes.saturating_add(length);
        let units = prices::text_bytes(self.bytes).saturating_sub(paid);
        let left = self.fuel.checked_sub(units);
        *self.fuel = left.unwrap_or(0);
        if left.is_none() {
            return Err(fmt::Error);
        }
        if self.bytes <= MAX_TEXT_BYTES {
            self.text.push_str(s);
        }
        Ok(())
    }
}
