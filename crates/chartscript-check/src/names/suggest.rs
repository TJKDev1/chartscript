//! "Did you mean" for an unknown name: the candidate a few edits away.

use crate::work::Counted as _;

/// Names longer than this get no suggestion, which bounds the work on one comparison to
/// `MAX_LENGTH²` steps. The longest built-in is 18 letters.
const MAX_LENGTH: usize = 32;

/// The candidate closest to `name` by edit distance, ignoring case, if one is close enough: at
/// most `max(len, 3) / 3` edits away, rounded down: 1 up to 5 letters, 2 up to 8.
///
/// The first candidate wins a tie. Each comparison costs at most `MAX_LENGTH²` steps, and a
/// candidate whose length alone puts it too far costs nothing more.
pub(crate) fn closest<'c>(
    name: &str,
    candidates: impl Iterator<Item = &'c str>,
) -> Option<&'c str> {
    if name.len() > MAX_LENGTH {
        return None;
    }
    let mut limit = name.len().max(3).checked_div(3).unwrap_or(1);
    let mut best = None;
    for candidate in candidates.counted() {
        if candidate.len().abs_diff(name.len()) > limit {
            continue;
        }
        if let Some(found) = distance(name.as_bytes(), candidate.as_bytes(), limit) {
            best = Some(candidate);
            // Only a closer candidate replaces this one.
            match found.checked_sub(1) {
                Some(closer) => limit = closer,
                None => break,
            }
        }
    }
    best
}

/// The edit distance from `a` to `b`, counting an insertion, a deletion, a change or a swap of two
/// letters side by side as one edit, and ignoring case. `None` if it's more than `limit`, and
/// for a `b` longer than [`MAX_LENGTH`] bytes, which has no room in the table.
fn distance(a: &[u8], b: &[u8], limit: usize) -> Option<usize> {
    // Three rows of the usual table, so a comparison allocates nothing.
    let mut before = [0_usize; MAX_LENGTH + 1];
    let mut previous = [0_usize; MAX_LENGTH + 1];
    let mut current = [0_usize; MAX_LENGTH + 1];
    for (column, cell) in previous
        .iter_mut()
        .enumerate()
        .take(b.len().saturating_add(1))
    {
        *cell = column;
    }
    for (row, &from) in a.iter().enumerate() {
        let row_number = row.saturating_add(1);
        if let Some(first) = current.first_mut() {
            *first = row_number;
        }
        let mut row_best = row_number;
        for (column, &to) in b.iter().enumerate() {
            let cost = usize::from(!from.eq_ignore_ascii_case(&to));
            let diagonal = previous.get(column).copied().unwrap_or(usize::MAX);
            let above = previous.get(column.saturating_add(1)).copied();
            let left = current.get(column).copied();
            let mut cell = diagonal
                .saturating_add(cost)
                .min(above.unwrap_or(usize::MAX).saturating_add(1))
                .min(left.unwrap_or(usize::MAX).saturating_add(1));
            if is_swap(a, b, row, column) {
                let two_back = column
                    .checked_sub(1)
                    .and_then(|back| before.get(back))
                    .copied()
                    .unwrap_or(usize::MAX);
                cell = cell.min(two_back.saturating_add(1));
            }
            if let Some(slot) = current.get_mut(column.saturating_add(1)) {
                *slot = cell;
            }
            row_best = row_best.min(cell);
        }
        // Every path to the last row passes through this one, so it can't come in under the limit.
        if row_best > limit {
            return None;
        }
        before = previous;
        previous = current;
    }
    let found = previous.get(b.len()).copied()?;
    (found <= limit).then_some(found)
}

/// Whether `a[row - 1..=row]` is `b[column - 1..=column]` swapped, ignoring case.
fn is_swap(a: &[u8], b: &[u8], row: usize, column: usize) -> bool {
    let (Some(row_before), Some(column_before)) = (row.checked_sub(1), column.checked_sub(1))
    else {
        return false;
    };
    let same = |left: Option<&u8>, right: Option<&u8>| match (left, right) {
        (Some(x), Some(y)) => x.eq_ignore_ascii_case(y),
        (None, _) | (_, None) => false,
    };
    same(a.get(row), b.get(column_before)) && same(a.get(row_before), b.get(column))
}

#[cfg(test)]
mod tests {
    use super::{MAX_LENGTH, closest, distance};

    #[test]
    fn distances() {
        let cases = [
            ("rsi", "rsi", Some(0)),
            ("Close", "close", Some(0)),
            ("rsii", "rsi", Some(1)),
            ("rs", "rsi", Some(1)),
            ("rsx", "rsi", Some(1)),
            ("lcose", "close", Some(1)),
            ("xy", "yx", Some(1)),
            ("abc", "", Some(3)),
            ("", "abc", Some(3)),
            ("kitten", "sitting", Some(3)),
            ("crossovr", "crossover", Some(1)),
        ];
        for (a, b, expected) in cases {
            assert_eq!(
                distance(a.as_bytes(), b.as_bytes(), 3),
                expected,
                "{a} to {b}"
            );
        }
        assert_eq!(distance(b"kitten", b"sitting", 2), None, "past the limit");
        assert_eq!(
            distance(b"abcd", b"wxyz", 3),
            None,
            "every row past the limit"
        );
        let long = "a".repeat(MAX_LENGTH + 1);
        assert_eq!(distance(b"a", long.as_bytes(), 64), None, "no room for `b`");
        let at_limit = "a".repeat(MAX_LENGTH);
        assert_eq!(
            distance(b"a", at_limit.as_bytes(), 64),
            Some(MAX_LENGTH - 1),
            "room for `b` at the limit"
        );
    }

    #[test]
    fn the_closest_within_a_third_of_the_length() {
        let names = ["sma", "ema", "rsi", "crossover", "close"];
        let cases = [
            ("rsii", Some("rsi")),
            ("emaa", Some("ema")),
            ("crosover", Some("crossover")),
            ("lcose", Some("close")),
            ("CLOSE", Some("close")),
            ("macd", None),
            ("x", None),
            ("zzz", None),
        ];
        for (name, expected) in cases {
            assert_eq!(closest(name, names.into_iter()), expected, "for {name}");
        }
    }

    #[test]
    fn closer_wins_then_the_first() {
        assert_eq!(
            closest("abcdef", ["abcxyz", "abcdxf", "abcdeg"].into_iter()),
            Some("abcdxf"),
            "the first at distance 1"
        );
        assert_eq!(
            closest("abcdef", ["abcdxy", "abcdef"].into_iter()),
            Some("abcdef"),
            "an exact match beats one two away"
        );
        assert_eq!(
            closest("abcdef", ["abcdef", "abcdeg"].into_iter()),
            Some("abcdef"),
            "and stops the search"
        );
    }

    #[test]
    fn long_names_get_no_suggestion() {
        let long = "a".repeat(MAX_LENGTH + 1);
        let longer = "a".repeat(MAX_LENGTH + 2);
        assert_eq!(
            closest(&long, [longer.as_str()].into_iter()),
            None,
            "too long"
        );
        let name = "a".repeat(MAX_LENGTH);
        assert_eq!(
            closest(&name, [longer.as_str(), long.as_str()].into_iter()),
            None,
            "candidates too long"
        );
        let near = "a".repeat(MAX_LENGTH - 1);
        assert_eq!(
            closest(&name, [near.as_str()].into_iter()),
            Some(near.as_str()),
            "at the limit"
        );
    }
}
