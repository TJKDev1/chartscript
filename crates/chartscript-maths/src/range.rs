//! How often a range loop runs, and the number each pass gets (ADR 0014, "Instructions").

use crate::arithmetic::add;
use crate::round::whole_index;

/// Whether a range's end is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum RangeEnd {
    /// `a..b`
    Excluded,
    /// `a..=b`
    Included,
}

/// How many passes a loop over `from..to` or `from..=to` makes: the number of whole numbers `k`
/// from 0 up with `from + k` before the end, in exact arithmetic. A bound that is `na` gives 0.
///
/// The count stops at `u32::MAX`, over 4,000 times what a bar's 1,000,000 units of fuel pay for, so
/// every pass number fits the `u32` that [`range_value`] takes.
#[must_use]
pub fn range_passes(from: f64, to: f64, end: RangeEnd) -> u32 {
    let distance = to - from;
    if distance.is_nan() || distance < 0.0 {
        return 0;
    }
    let Some(whole) = whole_index(distance) else {
        return u32::MAX;
    };
    // Pass `k` runs while `k` is below the exact distance, or not above it for `..=`. Every whole
    // number up to 2^32 is an `f64`, so rounding can move the distance onto one but never past it.
    // Passes below `whole` therefore run, those above it don't, and only `whole` itself is open.
    // Both terms of `past` are exact, and a sum of two numbers rounds to 0 only if it is 0, so the
    // sign of `past` is right.
    let past = (distance - f64::from(whole)) + rounding_error(from, to, distance);
    let whole_runs = match end {
        RangeEnd::Excluded => past > 0.0,
        RangeEnd::Included => past >= 0.0,
    };
    whole.saturating_add(u32::from(whole_runs))
}

/// The number that pass `pass` of a loop from `from` gets, counting passes from 0: `from + pass`,
/// rounded once.
#[inline]
#[must_use]
pub fn range_value(from: f64, pass: u32) -> f64 {
    add(from, f64::from(pass))
}

/// What rounding took off: the exact `to - from`, minus `distance`, which is that difference
/// rounded. The result is exact: this is Knuth's `TwoSum`, on `to` and `-from`.
fn rounding_error(from: f64, to: f64, distance: f64) -> f64 {
    let rounded_from = to - distance;
    let rounded_to = distance + rounded_from;
    (to - rounded_to) + (rounded_from - from)
}
