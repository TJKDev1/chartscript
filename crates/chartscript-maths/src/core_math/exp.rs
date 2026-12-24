//! `exp`, correctly rounded.
//!
//! Ported from `src/binary64/exp/exp.c` of CORE-MATH, commit
//! 441f0ee772d5643ff21b223ebdaf320505302694.
//! Copyright (c) 2022-2026 Alexei Sibidanov <sibid@uvic.ca>.
//! MIT licence, see LICENSE-CORE-MATH.
//!
//! `x` is `t × ln 2 / 4096 + rest`, for the whole number `t` nearest `x × 4096 / ln 2`. So `e^x` is
//! `2^power × 2^(i/64) × 2^(j/4096) × e^rest`, where `t` holds `power`, `i` and `j`. Two tables have the
//! middle two, and a polynomial gives the last, whose `rest` is below 2^-13.
//!
//! A table has the few inputs that even the accurate calculation may get wrong.

mod tables;

use super::double_double::DoubleDouble;
use super::steps::Steps;
use crate::arithmetic::{NA, finite_or_na};
use crate::binary::FRACTION_BITS;
use tables::{COARSE, EXCEPTIONS, FINE};

/// From here on `e^x` rounds past the largest number: 0x1.62e42fefa39fp+9, which is just above
/// `1024 × ln 2`.
const TOO_LARGE: f64 = 709.782_712_893_384_1;
/// Down from here `e^x` rounds to 0: -0x1.74910d52d3052p+9.
const TOO_SMALL: f64 = -745.133_219_101_941_2;
/// Below this `e^x` is subnormal: -0x1.6232bdd7abcd2p+9.
const SUBNORMAL_BELOW: f64 = -708.396_418_532_264_1;
/// Up to this size, 2^-54, `e^x` rounds to 1.
const NEARLY_ZERO: f64 = f64::from_bits(0x3C90_0000_0000_0000);

/// `ln 2 / 4096` in three parts. The first has so few bits that its product with a `t` is exact.
const STEP: [f64; 3] = [
    f64::from_bits(0x3F26_2E42_FF00_0000),
    f64::from_bits(0x3D07_1843_2A1B_0E26),
    f64::from_bits(0x3999_FF03_4254_2FC3),
];

/// The coefficients of `rest` to `rest^4` in the quick calculation, made by CORE-MATH with Sollya: off by less than
/// 2^-76.173 for a `rest` up to `ln 2 / 2^13` in size.
const QUICK: [f64; 4] = [
    1.0,
    0.5,
    f64::from_bits(0x3FC5_5555_557E_54FF),
    f64::from_bits(0x3FA5_5555_553A_12F4),
];
/// How far off the quick calculation may be, before the power of 2: 0x1.27p-62. It's from `exp.c`, which gives no
/// proof.
const QUICK_ERROR: f64 = f64::from_bits(0x3C12_7000_0000_0000);

/// The coefficients of `rest` to `rest^7` in the accurate calculation, made by CORE-MATH with Sollya for a `rest`
/// below 2^-13.528 in size. `exp.c` doesn't give their error.
const ACCURATE: [[u64; 2]; 7] = [
    [0x3FF0_0000_0000_0000, 0],
    [0x3FE0_0000_0000_0000, 0x39C7_12F7_2ECE_C2CF],
    [0x3FC5_5555_5555_5555, 0x3C65_5555_5555_4D07],
    [0x3FA5_5555_5555_5555, 0x3C45_5194_D282_75DA],
    [0x3F81_1111_1111_1111, 0x3C01_2FAA_0E1C_0F7B],
    [0x3F56_C16C_16DA_6973, 0xBBF4_BA45_AB25_D2A3],
    [0x3F2A_01A0_19EB_7F31, 0xBBC9_091D_845E_CD36],
];

/// `exp(x)`: the number nearest `e^x`. It's `na` past the largest number, and 0 far below 0.
#[must_use]
pub fn exp(x: f64) -> f64 {
    if x.is_nan() || x >= TOO_LARGE {
        return NA;
    }
    if x <= TOO_SMALL {
        return 0.0;
    }
    if x.abs() <= NEARLY_ZERO {
        return 1.0;
    }
    let reduced = Reduced::of(x);
    finite_or_na(reduced.quick().unwrap_or_else(|| reduced.accurate()))
}

/// An `x`, with the whole steps in it.
#[derive(Clone, Copy, Debug)]
struct Reduced {
    x: f64,
    steps: Steps,
    /// `2^(i/64) × 2^(j/4096)`
    scale: DoubleDouble,
}

impl Reduced {
    fn of(x: f64) -> Self {
        let steps = Steps::nearest(x);
        Self {
            x,
            steps,
            scale: steps.coarse(&COARSE).multiply(steps.fine(&FINE)),
        }
    }

    /// `e^x`, or `None` if the error of the quick calculation leaves two possible results.
    fn quick(self) -> Option<f64> {
        let [first, second, _] = STEP;
        let [c1, c2, c3, c4] = QUICK;
        let t = self.steps.count;
        let rest = (self.x - first * t) + second * t;
        let polynomial = (c1 + rest * c2) + rest * rest * (c3 + rest * c4);
        let found = DoubleDouble {
            high: self.scale.high,
            low: self.scale.low + self.scale.high * rest * polynomial,
        };
        let rounded = self.aligned(found).rounded_if_certain(QUICK_ERROR)?;
        Some(self.scaled(rounded))
    }

    /// `e^x`, however near it is to the middle between two numbers.
    fn accurate(self) -> f64 {
        let [first, second, third] = STEP;
        let t = self.steps.count;
        let middle = DoubleDouble::product(second, t);
        let sum = DoubleDouble::sum(self.x - first * t, middle.high);
        let rest = DoubleDouble {
            high: sum.high,
            low: sum.low + (third * t + middle.low),
        };
        let mut terms = ACCURATE.iter().rev().copied().map(DoubleDouble::from_bits);
        let last = terms.next().unwrap_or(DoubleDouble::from_bits([0; 2]));
        let polynomial = terms.fold(last, |sum_so_far, term| rest.multiply_add(sum_so_far, term));
        let grown = rest.multiply(polynomial).multiply(self.scale);
        let aligned = self.aligned(self.scale.add(grown));
        self.scaled(exception(self.x).unwrap_or(aligned.high + aligned.low))
    }

    /// A subnormal result has fewer than 53 bits, so rounding `found` first and scaling it after would round
    /// twice. For one, this adds `2^(-1022 - power)`. The last bit of the sum is then the last bit of the result,
    /// and its fraction is the result's.
    fn aligned(self, found: DoubleDouble) -> DoubleDouble {
        /// `2^-1022`
        const LEAST_NORMAL: u64 = 1 << FRACTION_BITS;

        if self.x >= SUBNORMAL_BELOW {
            return found;
        }
        let large = f64::from_bits(LEAST_NORMAL.wrapping_sub(self.steps.power_field()));
        let moved = DoubleDouble::sum(large, found.high);
        DoubleDouble {
            high: moved.high,
            low: moved.low + found.low,
        }
    }

    /// `2^power × number`, for a rounded number that [`aligned`](Self::aligned) gave.
    fn scaled(self, number: f64) -> f64 {
        const FRACTION: u64 = (1 << FRACTION_BITS) - 1;

        if self.x < SUBNORMAL_BELOW {
            f64::from_bits(number.to_bits() & FRACTION)
        } else {
            self.steps.times_power(number)
        }
    }
}

/// `e^x` before its power of two, if `x` is one of the [`EXCEPTIONS`].
fn exception(x: f64) -> Option<f64> {
    let found = EXCEPTIONS.iter().find(|[input, ..]| *input == x.to_bits());
    found.map(|[_, high, low]| f64::from_bits(*high) + f64::from_bits(*low))
}

#[cfg(test)]
mod tests {
    use super::Reduced;

    // The accurate calculation gives the same numbers, but takes longer. So the quick one has to decide
    // nearly always, and its error has to be as small as it says.
    #[test]
    fn the_quick_calculation_decides_nearly_always() {
        let mut undecided = 0_u32;
        for step in -74_000..70_900_i32 {
            let x = f64::from(step) / 100.0 + 0.001_7;
            let reduced = Reduced::of(x);
            let accurate = reduced.accurate();
            match reduced.quick() {
                Some(quick) => assert_eq!(quick.to_bits(), accurate.to_bits(), "exp({x})"),
                None => undecided = undecided.strict_add(1),
            }
        }
        // Twice its error is about a 445th of a number's last bit, so that's 325 or so.
        assert!(undecided < 500, "{undecided} of 144,900 undecided");
    }
}
