//! Numbers with 128 bits, for the logarithms that a quick calculation can't tell.
//!
//! A sum or product is off by a few units of the last bit at most. The logarithm made from them is good to about
//! 100 bits, because its polynomial is.
//!
//! Ported from `src/binary64/log/dint.h` of CORE-MATH, commit
//! 441f0ee772d5643ff21b223ebdaf320505302694.
//! Copyright (c) 2022 CERN. Author: Tom Hubrecht.
//! MIT licence, see LICENSE-CORE-MATH.

use core::cmp::Ordering;

/// The top bit of a [`Wide128`], which is set in every number but 0.
const TOP: u128 = 1 << 127;

/// `bits × 2^(exponent - 127)`, or that below 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wide128 {
    is_negative: bool,
    exponent: i32,
    /// 0, or at least [`TOP`].
    bits: u128,
}

impl Wide128 {
    pub(crate) const ZERO: Self = Self::plus(0, 0);
    pub(crate) const MINUS_ONE: Self = Self::minus(0, TOP);

    /// `bits × 2^-(127 + places)`, for `bits` that are 0 or at least [`TOP`].
    pub(crate) const fn plus(places: u32, bits: u128) -> Self {
        Self {
            is_negative: false,
            exponent: 0_i32.saturating_sub_unsigned(places),
            bits,
        }
    }

    /// [`plus`](Self::plus), below 0.
    pub(crate) const fn minus(places: u32, bits: u128) -> Self {
        Self {
            is_negative: true,
            ..Self::plus(places, bits)
        }
    }

    /// The number `size × 2^exponent`, or that below 0.
    pub(crate) fn scaled(is_negative: bool, size: u64, exponent: i32) -> Self {
        if size == 0 {
            return Self::ZERO;
        }
        let zeros = size.leading_zeros();
        Self {
            is_negative,
            exponent: exponent.saturating_add(63).saturating_sub_unsigned(zeros),
            bits: u128::from(size << zeros) << 64,
        }
    }

    /// `self + other`
    pub(crate) fn add(self, other: Self) -> Self {
        if self.bits == 0 {
            return other;
        }
        if other.bits == 0 {
            return self;
        }
        let (large, small) = match self.compare_size(other) {
            Ordering::Less => (other, self),
            Ordering::Equal | Ordering::Greater => (self, other),
        };
        let below = small.shifted(large.exponent.abs_diff(small.exponent));
        if large.is_negative == small.is_negative {
            return large.with_added(below);
        }
        let rest = large.bits.wrapping_sub(below);
        if rest == 0 {
            return Self::ZERO;
        }
        let zeros = rest.leading_zeros();
        Self {
            exponent: large.exponent.saturating_sub_unsigned(zeros),
            bits: rest << zeros,
            ..large
        }
    }

    fn compare_size(self, other: Self) -> Ordering {
        let exponents = self.exponent.cmp(&other.exponent);
        exponents.then(self.bits.cmp(&other.bits))
    }

    /// The bits after a shift down by `places`, rounded.
    fn shifted(self, places: u32) -> u128 {
        let Some(last) = places.checked_sub(1) else {
            return self.bits;
        };
        let doubled = self.bits.checked_shr(last).unwrap_or(0);
        (doubled >> 1).saturating_add(doubled & 1)
    }

    /// The number with `more` added to its bits.
    fn with_added(self, more: u128) -> Self {
        let (bits, overflowed) = self.bits.overflowing_add(more);
        if !overflowed {
            return Self { bits, ..self };
        }
        Self {
            exponent: self.exponent.saturating_add(1),
            bits: TOP.saturating_add(bits >> 1).saturating_add(bits & 1),
            ..self
        }
    }

    /// `self × other`, right to about 126 bits.
    pub(crate) fn multiply(self, other: Self) -> Self {
        if self.bits == 0 || other.bits == 0 {
            return Self::ZERO;
        }
        let [(a, a_low), (b, b_low)] = [self.bits, other.bits].map(halves);
        // The product of the two low halves is too small to matter. None of these can overflow: each
        // is a product of two numbers below 2^64.
        let (cross, overflowed) = a.wrapping_mul(b_low).overflowing_add(a_low.wrapping_mul(b));
        let carried = (cross >> 64).wrapping_add(u128::from(overflowed) << 64);
        let product = a.wrapping_mul(b).wrapping_add(carried);
        // 0 or 1: both numbers have their top bit.
        let spare = product.leading_zeros();
        Self {
            is_negative: self.is_negative != other.is_negative,
            exponent: self
                .exponent
                .saturating_add(other.exponent)
                .saturating_add(1)
                .saturating_sub_unsigned(spare),
            bits: (product << spare).wrapping_add((cross >> 63) & 1),
        }
    }

    /// The `f64` nearest the number, which must be in the range of the normal numbers. Halfway between two it rounds
    /// away from 0. That never matters for `log`: `ln x` is irrational for every `x` but 1, so it's never exactly
    /// halfway.
    pub(crate) fn nearest(self) -> f64 {
        let kept = u64::try_from(self.bits >> 75).unwrap_or(0);
        let rounded = kept.saturating_add(low_bit(self.bits >> 74));
        // The leading 1 of `rounded` adds 1 to the field of the exponent.
        let field = u64::try_from(self.exponent.saturating_add(1022)).unwrap_or(0);
        let size = f64::from_bits((field << 52).saturating_add(rounded));
        if self.is_negative { -size } else { size }
    }
}

/// 1 if `bits` is odd, and 0 otherwise.
fn low_bit(bits: u128) -> u64 {
    u64::from(bits & 1 == 1)
}

/// The high and the low 64 bits.
fn halves(bits: u128) -> (u128, u128) {
    (bits >> 64, bits & u128::from(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::{TOP, Wide128};

    const ONE: Wide128 = Wide128::plus(0, TOP);

    fn at(exponent: i32, bits: u128) -> Wide128 {
        Wide128 {
            exponent,
            ..Wide128::plus(0, bits)
        }
    }

    fn whole(value: i32) -> Wide128 {
        Wide128::scaled(value < 0, u64::from(value.unsigned_abs()), 0)
    }

    #[test]
    fn whole_numbers_add_and_multiply() {
        let values = [0, 1, -1, 2, -2, 3, 7, -8, 1_000, -1_074, 30_001];
        for a in values {
            for b in values {
                assert_eq!(whole(a).add(whole(b)), whole(a.strict_add(b)), "{a} + {b}");
                let product = whole(a.strict_mul(b));
                assert_eq!(whole(a).multiply(whole(b)), product, "{a} × {b}");
            }
        }
        assert_eq!(
            whole(i32::MIN).multiply(Wide128::MINUS_ONE),
            at(31, TOP),
            "-2^31"
        );
    }

    // Each step rounds to 128 bits.
    #[test]
    fn sums_are_rounded() {
        for (a, b, sum) in [
            // Half of the last bit counts as a whole one, and less than that as nothing.
            (ONE, at(-128, TOP), at(0, TOP + 1)),
            (ONE, at(-129, TOP | 1), ONE),
            (ONE, at(-200, TOP), ONE),
            // A sum of 2 or more moves down a place, and rounds again.
            (at(0, TOP | 1), ONE, at(1, TOP | 1)),
            (at(0, u128::MAX), at(0, u128::MAX), at(1, u128::MAX)),
            (at(0, u128::MAX), at(-127, TOP), at(1, TOP)),
        ] {
            assert_eq!(a.add(b), sum, "{a:?} + {b:?}");
            assert_eq!(b.add(a), sum, "{b:?} + {a:?}");
        }
        // What's left when nearly everything cancels.
        let nearly = Wide128::minus(0, TOP | 1);
        assert_eq!(
            ONE.add(nearly),
            Wide128::minus(127, TOP),
            "1 - (1 + 2^-127)"
        );
    }

    #[test]
    fn products_keep_what_the_low_halves_add() {
        // (1 + 2^-64) × (1 + 2^-64) is 1 + 2^-63 + 2^-128, whose last part is too small.
        let low = Wide128::plus(0, TOP | (1 << 63));
        assert_eq!(low.multiply(low), Wide128::plus(0, TOP | (1 << 64)));
        // Times 1 it's the same number, down to the last bit.
        let odd = Wide128::minus(3, TOP | 1);
        assert_eq!(ONE.multiply(odd), odd);
        assert_eq!(odd.multiply(ONE), odd);
        // The largest bits, times the largest: 4 × (1 - 2^-128)², which is 4 × (1 - 2^-127).
        let largest = Wide128::plus(0, u128::MAX);
        let product = largest.multiply(largest);
        assert_eq!(product.exponent, 1);
        assert!(u128::MAX - product.bits <= 4, "{product:?}");
    }

    #[test]
    fn the_nearest_number() {
        let near = |bits| Wide128::plus(0, bits).nearest();
        assert_eq!(near(TOP).to_bits(), 1.0_f64.to_bits());
        assert_eq!(near(TOP | (1 << 75)).to_bits(), 1.0_f64.next_up().to_bits());
        let half = 1 << 74;
        assert_eq!(near(TOP | half).to_bits(), 1.0_f64.next_up().to_bits());
        assert_eq!(near(TOP | (half - 1)).to_bits(), 1.0_f64.to_bits());
        assert_eq!(
            near(u128::MAX).to_bits(),
            2.0_f64.to_bits(),
            "it carries over"
        );
        assert_eq!(whole(-3).nearest().to_bits(), (-3.0_f64).to_bits());
    }
}
