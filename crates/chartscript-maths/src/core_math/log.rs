//! `log`, correctly rounded.
//!
//! Ported from `src/binary64/log/log.c` of CORE-MATH, commit
//! 441f0ee772d5643ff21b223ebdaf320505302694.
//! Copyright (c) 2022-2026 INRIA and CERN. Authors: Paul Zimmermann and Tom Hubrecht.
//! MIT licence, see LICENSE-CORE-MATH.
//!
//! `x` is `m × 2^exponent`, for an `m` from about 0.7 to 1.4. A table has a number `r` near `1/m`, and its
//! logarithm. So `ln x` is `exponent × ln 2 - ln r + ln (1 + z)`, where `z = r × m - 1` is small and a
//! polynomial gives the last part.
//!
//! Close to 1 a polynomial alone is enough for the quick calculation.
//!
//! The accurate calculation is least precise just above 255/256, where it's up to about a 2^-103rd of the result off.
//! CORE-MATH's list has nearly all inputs there that are hard enough for that to matter, and each of them comes out
//! right.

mod accurate_tables;
mod quick_tables;

use core::ops::Range;

use super::double_double::DoubleDouble;
use super::fma::fma;
use super::parts::{LN_2, Parts};
use super::wide128::Wide128;
use crate::arithmetic::{NA, finite_or_na};

/// `ln 2` to 128 bits.
const LN_2_WIDE: Wide128 = Wide128::plus(1, 0xB172_17F7_D1CF_79AB_C9E3_B398_03F2_F6AF);

/// The coefficients of `z^2` to `z^6` in the quick calculation, made by CORE-MATH with Sollya: off by less than
/// 2^-70.278 for a `z` from -0.00203 to 0.00213. That of `z` is 1.
const QUICK: [f64; 5] = [
    f64::from_bits(0xBFDF_FFFF_FFFF_FFFA),
    f64::from_bits(0x3FD5_5555_5554_F4D8),
    f64::from_bits(0xBFD0_0000_0053_7DF6),
    f64::from_bits(0x3FC9_99A1_4758_B084),
    f64::from_bits(0xBFC5_5362_255E_0F63),
];
/// How far off `ln x` may be: 0x1.b6p-69, proven with Gappa in CORE-MATH's `log.c`.
const QUICK_ERROR: f64 = f64::from_bits(0x3BAB_6000_0000_0000);

/// The coefficients of `r^2` to `r^7` for `ln (1 + r)`, made by CORE-MATH with Sollya: off by less than a
/// 2^-71.173th of the result for an `r` up to 1/512 in size.
const NEAR_ONE: [f64; 6] = [
    -0.5,
    f64::from_bits(0x3FD5_5555_5555_5555),
    f64::from_bits(0xBFCF_FFFF_FFFF_7999),
    f64::from_bits(0x3FC9_9999_99A0_BBCF),
    f64::from_bits(0xBFC5_555B_5558_AE30),
    f64::from_bits(0x3FC2_4915_ABB0_6A90),
];
/// How far off `ln (1 + r)` may be, as a part of `r`: 0x1.d1p-61, proven in `cr_log_tiny` of `log.c`.
const NEAR_ONE_ERROR: f64 = f64::from_bits(0x3C2D_1000_0000_0000);

/// The numbers for which [`near_one`] is right: from 1 - 1/512 up to 1 + 1/512.
const NEAR_ONE_RANGE: Range<f64> =
    f64::from_bits(0x3FEF_F000_0000_0000)..f64::from_bits(0x3FF0_0800_0000_0000);

/// `log(x)`: the number nearest the natural logarithm of `x`. It's `na` for 0 and below.
#[must_use]
pub fn log(x: f64) -> f64 {
    if !x.is_finite() || x <= 0.0 {
        return NA;
    }
    finite_or_na(quick(x).unwrap_or_else(|| accurate(x)))
}

/// `ln x`, or `None` if the error of the quick calculation leaves two possible results.
fn quick(x: f64) -> Option<f64> {
    if NEAR_ONE_RANGE.contains(&x) {
        return near_one(x);
    }
    let parts = Parts::of(x);
    let row = quick_tables::INVERSES
        .get(parts.step(9, quick_tables::FIRST_STEP))
        .copied();
    let [inverse, high, low] = row.unwrap_or_default().map(f64::from_bits);
    let exponent = f64::from(parts.exponent);

    let [c2, c3, c4, c5, c6] = QUICK;
    let z = fma(inverse, parts.number(), -1.0);
    let square = z * z;
    let upper = fma(fma(c6, z, c5), square, fma(c4, z, c3));
    let polynomial = fma(upper, z, c2) * square;
    let sum = DoubleDouble::sum(fma(exponent, LN_2.high, high), z);
    let found = DoubleDouble {
        high: sum.high,
        low: fma(exponent, LN_2.low, polynomial + (sum.low + low)),
    };
    found.rounded_if_certain(QUICK_ERROR)
}

/// `ln x` for an `x` in the [`NEAR_ONE_RANGE`], or `None` if the error leaves two possible results.
fn near_one(x: f64) -> Option<f64> {
    let [c2, c3, c4, c5, c6, c7] = NEAR_ONE;
    let r = x - 1.0;
    let square = r * r;
    let high = (c4 + r * c5) + square * (c6 + r * c7);
    let polynomial = (c2 + r * c3) + square * high;
    let found = DoubleDouble::sum(r, square * polynomial);
    found.rounded_if_certain(NEAR_ONE_ERROR * r)
}

/// `ln x`, however near it is to the middle between two numbers.
fn accurate(x: f64) -> f64 {
    let parts = Parts::of(x);
    let row = accurate_tables::INVERSES
        .get(parts.step(8, accurate_tables::FIRST_STEP))
        .copied();
    let [inverse, start] = row.unwrap_or([Wide128::ZERO; 2]);

    let m = Wide128::scaled(false, parts.scaled, -53);
    let z = m.multiply(inverse).add(Wide128::MINUS_ONE);
    let terms = accurate_tables::POLYNOMIAL.iter();
    let polynomial = terms.fold(Wide128::ZERO, |sum, term| sum.multiply(z).add(*term));
    let size = u64::from(parts.exponent.unsigned_abs());
    let exponent = Wide128::scaled(parts.exponent.is_negative(), size, 0);
    let rest = polynomial.multiply(z).add(start);
    rest.add(exponent.multiply(LN_2_WIDE)).nearest()
}

#[cfg(test)]
mod tests {
    use super::{accurate, quick};

    // The accurate calculation gives the same numbers, but takes longer. So the quick ones have to decide
    // nearly always, and their error has to be as small as they say.

    /// How many of `xs` the quick calculation leaves undecided. The others have to be right.
    fn undecided(xs: impl Iterator<Item = f64>) -> usize {
        xs.filter(|x| match quick(*x) {
            Some(found) => {
                assert_eq!(found.to_bits(), accurate(*x).to_bits(), "log({x})");
                false
            }
            None => true,
        })
        .count()
    }

    #[test]
    fn the_quick_calculation_decides_nearly_always() {
        let above =
            (1..50_000_u32).map(|step| f64::from(step) * f64::from(step) * 0.000_137 + 1.01);
        let xs = above.flat_map(|x| [x, 1.0 / x]);
        let count = undecided(xs);
        // CORE-MATH expects about 1 in 2,900, which is 35.
        assert!(count < 100, "{count} of 99,998 undecided");
    }

    #[test]
    fn near_one_it_decides_nearly_always_too() {
        let xs = (1..50_000_u32).map(|step| 1.0 + (f64::from(step) - 25_000.3) / 12_900_000.0);
        // The error range is 1.8 × 2^-60 of `r` wide, and numbers there are 2^-53 to 2^-52 of `r` apart, so about
        // 350 to 710 stay open.
        let count = undecided(xs);
        assert!(count < 1_000, "{count} of 49,999 undecided");
    }
}
