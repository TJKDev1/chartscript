//! Making a text and paying for it (LANGUAGE.md §8).

use alloc::string::String;
use core::fmt;

use crate::prices;
use crate::texts::MAX_TEXT_BYTES;

/// Writes a text, and pays for its bytes as they come. So a long text stops when the fuel runs out, and not
/// after all of its work.
pub(super) struct Printer<'a> {
    /// The text so far. It stops growing at the most a text may have.
    text: &'a mut String,
    /// The bytes written, also those past the most.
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
