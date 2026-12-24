//! Byte tests that the lexer and the version line's reader share.

use crate::work::count_steps;

/// The number of bytes at the start of `rest` that `belongs` accepts.
#[cfg_attr(test, track_caller)]
pub(crate) fn run_length(rest: &[u8], belongs: impl Fn(u8) -> bool) -> usize {
    let length = rest.iter().take_while(|byte| belongs(**byte)).count();
    count_steps(length);
    length
}

/// The end of the run of bytes from `from` that `belongs` accepts.
#[cfg_attr(test, track_caller)]
pub(crate) fn run_end(bytes: &[u8], from: usize, belongs: impl Fn(u8) -> bool) -> usize {
    let rest = bytes.get(from..).unwrap_or_default();
    from.saturating_add(run_length(rest, belongs))
}

/// A space or a tab, which separate tokens.
pub(crate) fn is_space(byte: u8) -> bool {
    byte == b' ' || byte == b'\t'
}

/// A letter, digit or `_`: what follows the first letter of a name, or a number's unit.
pub(crate) fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Whether `byte` ends a line or starts a line end: LF, or the CR of a CRLF or a lone CR.
pub(crate) fn is_line_end(byte: u8) -> bool {
    byte == b'\n' || byte == b'\r'
}

#[cfg(test)]
mod tests {
    use super::{is_line_end, is_space, is_word, run_end, run_length};

    #[test]
    fn runs() {
        assert_eq!(run_length(b"  x", is_space), 2, "two spaces");
        assert_eq!(run_length(b"", is_space), 0, "nothing");
        assert_eq!(run_end(b"ab  c", 2, is_space), 4, "from the middle");
        assert_eq!(run_end(b"ab", 5, is_space), 5, "past the end");
    }

    #[test]
    fn classes() {
        assert!(is_space(b' ') && is_space(b'\t'), "space and tab");
        assert!(!is_space(b'\n'), "a line end isn't a space");
        assert!(
            is_word(b'a') && is_word(b'Z') && is_word(b'7') && is_word(b'_'),
            "word bytes"
        );
        assert!(!is_word(b'.') && !is_word(b' '), "not word bytes");
        assert!(is_line_end(b'\n') && is_line_end(b'\r'), "LF and CR");
        assert!(!is_line_end(b' '), "a space isn't a line end");
    }
}
