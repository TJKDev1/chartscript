//! Text on the stack, so that rounding and printing allocate nothing.

use core::fmt;

/// Up to `N` bytes of text to `write!` into. Writing past the end is an error.
pub(crate) struct Buffer<const N: usize> {
    bytes: [u8; N],
    length: usize,
}

impl<const N: usize> Buffer<N> {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; N],
            length: 0,
        }
    }

    /// The text written so far. Only whole `&str`s are copied in, so the bytes are always UTF-8 and
    /// the `""` is never used.
    pub(crate) fn text(&self) -> &str {
        self.bytes
            .get(..self.length)
            .and_then(|written| str::from_utf8(written).ok())
            .unwrap_or("")
    }
}

impl<const N: usize> fmt::Write for Buffer<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.length.saturating_add(s.len());
        self.bytes
            .get_mut(self.length..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(s.as_bytes());
        self.length = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use super::Buffer;

    #[test]
    fn a_buffer_takes_what_fits_and_no_more() {
        let mut buffer = Buffer::<4>::new();
        assert_eq!(buffer.text(), "", "a new buffer is empty");
        buffer.write_str("ab").unwrap();
        buffer.write_str("cde").unwrap_err();
        assert_eq!(buffer.text(), "ab", "text that doesn't fit isn't written");
        buffer.write_str("cd").unwrap();
        assert_eq!(buffer.text(), "abcd", "the last byte can be used");
        buffer.write_str("e").unwrap_err();
    }
}
