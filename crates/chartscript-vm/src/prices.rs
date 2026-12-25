//! What each operation costs, in units (LANGUAGE.md §8, ADR 0023).

/// An operator, a condition, an assignment, a `return`, a history read, the start of a `for` and
/// each of its passes.
pub(crate) const OPERATION: u32 = 1;

/// What `pow` adds to its call, because it takes up to three times as long as any other operation does for its
/// units (ADR 0023).
pub(crate) const POWER: u32 = 2;

/// The values one unit copies.
const VALUES_PER_UNIT: u32 = 8;

/// The bytes of a text that one unit makes or compares.
const BYTES_PER_UNIT: u32 = 16;

/// What an operation that copies `values` values in one go adds: 1 for every 8, rounded down.
pub(crate) const fn copying(values: u32) -> u32 {
    match values.checked_div(VALUES_PER_UNIT) {
        Some(units) => units,
        None => 0,
    }
}

/// An operation that gives a record of `values` values, or one value, and copies it: an
/// assignment, a `return` or an `if` expression.
pub(crate) const fn giving(values: u32) -> u32 {
    OPERATION.saturating_add(copying(values))
}

/// A call with `args` arguments written: 1, and 1 for each.
pub(crate) const fn call(args: u32) -> u32 {
    OPERATION.saturating_add(args)
}

/// A text with `count` values printed in it, besides its bytes: 1 for each `{…}`.
pub(crate) const fn printing(count: u32) -> u32 {
    count
}

/// What a text of `bytes` bytes adds: 1 for every 16, rounded up.
pub(crate) const fn text_bytes(bytes: u32) -> u32 {
    bytes.div_ceil(BYTES_PER_UNIT)
}

/// What comparing two texts adds, of which the shorter has `bytes` bytes: 1 for every 16, rounded down.
pub(crate) const fn compared_bytes(bytes: u32) -> u32 {
    match bytes.checked_div(BYTES_PER_UNIT) {
        Some(units) => units,
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::{call, compared_bytes, copying, giving, text_bytes};

    // ADR 0023, "Copies": 1 for every 8 values, rounded down.
    #[test]
    fn copies_cost_one_for_every_8_values() {
        let prices = [0, 1, 7, 8, 15, 16, 64].map(copying);
        assert_eq!(prices, [0, 0, 0, 1, 1, 2, 8], "the extra for a copy");
        assert_eq!(giving(1), 1, "an assignment of a number");
        assert_eq!(giving(8), 2, "an assignment of 8 fields");
    }

    // LANGUAGE.md §8: 1 for every 16 bytes, rounded up.
    #[test]
    fn a_text_costs_one_for_every_16_bytes() {
        let prices = [0, 1, 16, 17, 1_024].map(text_bytes);
        assert_eq!(prices, [0, 1, 1, 2, 64]);
    }

    // LANGUAGE.md §8: 1 for every 16 bytes of the shorter text, rounded down.
    #[test]
    fn a_comparison_of_texts_costs_one_for_every_16_bytes() {
        let prices = [0, 15, 16, 31, 1_024].map(compared_bytes);
        assert_eq!(prices, [0, 0, 1, 1, 64]);
    }

    // LANGUAGE.md §8: 1, and 1 for each argument.
    #[test]
    fn a_call_costs_one_and_one_for_each_argument() {
        assert_eq!(
            [0, 1, 3].map(call),
            [1, 2, 4],
            "`f()`, `f(a)`, `f(a, b, c)`"
        );
    }
}
