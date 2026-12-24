//! `pow`, correctly rounded.
//!
//! Ported from `src/binary64/pow/pow.c` and `pow.h` of CORE-MATH, commit
//! 441f0ee772d5643ff21b223ebdaf320505302694.
//! Copyright (c) 2022-2025 CERN and Inria. Authors: Tom Hubrecht and Paul Zimmermann.
//! MIT licence, see LICENSE-CORE-MATH.
//!
//! `x^y` is `e^(y × ln x)`. The logarithm and the exponential are worked out as in `log` and `exp`, but the
//! logarithm to more bits, because `y` makes its error larger.
//!
//! Two steps of CORE-MATH are left out. Its 128-bit calculation, between the quick one and the accurate one, only
//! saves time. Its `exact_pow` finds the powers that lie exactly halfway between two numbers, such as
//! `(2^27 - 1)^2`, which is odd and has 54 bits. Here `Wide256::nearest` treats a result within its error of halfway as
//! exactly halfway, and takes the even neighbour.
//!
//! That is right as long as no other power comes so near to halfway. None is known, but it isn't proven: at the same
//! point CORE-MATH stops and asks for a report.

mod accurate_tables;
mod quick_tables;

use super::double_double::DoubleDouble;
use super::fma::fma;
use super::parts::{LN_2, Parts};
use super::steps::Steps;
use super::wide256::Wide256;
use crate::arithmetic::{NA, equal, finite_or_na, remainder};
use crate::round::sqrt;

/// `ln 2` to 256 bits.
const LN_2_HUGE: Wide256 = Wide256::plus(
    1,
    [
        0xB172_17F7_D1CF_79AB_C9E3_B398_03F2_F6AF,
        0x40F3_4326_7298_B62D_8A0D_175B_8BAA_FA2B,
    ],
);

/// `ln 2 / 4096` in two parts.
const STEP: DoubleDouble = DoubleDouble::from_bits([0x3F26_2E42_FEFA_39EF, 0x3BBA_BC9E_3B39_803F]);

/// The coefficients of `z^3` to `z^8` for `ln (1 + z)`, made by CORE-MATH with Sollya: off by less than 2^-81.63 for a
/// `z` up to 0.00403 in size.
const LOGARITHM: [f64; 6] = [
    f64::from_bits(0x3FD5_5555_5555_5558),
    f64::from_bits(0xBFD0_0000_0000_0003),
    f64::from_bits(0x3FC9_9999_9981_F535),
    f64::from_bits(0xBFC5_5555_553D_1EB4),
    f64::from_bits(0x3FC2_4945_26FD_4A06),
    f64::from_bits(0xBFC0_001F_0C80_E8CE),
];
/// The coefficients of `z^2` to `z^4` for `e^z`, made by CORE-MATH with Sollya: off by less than 2^-74.34 for a `z` up
/// to 2^-12.905 in size.
const EXPONENTIAL: [f64; 3] = [
    0.5,
    f64::from_bits(0x3FC5_5555_5599_7996),
    f64::from_bits(0x3FA5_5555_5584_9D8D),
];

/// `pow(x, y)`: the number nearest `x^y`. It's `na` past the largest number, for a negative `x` to a power that
/// isn't whole, and for 0 to a negative power. Anything to the power 0 is 1, but for `na`.
#[must_use]
pub fn pow(x: f64, y: f64) -> f64 {
    if !(x.is_finite() && y.is_finite()) {
        return NA;
    }
    let is_whole = equal(remainder(y, 1.0), 0.0);
    if (x < 0.0 && !is_whole) || (equal(x, 0.0) && y < 0.0) {
        return NA;
    }
    let size = x.abs();
    let power = if equal(y, 0.0) || equal(size, 1.0) {
        1.0
    } else if equal(size, 0.0) {
        0.0
    } else {
        above_zero(size, y)
    };
    let is_odd = equal(remainder(y, 2.0).abs(), 1.0);
    let has_minus = x.is_sign_negative() && is_odd;
    finite_or_na(if has_minus { -power } else { power })
}

/// `x^y` for an `x` above 0 that isn't 1. Infinite if it's past the largest number.
fn above_zero(x: f64, y: f64) -> f64 {
    /// 2^-64. `ln x` is at most 745 in size, so for a `y` up to this `x^y` is nearer 1 than 2^-54, which is half the
    /// distance to the number below.
    const TINY: f64 = f64::from_bits(0x3BF0_0000_0000_0000);
    /// 2^64. `ln x` is at least 2^-53 in size, so from this `y` on `x^y` is at least `e^2048` or at most `e^-2048`.
    const HUGE: f64 = f64::from_bits(0x43F0_0000_0000_0000);

    // Each of the first three rounds once at most. The accurate calculation takes long, and a square that lies halfway
    // between two numbers would need it.
    if equal(y, 1.0) {
        x
    } else if equal(y, 2.0) {
        x * x
    } else if equal(y, 0.5) {
        sqrt(x)
    } else if y.abs() <= TINY {
        1.0
    } else if y.abs() >= HUGE {
        if (x - 1.0).is_sign_positive() == y.is_sign_positive() {
            f64::INFINITY
        } else {
            0.0
        }
    } else {
        quick(x, y).unwrap_or_else(|| accurate(x, y))
    }
}

/// `ln x` in two parts, and the largest error of `x^y` that follows from it, relative to `x^y`. The errors are from
/// algorithm `phase_1` of T. Hubrecht, C.-P. Jeannerod and P. Zimmermann, "Towards a correctly-rounded and fast power
/// function in binary64 arithmetic", ARITH 2023.
fn logarithm(x: f64) -> (DoubleDouble, f64) {
    /// 0x1.27p-64: 2^-63.797 rounded up.
    const ERROR: f64 = f64::from_bits(0x3BF2_7000_0000_0000);
    /// 0x1.57p-58: 2^-57.579 rounded up, for where much of the logarithm cancels.
    const ERROR_NEAR_ONE: f64 = f64::from_bits(0x3C55_7000_0000_0000);
    /// 2^-24
    const CANCELS: f64 = f64::from_bits(0x3E70_0000_0000_0000);

    let parts = Parts::of(x);
    let row = quick_tables::INVERSES
        .get(parts.step(8, quick_tables::FIRST_STEP))
        .copied();
    let [inverse, high, low] = row.unwrap_or_default().map(f64::from_bits);
    let exponent = f64::from(parts.exponent);

    let z = fma(inverse, parts.number(), -1.0);
    let whole = DoubleDouble::sum(fma(exponent, LN_2.high, high), z);
    let whole_low = whole.low + fma(exponent, LN_2.low, low);
    let rest = logarithm_tail(z);
    let sum = DoubleDouble::sum(whole.high, rest.high);
    let found = DoubleDouble {
        high: sum.high,
        low: sum.low + (whole_low + rest.low),
    };
    let is_large = (found.high.abs() * CANCELS..).contains(&found.low.abs());
    if parts.exponent == 0 && is_large {
        (DoubleDouble::sum(found.high, found.low), ERROR_NEAR_ONE)
    } else {
        (found, ERROR)
    }
}

/// `ln (1 + z) - z`, for a `z` of at most 33/8192 in size.
fn logarithm_tail(z: f64) -> DoubleDouble {
    let [c3, c4, c5, c6, c7, c8] = LOGARITHM;
    let square = DoubleDouble::product(z, z);
    let high = fma(c8, z, c7);
    let middle = fma(high, square.high, fma(c6, z, c5));
    let all = fma(middle, square.high, fma(c4, z, c3));
    DoubleDouble {
        high: -0.5 * square.high,
        low: fma(all * square.high, z, -0.5 * square.low),
    }
}

/// `x^y` for an `x` above 0 that isn't 1 and a `y` between 2^-64 and 2^64 in size, or `None` if the error of the quick
/// calculation leaves two possible results. Infinite if it's past the largest number.
fn quick(x: f64, y: f64) -> Option<f64> {
    /// From here on the result is surely past the largest number: 0x1.62e4316ea5df9p+9. It's a little above the limit in
    /// `exp.rs`, because `r` has an error.
    const TOO_LARGE: f64 = 709.782_758_551_590_7;
    /// Below this the result is surely 0, with the same margin: -0x1.74910ee4e8a27p+9.
    const TOO_SMALL: f64 = -745.133_267_034_140_7;
    /// Between these the result is surely a normal number: -0x1.483b8cca421afp+9 and 0x1.62e42e709a95bp+9. The lower end
    /// is CORE-MATH's, found by experiment to keep the low part of the result from underflowing. We don't scale that
    /// part, so a lower end would do too, and only save time.
    const LEAST_PRECISE: f64 = -656.465_234_071_996_6;
    const LARGEST_PRECISE: f64 = 709.782_667_232_018_3;

    let (ln_x, error) = logarithm(x);
    let product = DoubleDouble::product(y, ln_x.high);
    let r = DoubleDouble {
        high: product.high,
        low: fma(y, ln_x.low, product.low),
    };
    match r.high {
        TOO_LARGE.. => return Some(f64::INFINITY),
        ..TOO_SMALL => return Some(0.0),
        LEAST_PRECISE..=LARGEST_PRECISE => {}
        _ => return None,
    }
    let steps = Steps::nearest(r.high);
    let found = exponential(r, steps);
    let rounded = found.rounded_if_certain(error * found.high)?;
    Some(steps.times_power(rounded))
}

/// `e^r` before its power of two, a number from 1 to 2.
fn exponential(r: DoubleDouble, steps: Steps) -> DoubleDouble {
    let t = steps.count;
    let z = fma(STEP.high, -t, r.high) + fma(STEP.low, -t, r.low);
    let [c2, c3, c4] = EXPONENTIAL;
    let slope = fma(fma(fma(c4, z, c3), z, c2), z, 1.0);
    let product = DoubleDouble::product(z, slope);
    let sum = DoubleDouble::sum(1.0, product.high);
    let grown = DoubleDouble {
        high: sum.high,
        low: sum.low + product.low,
    };
    let fine = steps.fine(&quick_tables::FINE);
    fine.fused(steps.coarse(&quick_tables::COARSE)).fused(grown)
}

/// `x^y` for an `x` above 0, however near it is to the middle between two numbers.
///
/// It's off by less than a 2^-240th of the result. The header says why that's enough.
fn accurate(x: f64, y: f64) -> f64 {
    let y_parts = Parts::of(y.abs());
    let y_exponent = y_parts.exponent.saturating_sub(53);
    let y_huge = Wide256::scaled(y.is_sign_negative(), y_parts.scaled, y_exponent);
    let r = accurate_logarithm(x).multiply(y_huge);
    // `e^1024` is far past the largest number, and `e^-1024` far below the smallest.
    if r.exponent >= 10 {
        return if r.is_negative { 0.0 } else { f64::INFINITY };
    }
    accurate_exponential(r).nearest()
}

/// `ln x` to about 250 bits.
fn accurate_logarithm(x: f64) -> Wide256 {
    let parts = Parts::of(x);
    let row = accurate_tables::INVERSES
        .get(parts.step(7, accurate_tables::FIRST_STEP))
        .copied();
    let [inverse, start] = row.unwrap_or([Wide256::ZERO; 2]);
    // Both products are exact: there are few bits in an inverse.
    let near = Wide256::scaled(false, parts.scaled, -53).multiply(inverse);
    let fine = u64::try_from(near.times_power(13).whole()).unwrap_or(0);
    let fine_step = fine.saturating_sub(accurate_tables::FIRST_FINE_STEP);
    let fine_place = usize::try_from(fine_step).unwrap_or(0);
    let fine_row = accurate_tables::FINE_INVERSES.get(fine_place).copied();
    let [fine_inverse, fine_start] = fine_row.unwrap_or([Wide256::ZERO; 2]);

    let z = near.multiply(fine_inverse).add(Wide256::MINUS_ONE);
    let terms = accurate_tables::LOGARITHM.iter();
    let polynomial = terms.fold(Wide256::ZERO, |sum, term| sum.multiply(z).add(*term));
    let size = u64::from(parts.exponent.unsigned_abs());
    let exponent = Wide256::scaled(parts.exponent.is_negative(), size, 0);
    polynomial
        .multiply(z)
        .add(fine_start)
        .add(start)
        .add(exponent.multiply(LN_2_HUGE))
}

/// `e^r` to about 241 bits, for an `r` below 1,024 in size.
fn accurate_exponential(r: Wide256) -> Wide256 {
    /// `4096 / ln 2` to 64 bits, which is enough: it only picks `k`, and `rest` is worked out from `k` exactly enough
    /// whatever it is.
    const STEPS_PER_ONE: Wide256 =
        Wide256::plus(0, [0xB8AA_3B29_5C17_F0BC_0000_0000_0000_0000, 0]).times_power(12);

    // Towards 0, so `rest` can be nearly a whole step. The polynomial allows for that.
    let k = r.multiply(STEPS_PER_ONE).whole();
    let steps = Wide256::scaled(k.is_negative(), u64::from(k.unsigned_abs()), -12);
    let rest = r.add(steps.multiply(LN_2_HUGE).negated());
    let terms = accurate_tables::EXPONENTIAL.iter();
    let polynomial = terms.fold(Wide256::ZERO, |sum, term| sum.multiply(rest).add(*term));
    let entry = |table: &[Wide256; 64], index: i32| {
        let place = usize::try_from(index & 63).unwrap_or(0);
        table.get(place).copied().unwrap_or(Wide256::ZERO)
    };
    polynomial
        .multiply(entry(&accurate_tables::COARSE, k >> 6))
        .multiply(entry(&accurate_tables::FINE, k))
        .times_power(k >> 12)
}

#[cfg(test)]
mod tests {
    use super::{accurate, exponential, quick};
    use crate::core_math::double_double::DoubleDouble;
    use crate::core_math::steps::Steps;

    /// Whether the quick calculation leaves `x^y` undecided. If it doesn't, it has to be right.
    fn is_undecided(x: f64, y: f64) -> bool {
        let found = quick(x, y);
        if let Some(power) = found {
            assert_eq!(power.to_bits(), accurate(x, y).to_bits(), "{x}^{y}");
        }
        found.is_none()
    }

    // The accurate calculation gives the same numbers, but takes longer. So the quick one has to decide nearly
    // always, and its error has to be as small as it says.
    #[test]
    fn the_quick_calculation_decides_nearly_always() {
        let pairs =
            (1..120_u32).flat_map(|i| (1..60_u32).map(move |j| (f64::from(i), f64::from(j))));
        let (mut far, mut near) = (0_u32, 0_u32);
        for (a, b) in pairs {
            for (x, y) in [
                (a * a * 0.137, b * 0.071 - 3.3),
                (1.0 / (a + 0.3), b * 0.83 - 40.1),
            ] {
                far = far.strict_add(u32::from(is_undecided(x, y)));
            }
            let x = 1.0 + (a - 60.2) / 90_000.0;
            near = near.strict_add(u32::from(is_undecided(x, (b - 30.1) * 1_661.0)));
        }
        // Twice the error is about a 900th of a number's last bit, or near an `x` of 1 about a 12th. With far fewer than
        // the 162 there, the error that `quick` allows for would be too small.
        assert!(far < 60, "{far} of 14,042 undecided");
        assert!(
            (120..250).contains(&near),
            "{near} of 7,021 undecided near 1"
        );
    }

    // A result that's surely 0 or too large needs no accurate calculation, and nearly every subnormal one does.
    #[test]
    fn the_quick_calculation_tells_what_is_out_of_range() {
        assert_eq!(quick(10.0, 400.0), Some(f64::INFINITY));
        assert_eq!(quick(10.0, -400.0), Some(0.0));
        assert_eq!(quick(2.0, -1_060.0), None);
        assert_eq!(quick(2.0, 1_023.999_999_999_999_9), None);
    }

    // The error that `quick` allows for is about 2^-64, so what this one adds has to be well below that.
    #[test]
    fn the_quick_exponential_is_precise() {
        // Each with `e^x` before its power of 2, in two parts, worked out to 80 digits. These `x` lose much in the
        // product, so that its low part counts, and little before it.
        for (x, power) in [
            (
                0x4077_5128_F08E_65DE,
                [0x3FF2_C364_E763_51CF, 0x3C92_5FF8_DDC4_BE77],
            ),
            (
                0x4072_D47A_33A3_4786,
                [0x3FF9_3148_63CD_F72B, 0x3C90_28B0_665A_A1E4],
            ),
        ] {
            let high = f64::from_bits(x);
            let found = exponential(DoubleDouble { high, low: 0.0 }, Steps::nearest(high));
            let exact = DoubleDouble::from_bits(power);
            let off = (found.high - exact.high) + (found.low - exact.low);
            // 2^-69
            assert!(
                off.abs() < 1.694_065_894_508_600_7e-21,
                "e^{high}: off by {off:e}"
            );
        }
    }
}
