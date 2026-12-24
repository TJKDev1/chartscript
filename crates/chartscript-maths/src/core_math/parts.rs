//! A number taken apart for its logarithm.
//!
//! Ported from `src/binary64/log/log.c` of CORE-MATH, commit
//! 441f0ee772d5643ff21b223ebdaf320505302694.
//! Copyright (c) 2022-2026 INRIA and CERN. Authors: Paul Zimmermann and Tom Hubrecht.
//! MIT licence, see LICENSE-CORE-MATH.

use super::double_double::DoubleDouble;
use crate::binary::{EXPONENT_OF_ONE, FRACTION_BITS};

/// `ln 2` in two parts. The first has so few bits that its product with an exponent is exact.
pub(super) const LN_2: DoubleDouble =
    DoubleDouble::from_bits([0x3FE6_2E42_FEFA_3800, 0x3D2E_F357_93C7_6730]);

const LEADING_ONE: u64 = 1 << FRACTION_BITS;

/// A number above 0, as `m × 2^exponent` for an `m` between about 0.7 and 1.4. So its logarithm has no large
/// parts that cancel.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parts {
    pub(crate) exponent: i32,
    /// `m × 2^53`
    pub(crate) scaled: u64,
}

impl Parts {
    pub(crate) fn of(x: f64) -> Self {
        /// 2^52, which makes every subnormal number a normal one.
        const UP: f64 = 4_503_599_627_370_496.0;
        /// The fraction of the first `f64` above the square root of 2. From there on `m` is halved.
        const HALVED_FROM: u64 = 0x6_A09E_667F_3BCD;

        let (bits, moved) = if x.is_subnormal() {
            ((x * UP).to_bits(), 52)
        } else {
            (x.to_bits(), 0)
        };
        let field = i32::try_from(bits >> FRACTION_BITS).unwrap_or(0);
        let fraction = bits & (LEADING_ONE - 1);
        let ones = LEADING_ONE.saturating_add(fraction);
        let (scaled, up) = if fraction >= HALVED_FROM {
            (ones, 1)
        } else {
            (ones << 1, 0)
        };
        Self {
            exponent: field
                .saturating_sub(i32::from(EXPONENT_OF_ONE))
                .saturating_sub(moved)
                .saturating_add(up),
            scaled,
        }
    }

    /// `m`
    pub(crate) fn number(self) -> f64 {
        // Both are exact: `scaled` is a number with 53 bits, and maybe a 0 after them.
        let is_halved = self.scaled < LEADING_ONE << 1;
        let ones = if is_halved {
            self.scaled
        } else {
            self.scaled >> 1
        };
        let one_to_two = f64::from_bits(1.0_f64.to_bits().saturating_add(ones & (LEADING_ONE - 1)));
        if is_halved {
            one_to_two * 0.5
        } else {
            one_to_two
        }
    }

    /// The step of `m`, for steps of `1 / 2^places`, counted from the step `first`.
    pub(crate) fn step(self, places: u32, first: u64) -> usize {
        let step = self.scaled >> 53_u32.saturating_sub(places);
        usize::try_from(step.saturating_sub(first)).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::Parts;

    #[test]
    fn the_parts_give_the_number() {
        let two = 2.0_f64;
        for (x, m, exponent) in [
            (1.0, 1.0, 0),
            (1.4, 1.4, 0),
            (1.5, 0.75, 1),
            (0.75, 0.75, 0),
            (10.0, 1.25, 3),
            (5e-324, 1.0, -1074),
            (1.5e-323, 0.75, -1072),
            (f64::MIN_POSITIVE, 1.0, -1022),
            (
                f64::MIN_POSITIVE.next_down(),
                1.0_f64.next_down() - f64::EPSILON / 2.0,
                -1022,
            ),
            (f64::MAX, 1.0_f64.next_down(), 1024),
            // On both sides of the square root of 2.
            (
                core::f64::consts::SQRT_2,
                core::f64::consts::SQRT_2 / two,
                1,
            ),
            (
                core::f64::consts::SQRT_2.next_down(),
                core::f64::consts::SQRT_2.next_down(),
                0,
            ),
        ] {
            let parts = Parts::of(x);
            assert_eq!((parts.number(), parts.exponent), (m, exponent), "{x:e}");
        }
    }
}
