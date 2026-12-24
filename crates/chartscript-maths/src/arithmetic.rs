//! The operators, and the built-ins that only compare or change a sign (ADR 0013, "Operations").

use core::num::NonZero;

use crate::binary::{assembled, significand_and_scale};

/// `na`: the canonical NaN, `0x7FF8_0000_0000_0000`.
///
/// Test for `na` with `x.is_nan()`: `x == NA` and `equal(x, NA)` are always `false`.
pub const NA: f64 = f64::from_bits(0x7FF8_0000_0000_0000);

/// `x` if it's finite, and [`NA`] if it's an infinity or any NaN.
#[inline]
#[must_use]
pub const fn finite_or_na(x: f64) -> f64 {
    if x.is_finite() { x } else { NA }
}

/// `a + b`.
#[inline]
#[must_use]
pub const fn add(a: f64, b: f64) -> f64 {
    finite_or_na(a + b)
}

/// `a - b`.
#[inline]
#[must_use]
pub const fn subtract(a: f64, b: f64) -> f64 {
    finite_or_na(a - b)
}

/// `a * b`.
#[inline]
#[must_use]
pub const fn multiply(a: f64, b: f64) -> f64 {
    finite_or_na(a * b)
}

/// `a / b`, which is `na` when `b` is 0.
#[inline]
#[must_use]
pub const fn divide(a: f64, b: f64) -> f64 {
    finite_or_na(a / b)
}

/// `a mod b`: the exact remainder, with the sign of `a`. It's `na` when `b` is 0.
#[inline]
#[must_use]
pub fn remainder(a: f64, b: f64) -> f64 {
    if a.abs() < b.abs() {
        return a;
    }
    if !(a.is_finite() && b.is_finite()) {
        return NA;
    }
    let (significand, a_scale) = significand_and_scale(a);
    let (divisor, b_scale) = significand_and_scale(b);
    let Some(mut rest) = significand.checked_rem(divisor) else {
        return NA;
    };
    // `a` isn't smaller than `b`, so its scale isn't either. There can be over 2,000 places, and each round takes as
    // many as `rest` can move up in 64 bits: at least 11, except in the last round. How long `%` on `f64` takes depends
    // on the library a build links: C's `fmod` on `wasm32-wasip1` takes one place at a time (#157).
    let mut places = a_scale.saturating_sub(b_scale);
    // A step is never 0, so the loop always ends. The 63 is for a `rest` of 0, which has 64 leading zeros.
    while let Some(step) = NonZero::new(rest.leading_zeros().min(63).min(places)) {
        rest = (rest << step.get()).checked_rem(divisor).unwrap_or(0);
        places = places.saturating_sub(step.get());
    }
    assembled(rest, b_scale).copysign(a)
}

/// `-x`.
#[inline]
#[must_use]
pub const fn negate(x: f64) -> f64 {
    finite_or_na(-x)
}

/// `abs(x)`.
#[inline]
#[must_use]
pub const fn abs(x: f64) -> f64 {
    finite_or_na(x.abs())
}

/// `a == b`, which is `false` if either is `na`. `a != b` is its opposite, so that one is `true`
/// with an `na` (LANGUAGE.md §5).
#[inline]
#[must_use]
#[expect(
    clippy::float_cmp,
    reason = "a script's `==` compares the numbers themselves"
)]
pub const fn equal(a: f64, b: f64) -> bool {
    a == b
}

/// `a < b`, which is `false` if either is `na`. `a > b` is `less(b, a)`.
#[inline]
#[must_use]
pub const fn less(a: f64, b: f64) -> bool {
    a < b
}

/// `a <= b`, which is `false` if either is `na`. `a >= b` is `less_or_equal(b, a)`.
#[inline]
#[must_use]
pub const fn less_or_equal(a: f64, b: f64) -> bool {
    a <= b
}

/// `min(a, b)`: `na` if either is `na`, and `a` if they're equal. `min(a, b, c)` is
/// `min(min(a, b), c)`.
#[inline]
#[must_use]
pub const fn min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        NA
    } else if a <= b {
        finite_or_na(a)
    } else {
        finite_or_na(b)
    }
}

/// `max(a, b)`: `na` if either is `na`, and `a` if they're equal. `max(a, b, c)` is
/// `max(max(a, b), c)`.
#[inline]
#[must_use]
pub const fn max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        NA
    } else if a >= b {
        finite_or_na(a)
    } else {
        finite_or_na(b)
    }
}

/// `clamp(x, low, high)`, which is `min(max(x, low), high)`: `high` when `low` is above it.
#[inline]
#[must_use]
pub const fn clamp(x: f64, low: f64, high: f64) -> f64 {
    min(max(x, low), high)
}
