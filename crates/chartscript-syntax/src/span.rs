//! Byte ranges in a script's source, and the line and column an error shows for them.

/// A range of bytes in a script's source: `start` is included and `end` isn't.
///
/// Offsets fit in a `u32` because a script is at most [`MAX_SCRIPT_BYTES`](crate::MAX_SCRIPT_BYTES).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Span {
    /// The offset of the first byte.
    pub start: u32,
    /// The offset just past the last byte, equal to `start` for an empty span.
    pub end: u32,
}

impl Span {
    /// The span from `start` to `end`.
    #[must_use]
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }

    /// The length in bytes, or 0 if `end` is before `start`.
    #[must_use]
    pub const fn len(self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    /// Whether the span holds no bytes, as a closing bracket the lexer added doesn't.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.end <= self.start
    }

    /// The text of `source` this span covers, or `""` if the span isn't a range of whole
    /// characters in `source`.
    #[must_use]
    pub fn text(self, source: &str) -> &str {
        source
            .get(to_usize(self.start)..to_usize(self.end))
            .unwrap_or("")
    }

    /// The span from byte `start` to byte `end`.
    ///
    /// The lexer only builds spans for scripts within the size limit, whose offsets fit in a
    /// `u32`. Anything larger saturates instead of wrapping.
    pub(crate) fn from_offsets(start: usize, end: usize) -> Self {
        Self::new(to_u32(start), to_u32(end))
    }
}

/// A line and a column, both counted from 1, as an error shows them (GRAMMAR.md §7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineColumn {
    /// The line, from 1. A line ends at LF or CRLF; a CR on its own doesn't end one.
    pub line: u32,
    /// The column, from 1, counting Unicode scalar values: a tab, an `é` and an emoji are one
    /// column each.
    pub column: u32,
}

impl LineColumn {
    /// The line and column of byte `offset` in `source`.
    ///
    /// An offset inside a character counts as that character's column, and one past the end of
    /// `source` counts as the end. The CR of a CRLF takes no column, so a line end is always one
    /// column past the line's last character.
    #[must_use]
    pub fn of(source: &str, offset: u32) -> Self {
        let mut position = Self { line: 1, column: 1 };
        let mut characters = source.char_indices().peekable();
        while let Some((start, character)) = characters.next() {
            if start.saturating_add(character.len_utf8()) > to_usize(offset) {
                break;
            }
            let crlf =
                character == '\r' && characters.peek().is_some_and(|(_, next)| *next == '\n');
            if character == '\n' {
                position.line = position.line.saturating_add(1);
                position.column = 1;
            } else if !crlf {
                position.column = position.column.saturating_add(1);
            }
        }
        position
    }
}

fn to_usize(offset: u32) -> usize {
    usize::try_from(offset).unwrap_or(usize::MAX)
}

fn to_u32(offset: usize) -> u32 {
    u32::try_from(offset).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::{LineColumn, Span};

    fn at(line: u32, column: u32) -> LineColumn {
        LineColumn { line, column }
    }

    // GRAMMAR.md §7, "Positions": lines and columns count from 1, and a line ends at LF or CRLF.
    #[test]
    fn lines_end_at_lf_and_crlf() {
        let source = "ab\ncd\r\nef";
        let cases = [
            (0, at(1, 1)),
            (2, at(1, 3)),
            (3, at(2, 1)),
            (4, at(2, 2)),
            (7, at(3, 1)),
        ];
        for (offset, expected) in cases {
            assert_eq!(LineColumn::of(source, offset), expected, "offset {offset}");
        }
    }

    // GRAMMAR.md §7, "Positions": the CR of a CRLF takes no column, so the line end is one past
    // the last character.
    #[test]
    fn crlf_is_one_column_past_the_line() {
        assert_eq!(LineColumn::of("ab\r\n", 2), at(1, 3), "at the CR");
        assert_eq!(LineColumn::of("ab\r\n", 3), at(1, 3), "at the LF");
    }

    // GRAMMAR.md §7, "Positions": a CR on its own doesn't end the line.
    #[test]
    fn a_lone_cr_does_not_end_a_line() {
        assert_eq!(LineColumn::of("ab\rcd", 3), at(1, 4), "after a lone CR");
    }

    // GRAMMAR.md §7, "Positions": columns count Unicode scalar values, not bytes.
    #[test]
    fn columns_count_scalar_values() {
        let source = "\té😀x";
        let x = u32::try_from(source.find('x').unwrap()).unwrap();
        assert_eq!(x, 7, "x is 7 bytes in");
        assert_eq!(
            LineColumn::of(source, x),
            at(1, 4),
            "a tab, an é and an emoji are a column each"
        );
    }

    #[test]
    fn offsets_past_the_end_count_as_the_end() {
        assert_eq!(LineColumn::of("ab", 99), at(1, 3), "past the end");
        assert_eq!(LineColumn::of("é", 1), at(1, 1), "inside a character");
    }

    #[test]
    fn spans_read_their_text() {
        assert_eq!(Span::new(1, 3).text("abcd"), "bc", "a whole span");
        assert_eq!(Span::new(1, 2).text("é"), "", "a span inside a character");
        assert_eq!(Span::new(3, 1).len(), 0, "a backwards span");
        assert!(Span::new(2, 2).is_empty(), "an empty span");
        assert!(!Span::new(2, 3).is_empty(), "a span of one byte");
        assert_eq!(
            Span::from_offsets(1, usize::MAX),
            Span::new(1, u32::MAX),
            "saturates"
        );
    }
}
