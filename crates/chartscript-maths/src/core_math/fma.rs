//! Fused multiply-add, in integers. It uses no instruction that only some processors have, and nothing that a
//! feature of another crate can change, so it gives the same bits on every machine (ADR 0013).

use core::cmp::Ordering;

use crate::binary::{EXPONENT_OF_ONE, FRACTION_BITS, WHOLE_SCALE, significand_and_scale};

/// `x × y + z`, rounded once: to the nearest number, and halfway between two to the even one.
pub(super) fn fma(x: f64, y: f64, z: f64) -> f64 {
    let is_finite = x.is_finite() && y.is_finite() && z.is_finite();
    if x == 0.0 || y == 0.0 || !is_finite {
        // Here the product has nothing to round.
        return x * y + z;
    }
    if z == 0.0 {
        return x * y;
    }
    let product = Exact::of(x).multiply(Exact::of(y));
    product.add(Exact::of(z)).map_or(0.0, Exact::nearest)
}

/// `bits × 2^exponent`, or that below 0. The bits are never 0.
#[derive(Clone, Copy, Debug)]
struct Exact {
    is_negative: bool,
    bits: u128,
    exponent: i32,
}

impl Exact {
    /// The value of a finite number that isn't 0. Its bits are below 2^53.
    fn of(x: f64) -> Self {
        let (significand, scale) = significand_and_scale(x);
        Self {
            is_negative: x.is_sign_negative(),
            bits: u128::from(significand),
            exponent: scale.checked_signed_diff(WHOLE_SCALE).unwrap_or(0),
        }
    }

    /// `self × other` exactly, for two numbers from [`of`](Self::of). Its bits are below 2^106.
    fn multiply(self, other: Self) -> Self {
        Self {
            is_negative: self.is_negative != other.is_negative,
            bits: self.bits.wrapping_mul(other.bits),
            exponent: self.exponent.saturating_add(other.exponent),
        }
    }

    /// The same number with bits from 2^125 up to 2^126. Of two such numbers the one with the larger exponent is
    /// larger, and the sum of their bits can't overflow.
    fn aligned(self) -> Self {
        let places = self.bits.leading_zeros().saturating_sub(2);
        Self {
            bits: self.bits << places,
            exponent: self.exponent.saturating_sub_unsigned(places),
            ..self
        }
    }

    /// `self + other`, or `None` if that's 0, for numbers with bits below 2^106.
    ///
    /// Aligned, the last 20 bits of both are 0. So bits are lost only when the exponents are more than 20 apart.
    /// The sum then still has over 120 bits, and its last bit is 1, which says that there was more.
    fn add(self, other: Self) -> Option<Self> {
        let [one, two] = [self, other].map(Self::aligned);
        let sizes = (one.exponent, one.bits).cmp(&(two.exponent, two.bits));
        let (large, small) = match sizes {
            Ordering::Less => (two, one),
            Ordering::Equal | Ordering::Greater => (one, two),
        };
        let below = shifted(small.bits, large.exponent.abs_diff(small.exponent));
        let bits = if large.is_negative == small.is_negative {
            large.bits.wrapping_add(below)
        } else {
            large.bits.wrapping_sub(below)
        };
        (bits != 0).then_some(Self { bits, ..large })
    }

    /// The `f64` nearest the number, and halfway between two the even one. Past the largest number it's an infinity.
    fn nearest(self) -> f64 {
        /// How far the bits move down when the top one is set, to leave the 53 of an `f64` and 2 more.
        const SPARE: u32 = 127 - FRACTION_BITS - 2;
        /// The largest `field` below.
        const LARGEST: i32 = 0x7FE - 1;

        let zeros = self.bits.leading_zeros();
        // The result's exponent field, less 1: adding the 53 bits, whose leading 1 lies in the field, adds that 1.
        let field = self
            .exponent
            .saturating_add(127)
            .saturating_sub_unsigned(zeros)
            .saturating_add(i32::from(EXPONENT_OF_ONE))
            .saturating_sub(1);
        // A result too small for a normal number has the field 0, and fewer bits.
        let missing = field.min(0).unsigned_abs();
        let kept = shifted(self.bits << zeros, SPARE.saturating_add(missing));
        // The last 2 bits are cut off: 2 is exactly half, and 3 is more. The third is that of the result.
        let goes_up = matches!(kept & 0b111, 0b011 | 0b110 | 0b111);
        let rounded = u64::try_from(kept >> 2)
            .unwrap_or(0)
            .saturating_add(u64::from(goes_up));
        let size = if field > LARGEST {
            f64::INFINITY
        } else {
            let above = u64::try_from(field).unwrap_or(0) << FRACTION_BITS;
            // Rounding up can carry into the field. After the largest number that gives the infinity.
            f64::from_bits(above.saturating_add(rounded))
        };
        if self.is_negative { -size } else { size }
    }
}

/// `bits` moved down by `places`. If that loses anything but zeros, the last bit is 1.
fn shifted(bits: u128, places: u32) -> u128 {
    let kept = bits.checked_shr(places).unwrap_or(0);
    let is_exact = kept.checked_shl(places).unwrap_or(0) == bits;
    kept | u128::from(!is_exact)
}

#[cfg(test)]
mod tests {
    use super::fma;

    /// The least number above 0.
    const LEAST: f64 = f64::from_bits(1);
    /// Half the distance from 1 to the next number.
    const HALF: f64 = f64::EPSILON / 2.0;

    #[track_caller]
    fn check(x: f64, y: f64, z: f64, expected: f64) {
        let found = fma(x, y, z);
        assert_eq!(
            found.to_bits(),
            expected.to_bits(),
            "{x:e} × {y:e} + {z:e} gave {found:e}, not {expected:e}"
        );
    }

    // #154: `libm::fma` 0.2.16 gives 1 for this.
    #[test]
    fn the_input_that_libm_rounds_the_wrong_way() {
        let x = f64::from_bits(0x3FF0_0000_02D4_13CA);
        let y = f64::from_bits(0x3C9F_FFFF_FA57_D86D);
        check(x, y, 1.0, 1.0_f64.next_up());
    }

    #[test]
    fn exact_halves_go_to_the_even_number() {
        let next = 1.0_f64.next_up();
        for sign in [1.0, -1.0] {
            check(sign, HALF, sign, sign);
            check(sign, HALF, sign * next, sign * next.next_up());
            // The least bit more or less than half decides.
            check(sign * HALF, next, sign, sign * next);
            check(sign * HALF, 1.0_f64.next_down(), sign * next, sign * next);
            // A product that is halfway itself: (2^27 - 1)² has 54 bits, and is odd.
            let odd = 134_217_727.0;
            check(sign * odd, odd, sign * LEAST, sign * (odd * odd).next_up());
            check(sign * odd, odd, -sign * LEAST, sign * odd * odd);
        }
    }

    #[test]
    fn what_cancels_leaves_the_rest() {
        let next = 1.0_f64.next_up();
        // The square of 1 + 2^-52 is 1 + 2^-51 + 2^-104.
        check(next, next, -(next * next), HALF * HALF * 4.0);
        check(-next, next, next * next, -HALF * HALF * 4.0);
        // Nothing left is 0, and never -0.
        check(3.0, 5.0, -15.0, 0.0);
        check(-3.0, 5.0, 15.0, 0.0);
    }

    #[test]
    fn zeros_keep_their_signs() {
        check(-0.0, 5.0, -0.0, -0.0);
        check(-0.0, 5.0, 0.0, 0.0);
        check(5.0, 0.0, -3.0, -3.0);
        // Too small for a number, but still below 0.
        check(-LEAST, LEAST, 0.0, -0.0);
        check(-LEAST, 0.5, 0.0, -0.0);
        check(3.0, 5.0, 0.0, 15.0);
    }

    #[test]
    fn small_results_round_once_too() {
        let least_normal = f64::MIN_POSITIVE;
        check(LEAST, 0.5, LEAST, 2.0 * LEAST);
        check(LEAST, 0.5, 2.0 * LEAST, 2.0 * LEAST);
        check(LEAST, 0.5_f64.next_down(), LEAST, LEAST);
        check(LEAST, 0.5_f64.next_up(), 2.0 * LEAST, 3.0 * LEAST);
        // Half a step below 0 goes to the even number, which is -0.
        check(least_normal, HALF, -LEAST, -0.0);
        check(least_normal, HALF * 0.5, -LEAST, -LEAST);
        // The largest subnormal and half a step more is the least normal number.
        check(LEAST, 0.5, least_normal.next_down(), least_normal);
    }

    #[test]
    fn large_results_round_to_an_infinity_or_the_largest_number() {
        let step = f64::MAX - f64::MAX.next_down();
        check(f64::MAX, 2.0, -f64::MAX, f64::MAX);
        check(step, 0.5, f64::MAX, f64::INFINITY);
        check(step, 0.5_f64.next_down(), f64::MAX, f64::MAX);
        check(-step, 0.5, -f64::MAX, -f64::INFINITY);
        check(f64::MAX, f64::MAX, -f64::MAX, f64::INFINITY);
        check(f64::MAX, -2.0, 1.0, -f64::INFINITY);
        // What isn't finite gives what the two operations give.
        check(f64::INFINITY, 2.0, 1.0, f64::INFINITY);
        check(2.0, f64::NEG_INFINITY, 1.0, f64::NEG_INFINITY);
        check(2.0, 3.0, f64::NEG_INFINITY, f64::NEG_INFINITY);
        assert!(fma(f64::NAN, 1.0, 1.0).is_nan());
    }

    /// Numbers that look random, and are the same in every run.
    struct Random(u64);

    impl Random {
        fn bits(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut mixed = self.0;
            mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            mixed ^ (mixed >> 31)
        }

        /// A number with the exponent field `field`, or the nearest one that a finite number can have. Often its
        /// last bits are 0, so that sums lie exactly halfway.
        fn with_field(&mut self, field: u64) -> f64 {
            let zeros = [0, 0, 26, 40, 51][usize::try_from(self.bits() % 5).unwrap()];
            let fraction = (self.bits() >> 12 >> zeros) << zeros;
            let size = f64::from_bits((field.min(0x7FE) << 52) | fraction);
            if self.bits().is_multiple_of(2) {
                size
            } else {
                -size
            }
        }

        /// `x`, `y` and `z`: any bits, or a `z` close enough to the product in size that both count.
        fn inputs(&mut self) -> [f64; 3] {
            if self.bits().is_multiple_of(8) {
                return [(); 3].map(|()| f64::from_bits(self.bits()));
            }
            let field = self.bits() % 0x7FF;
            // The field of the product, more or less, from subnormal results to ones that are too large.
            let target = self.bits() % 0x880;
            let x = self.with_field(field);
            let y = self.with_field(target.strict_add(1023).saturating_sub(field));
            let product = x * y;
            let z = match self.bits() % 4 {
                0 if product.is_finite() => -product,
                1 if product.is_finite() => -product.next_up(),
                _ => {
                    let apart = self.bits() % 120;
                    self.with_field(target.strict_add(60).saturating_sub(apart))
                }
            };
            [x, y, z]
        }
    }

    // ADR 0013: the same bits on every machine. If only some targets fail, their results differ. On the native ones
    // each result is also the processor's, or that of the system's C library.
    #[test]
    fn random_results_are_right_and_the_same_everywhere() {
        let mut random = Random(91);
        let mut hash = 0xCBF2_9CE4_8422_2325_u64;
        for _ in 0..200_000 {
            let [x, y, z] = random.inputs();
            let found = fma(x, y, z);
            #[cfg(not(target_family = "wasm"))]
            {
                extern crate std;
                let expected = x.mul_add(y, z);
                assert!(
                    found.to_bits() == expected.to_bits() || found.is_nan() && expected.is_nan(),
                    "{x:e} × {y:e} + {z:e} gave {found:e}, not {expected:e}"
                );
            }
            // Not every machine gives the same NaN.
            let bits = if found.is_nan() { 0 } else { found.to_bits() };
            hash = (hash ^ bits).wrapping_mul(0x0100_0000_01B3);
        }
        assert_eq!(hash, 0x1C98_D20E_7CCF_8747, "the hash of every result");
    }
}
