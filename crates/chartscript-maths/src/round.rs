//! Rounding: to decimal places, to whole numbers, and the square root.

use core::fmt::Write as _;

use crate::arithmetic::{NA, equal, finite_or_na};
use crate::binary::Binary;
use crate::buffer::Buffer;

/// The most decimal places `round` and `{x:n}` take: 20 (ADR 0013).
pub const MAX_PLACES: u8 = 20;

/// `floor(x)`: the largest whole number that isn't above `x`.
#[inline]
#[must_use]
pub fn floor(x: f64) -> f64 {
    finite_or_na(libm::floor(x))
}

/// `ceil(x)`: the smallest whole number that isn't below `x`.
#[inline]
#[must_use]
pub fn ceil(x: f64) -> f64 {
    finite_or_na(libm::ceil(x))
}

/// The whole number a computed index `x[n]` or a list's place means: `n` rounded down. `None` if
/// `n` is `na`, below 0, or 2^32 or more, which is further back than any script keeps
/// (LANGUAGE.md §5).
#[must_use]
pub fn whole_index(n: f64) -> Option<u32> {
    if n < 0.0 {
        return None;
    }
    let Binary {
        significand,
        binary_places,
    } = Binary::of(n)?;
    // A shift by 64 or more leaves nothing of the significand: `n` is below 1.
    u32::try_from(significand.checked_shr(binary_places).unwrap_or(0)).ok()
}

/// `sqrt(x)`: the number nearest the exact square root, and `na` below 0.
#[inline]
#[must_use]
pub fn sqrt(x: f64) -> f64 {
    finite_or_na(libm::sqrt(x))
}

/// `round(x, digits)`: the number nearest the decimal that [`Fixed`](crate::Fixed) prints for `x`
/// with that many places. A `digits` that isn't a whole number from 0 to [`MAX_PLACES`] gives
/// `na`.
#[must_use]
pub fn round(x: f64, digits: f64) -> f64 {
    let Some(places) = (0..=MAX_PLACES).find(|places| equal(f64::from(*places), digits)) else {
        return NA;
    };
    let Some(scaled) = scaled_to_places(x, places) else {
        // Already whole, or not a number.
        return finite_or_na(x);
    };
    // At most 36 digits, `e-` and 2 more. `core` reads a decimal as the number nearest it.
    let mut decimal = Buffer::<40>::new();
    if write!(decimal, "{scaled}e-{places}").is_err() {
        return NA;
    }
    decimal
        .text()
        .parse()
        .map_or(NA, |size: f64| size.copysign(x))
}

/// `|x| × 10^places` rounded to a whole number, halves up, from the exact value of `x`. `None` if
/// `|x|` is 2^53 or more, where `x` is whole already, or if `x` isn't finite.
///
/// With [`MAX_PLACES`] or fewer, the result is below 2^53 × 10^20, and nothing here comes near the
/// end of a `u128` ([ADR 0022]).
///
/// [ADR 0022]: https://github.com/TJKDev1/chartscript/blob/main/docs/adr/0022-fixed-places-in-integers.md
pub(crate) fn scaled_to_places(x: f64, places: u8) -> Option<u128> {
    let exact = Binary::of(x)?;
    let power = 10_u128.checked_pow(u32::from(places))?;
    let doubled = u128::from(exact.significand)
        .checked_mul(power)?
        .checked_mul(2)?;
    // `halves` is how many whole halves `|x| × 10^places` holds. The shift drops less than one
    // half, which can't decide the rounding, so adding a half and rounding down is
    // `(halves + 1) / 2`.
    // A shift by 128 or more leaves nothing, because `doubled` is below 2^121.
    let halves = doubled.checked_shr(exact.binary_places).unwrap_or(0);
    Some(halves.saturating_add(1) >> 1)
}
