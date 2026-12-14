//! Byte ranges in a script's source, and the line and column an error shows for them.

use alloc::vec::Vec;

use crate::token::Token;

/// A range of bytes in a script's source: `start` is included and `end` isn't.
///
/// Offsets fit in a `u32` because a script is at most
/// [`MAX_SCRIPT_BYTES`](crate::MAX_SCRIPT_BYTES).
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
    ///
    /// This reads `source` up to `offset`. To find many positions in one script, build a
    /// [`LineIndex`] once.
    #[must_use]
    pub fn of(source: &str, offset: u32) -> Self {
        LineIndex::new(source).line_column(source, offset)
    }
}

/// Where each line of a script starts, so finding an offset's line takes a binary search instead
/// of a read from the start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineIndex {
    /// The offset of each line's first byte: 0, then each offset just past an LF.
    starts: Vec<u32>,
}

impl LineIndex {
    /// Finds the lines of `source`.
    #[must_use]
    pub fn new(source: &str) -> Self {
        let after_each_lf = source
            .bytes()
            .enumerate()
            .filter(|(_, byte)| *byte == b'\n')
            .map(|(lf, _)| to_u32(lf.saturating_add(1)));
        Self {
            starts: core::iter::once(0).chain(after_each_lf).collect(),
        }
    }

    /// The line and column of byte `offset` in `source`, which must be the source this index was
    /// built from. It reads only `offset`'s line, as [`LineColumn::of`] describes.
    #[must_use]
    pub fn line_column(&self, source: &str, offset: u32) -> LineColumn {
        let clamped = offset.min(to_u32(source.len()));
        // The last line that starts at or before the offset.
        let line = self
            .starts
            .partition_point(|start| *start <= clamped)
            .saturating_sub(1);
        let line_start = self.starts.get(line).copied().unwrap_or(0);
        let text = source
            .get(to_usize(line_start)..)
            .unwrap_or("")
            .split_inclusive('\n')
            .next()
            .unwrap_or("");
        let before = to_usize(clamped.saturating_sub(line_start));
        // Whole characters before the offset, leaving out the CR of a CRLF.
        let columns = text
            .char_indices()
            .take_while(|(start, character)| start.saturating_add(character.len_utf8()) <= before)
            .filter(|(start, character)| {
                *character != '\r' || text.get(start.saturating_add(1)..) != Some("\n")
            })
            .count();
        LineColumn {
            line: to_u32(line.saturating_add(1)),
            column: to_u32(columns.saturating_add(1)),
        }
    }
}

/// `offset` as a `usize`, which every target the crate builds for can hold.
pub(crate) fn to_usize(offset: u32) -> usize {
    usize::try_from(offset).unwrap_or(usize::MAX)
}

/// `offset` as a `u32`, saturating. Offsets and indices fit for a script within the size limit.
pub(crate) fn to_u32(offset: usize) -> u32 {
    u32::try_from(offset).unwrap_or(u32::MAX)
}

/// The span of `token`, or an empty span at the end of `source` if there's no token, as for an
/// error at the next token when the script has ended.
pub(crate) fn span_or_end(token: Option<&Token>, source: &str) -> Span {
    token.map_or_else(
        || {
            let end = to_u32(source.len());
            Span::new(end, end)
        },
        |found| found.span,
    )
}

#[cfg(test)]
mod tests {
    use super::{LineColumn, LineIndex, Span, span_or_end};
    use crate::token::{SyntaxKind, Token};

    #[test]
    fn a_tokens_span_or_the_end() {
        let token = Token {
            kind: SyntaxKind::Ident,
            span: Span::new(1, 2),
        };
        assert_eq!(
            span_or_end(Some(&token), "abc"),
            Span::new(1, 2),
            "the token's"
        );
        assert_eq!(span_or_end(None, "abc"), Span::new(3, 3), "the end");
    }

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

    // GRAMMAR.md §7, "Positions": an index of the lines finds the same positions.
    #[test]
    fn a_line_index_agrees_with_reading_from_the_start() {
        let source = "ab\ncd\r\n\té😀x\rz\n\n";
        let index = LineIndex::new(source);
        for offset in 0..=u32::try_from(source.len()).unwrap().saturating_add(2) {
            let expected = slow(source, offset);
            assert_eq!(
                index.line_column(source, offset),
                expected,
                "offset {offset}"
            );
            assert_eq!(LineColumn::of(source, offset), expected, "offset {offset}");
        }
    }

    /// The line and column of `offset`, counted character by character from the start.
    fn slow(source: &str, offset: u32) -> LineColumn {
        let mut position = at(1, 1);
        let mut characters = source.char_indices().peekable();
        while let Some((start, character)) = characters.next() {
            if start.saturating_add(character.len_utf8()) > usize::try_from(offset).unwrap() {
                break;
            }
            let crlf =
                character == '\r' && characters.peek().is_some_and(|(_, next)| *next == '\n');
            if character == '\n' {
                position = at(position.line.saturating_add(1), 1);
            } else if !crlf {
                position.column = position.column.saturating_add(1);
            }
        }
        position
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
        assert_eq!(Span::new(1, 3).len(), 2, "two bytes");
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
