//! Numbers with 256 bits, for the powers that a quick calculation can't tell.
//!
//! The form is that of `src/binary64/pow/qint.h` of CORE-MATH, commit
//! 441f0ee772d5643ff21b223ebdaf320505302694.
//! Copyright (c) 2022, 2023 CERN and Inria. Authors: Tom Hubrecht and Paul Zimmermann.
//! MIT licence, see LICENSE-CORE-MATH.
//!
//! The arithmetic is simpler than there: each operation works on all 256 bits, and leaves out at most two of
//! its last ones. CORE-MATH's allow as much or more, so its bounds on the error hold here too.

use core::cmp::Ordering;

/// The top bit of a [`Wide256`], which is set in every number but 0.
const TOP: u128 = 1 << 127;

/// `(high × 2^128 + low) × 2^(exponent - 255)`, or that below 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wide256 {
    pub(crate) is_negative: bool,
    pub(crate) exponent: i32,
    /// `[high, low]`: both 0, or `high` at least [`TOP`].
    bits: [u128; 2],
}

impl Wide256 {
    pub(crate) const ZERO: Self = Self::plus(0, [0, 0]);
    pub(crate) const MINUS_ONE: Self = Self::minus(0, [TOP, 0]);

    /// The number with these `bits`, divided by `2^places`.
    pub(crate) const fn plus(places: u32, bits: [u128; 2]) -> Self {
        Self {
            is_negative: false,
            exponent: 0_i32.saturating_sub_unsigned(places),
            bits,
        }
    }

    /// [`plus`](Self::plus), below 0.
    pub(crate) const fn minus(places: u32, bits: [u128; 2]) -> Self {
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
            bits: [u128::from(size << zeros) << 64, 0],
        }
    }

    /// The high 128 bits.
    pub(crate) const fn high(self) -> u128 {
        self.bits[0]
    }

    /// `-self`
    pub(crate) const fn negated(self) -> Self {
        Self {
            is_negative: !self.is_negative,
            ..self
        }
    }

    /// `self × 2^places`
    pub(crate) const fn times_power(self, places: i32) -> Self {
        Self {
            exponent: self.exponent.saturating_add(places),
            ..self
        }
    }

    /// `self + other`. It's exact if the signs differ and neither is more than twice the other in size.
    pub(crate) fn add(self, other: Self) -> Self {
        if self.high() == 0 {
            return other;
        }
        if other.high() == 0 {
            return self;
        }
        let (large, small) = match self.compare_size(other) {
            Ordering::Less => (other, self),
            Ordering::Equal | Ordering::Greater => (self, other),
        };
        let apart = large.exponent.abs_diff(small.exponent);
        if large.is_negative == small.is_negative {
            return large.with_added(shifted_down(small.bits, apart));
        }
        let rest = difference(large.bits, shifted_down(small.bits, apart));
        // With the top bit gone there's room for one bit more of both, which is all there is if they're one
        // place apart.
        let closer = apart.checked_sub(1).filter(|_| rest[0] < TOP);
        let Some(places) = closer else {
            return large.normalized(rest);
        };
        let doubled = shifted_up(large.bits, 1);
        let finer = difference(doubled, shifted_down(small.bits, places));
        large.times_power(-1).normalized(finer)
    }

    fn compare_size(self, other: Self) -> Ordering {
        let exponents = self.exponent.cmp(&other.exponent);
        exponents.then(self.bits.cmp(&other.bits))
    }

    /// The number with `more` added to its bits.
    fn with_added(self, more: [u128; 2]) -> Self {
        let [a_high, a_low] = self.bits;
        let [b_high, b_low] = more;
        let (low, low_carried) = a_low.overflowing_add(b_low);
        let (sum, carried) = a_high.overflowing_add(b_high);
        let (high, carried_too) = sum.overflowing_add(u128::from(low_carried));
        if !(carried || carried_too) {
            return Self {
                bits: [high, low],
                ..self
            };
        }
        let [halved, low_halved] = shifted_down([high, low], 1);
        Self {
            bits: [TOP.saturating_add(halved), low_halved],
            ..self.times_power(1)
        }
    }

    /// The number with `bits` in place of its own, moved up until the top one is set.
    fn normalized(self, bits: [u128; 2]) -> Self {
        let [high, low] = bits;
        if high == 0 && low == 0 {
            return Self::ZERO;
        }
        let zeros = if high == 0 {
            low.leading_zeros().saturating_add(128)
        } else {
            high.leading_zeros()
        };
        Self {
            exponent: self.exponent.saturating_sub_unsigned(zeros),
            bits: shifted_up(bits, zeros),
            ..self
        }
    }

    /// `self × other`
    pub(crate) fn multiply(self, other: Self) -> Self {
        if self.high() == 0 || other.high() == 0 {
            return Self::ZERO;
        }
        // The products of 64 bits by 64 are added up in eight places, the lowest first, of which only the
        // carry of the lower four counts.
        let mut places = [0_u64; 8];
        for (at, a) in limbs(self.bits).into_iter().enumerate() {
            let mut carry = 0;
            let others = limbs(other.bits).into_iter().chain([0]);
            for (place, b) in places.iter_mut().skip(at).zip(others) {
                let product = u128::from(a).wrapping_mul(u128::from(b));
                let sum = product
                    .wrapping_add(u128::from(*place))
                    .wrapping_add(u128::from(carry));
                *place = low_half(sum);
                carry = low_half(sum >> 64);
            }
        }
        let [.., third, a, b, c, d] = places;
        let joined = |high, low| (u128::from(high) << 64).saturating_add(u128::from(low));
        let bits = [joined(d, c), joined(b, a)];
        // 0 or 1: both numbers have their top bit.
        let spare = bits[0].leading_zeros();
        let [high, low] = shifted_up(bits, spare);
        // The bit that moves in, if one does.
        let last = (third >> 63) & u64::from(spare);
        Self {
            is_negative: self.is_negative != other.is_negative,
            exponent: self
                .exponent
                .saturating_add(other.exponent)
                .saturating_add(1)
                .saturating_sub_unsigned(spare),
            bits: [high, low.saturating_add(u128::from(last))],
        }
    }

    /// The whole number in it, rounded towards 0. Its size has to be below 2^31.
    pub(crate) fn whole(self) -> i32 {
        let places = 127_i32.saturating_sub(self.exponent).unsigned_abs();
        let size = self.high().checked_shr(places).unwrap_or(0);
        let whole = i32::try_from(size).unwrap_or(0);
        if self.is_negative {
            whole.saturating_neg()
        } else {
            whole
        }
    }

    /// The size of the number as the nearest `f64`, or the one with an even last bit if it's halfway between two. It
    /// counts as halfway if the error of `pow` leaves that open, for the reason in the header of `pow.rs`. Not finite
    /// past the largest number.
    pub(crate) fn nearest(self) -> f64 {
        /// The bits above the middle of a normal number's last place: 53, and the one that's a half.
        const DOUBLED_BITS: i32 = 54;
        /// `accurate` in `pow.rs` is off by less than 2^-240.07 of the result, which is 62,433 units of the last of
        /// 256 bits. 2^16 is the next power of two.
        const DOUBT: u128 = 1 << 16;

        if self.exponent >= 1024 {
            return f64::INFINITY;
        }
        // A subnormal number has fewer.
        let missing = (-1022_i32).saturating_sub(self.exponent).max(0);
        let Ok(kept) = u32::try_from(DOUBLED_BITS.saturating_sub(missing)) else {
            return 0.0;
        };
        let [high, low] = self.bits;
        let shift = 128_u32.saturating_sub(kept);
        let doubled = high.checked_shr(shift).unwrap_or(0);
        let below = high.checked_shl(kept).unwrap_or(0);
        // Whether what's left out is so near a whole last place, or none, that it may be either.
        let is_whole = below == 0 && low < DOUBT;
        let is_next = below == u128::MAX.checked_shl(kept).unwrap_or(0) && low > u128::MAX - DOUBT;
        let halves = doubled.saturating_add(u128::from(is_next));
        let is_odd = halves & 1 == 1;
        let last = halves >> 1;
        let rounds_up = is_odd && (!(is_whole || is_next) || last & 1 == 1);
        let rounded = low_half(last).saturating_add(u64::from(rounds_up));
        // The leading 1 of a normal number adds 1 to the field of its exponent.
        let field = self.exponent.saturating_add(1022).max(0);
        let field_bits = u64::try_from(field).unwrap_or(0) << 52;
        f64::from_bits(field_bits.saturating_add(rounded))
    }
}

/// The four 64-bit parts of `bits`, the lowest first.
fn limbs([high, low]: [u128; 2]) -> [u64; 4] {
    [low, low >> 64, high, high >> 64].map(low_half)
}

fn low_half(bits: u128) -> u64 {
    u64::try_from(bits & u128::from(u64::MAX)).unwrap_or(0)
}

/// `bits × 2^places`, without what goes past the top.
fn shifted_up([high, low]: [u128; 2], places: u32) -> [u128; 2] {
    match places {
        0 => [high, low],
        1..=127 => [
            (high << places).saturating_add(low >> 128_u32.saturating_sub(places)),
            low << places,
        ],
        _ => {
            let more = places.saturating_sub(128);
            [low.checked_shl(more).unwrap_or(0), 0]
        }
    }
}

/// `bits / 2^places`, without what goes past the bottom.
fn shifted_down([high, low]: [u128; 2], places: u32) -> [u128; 2] {
    match places {
        0 => [high, low],
        1..=127 => [
            high >> places,
            (high << 128_u32.saturating_sub(places)).saturating_add(low >> places),
        ],
        _ => {
            let more = places.saturating_sub(128);
            [0, high.checked_shr(more).unwrap_or(0)]
        }
    }
}

/// `a - b`, without a borrow past the top.
fn difference([a_high, a_low]: [u128; 2], [b_high, b_low]: [u128; 2]) -> [u128; 2] {
    let (low, borrowed) = a_low.overflowing_sub(b_low);
    let high = a_high.wrapping_sub(b_high);
    [high.wrapping_sub(u128::from(borrowed)), low]
}

#[cfg(test)]
mod tests {
    use super::{TOP, Wide256};

    const ONE: Wide256 = Wide256::plus(0, [TOP, 0]);

    fn whole(value: i32) -> Wide256 {
        Wide256::scaled(value < 0, u64::from(value.unsigned_abs()), 0)
    }

    #[test]
    fn whole_numbers_add_and_multiply() {
        let values = [0, 1, -1, 2, -2, 3, 7, -8, 1_000, -1_074, 30_001];
        for a in values {
            assert_eq!(whole(a).whole(), a, "{a}");
            let left = whole(a).add(whole(a).negated());
            assert_eq!(left.bits, [0, 0], "{a} - {a}");
            for b in values {
                assert_eq!(whole(a).add(whole(b)), whole(a.strict_add(b)), "{a} + {b}");
                let product = whole(a.strict_mul(b));
                assert_eq!(whole(a).multiply(whole(b)), product, "{a} × {b}");
            }
        }
        assert_eq!(whole(-7).times_power(-1).whole(), -3, "towards 0");
        assert_eq!(whole(7).times_power(-3).whole(), 0, "below 1");
    }

    #[test]
    fn sums_carry_through_both_halves() {
        let all = Wide256::plus(0, [u128::MAX, u128::MAX]);
        let last = Wide256::plus(255, [TOP, 0]);
        assert_eq!(all.add(last), whole(2), "2 - 2^-255, and 2^-255");
        // 2 - 2^-254, which is found with one bit more than 2 itself has.
        let below = Wide256::plus(0, [u128::MAX, u128::MAX - 1]);
        assert_eq!(whole(2).add(last.negated().times_power(1)), below);
        let low = Wide256::plus(0, [TOP, u128::MAX]);
        assert_eq!(
            low.add(last),
            Wide256::plus(0, [TOP + 1, 0]),
            "from the low half"
        );
        assert_eq!(all.add(all), all.times_power(1), "twice");
        assert_eq!(
            all.add(ONE),
            Wide256::plus(0, [(TOP | (TOP >> 1)) - 1, u128::MAX]).times_power(1)
        );
        // Too small to change the last bit.
        for places in [256, 300, 400] {
            assert_eq!(
                ONE.add(Wide256::plus(places, [TOP, 0])),
                ONE,
                "1 + 2^-{places}"
            );
        }
    }

    // What `ln` and `e^x` rely on: nothing is lost where nearly everything cancels.
    #[test]
    fn close_numbers_are_subtracted_exactly() {
        let bits = [TOP | 0x1234_5678, 0x9ABC_DEF1];
        let one_apart = Wide256::plus(0, bits).add(Wide256::minus(1, [u128::MAX, u128::MAX]));
        // In units of 2^-256: 2 × (2^255 + 0x12345678 × 2^128 + 0x9ABCDEF1) - (2^256 - 1).
        let rest = (0x1234_5678_u128 << 1, (0x9ABC_DEF1_u128 << 1) + 1);
        let zeros = rest.0.leading_zeros();
        let expected = [
            (rest.0 << zeros) | (rest.1 >> (128 - zeros)),
            rest.1 << zeros,
        ];
        assert_eq!(one_apart, Wide256::plus(zeros + 1, expected));
        let same_place = Wide256::plus(0, bits).add(Wide256::MINUS_ONE);
        assert_eq!(same_place.exponent, -99, "0x12345678 × 2^-127 and a little");
        let last = Wide256::plus(0, [TOP, 1]).add(Wide256::MINUS_ONE);
        assert_eq!(last, Wide256::plus(255, [TOP, 0]), "2^-255");
    }

    #[test]
    fn products_are_right_to_the_last_bits() {
        let odd = Wide256::minus(3, [TOP | 1, 1]);
        assert_eq!(ONE.multiply(odd), odd, "times 1 it's the same");
        assert_eq!(odd.multiply(ONE), odd);
        // (2 - 2^-255)² is 4 - 2^-253 + 2^-510.
        let all = Wide256::plus(0, [u128::MAX, u128::MAX]);
        let square = Wide256::plus(0, [u128::MAX, u128::MAX - 1]).times_power(1);
        assert_eq!(all.multiply(all), square);
        // (1 + 2^-64)², whose cross products meet in one place.
        let low = Wide256::plus(0, [TOP | (1 << 63), 0]);
        assert_eq!(low.multiply(low), Wide256::plus(0, [TOP | (1 << 64), TOP]));
    }

    #[test]
    fn the_nearest_number() {
        let nearest = |exponent: i32, bits| Wide256::plus(0, bits).times_power(exponent).nearest();
        let (half, last) = (1_u128 << 74, 1_u128 << 75);
        for (exponent, bits, number) in [
            (0, [TOP, 0], 1.0),
            (0, [TOP | last, 0], 1.0_f64.next_up()),
            (3, [TOP | (half - 1), u128::MAX - (1 << 17)], 8.0),
            (3, [TOP | half, 1 << 17], 8.0_f64.next_up()),
            // In the middle, or so near that it is: the even one.
            (0, [TOP | half, 0], 1.0),
            (0, [TOP | half, 9], 1.0),
            (0, [TOP | (half - 1), u128::MAX - 9], 1.0),
            (0, [TOP | last | half, 0], 1.0 + 2.0 * f64::EPSILON),
            (
                0,
                [TOP | last | (half - 1), u128::MAX],
                1.0 + 2.0 * f64::EPSILON,
            ),
            // The first ones that aren't so near.
            (0, [TOP | half, (1 << 16) - 1], 1.0),
            (0, [TOP | half, 1 << 16], 1.0_f64.next_up()),
            (
                0,
                [TOP | last | (half - 1), u128::MAX - (1 << 16) + 1],
                1.0 + 2.0 * f64::EPSILON,
            ),
            (
                0,
                [TOP | last | (half - 1), u128::MAX - (1 << 16)],
                1.0_f64.next_up(),
            ),
            // Nearly a whole last place.
            (0, [TOP | (last - 1), u128::MAX], 1.0_f64.next_up()),
            (0, [u128::MAX, u128::MAX], 2.0),
            // The largest numbers, and past them.
            (1023, [u128::MAX - half, 0], f64::MAX),
            (1023, [u128::MAX, 0], f64::INFINITY),
            // Subnormal numbers have fewer bits, down to one, and then none.
            (-1022, [TOP, 0], f64::MIN_POSITIVE),
            (-1023, [TOP, 0], f64::MIN_POSITIVE / 2.0),
            (-1023, [u128::MAX, 0], f64::MIN_POSITIVE),
            (-1074, [TOP, 0], 5e-324),
            (-1074, [TOP | (TOP >> 1), 0], 1e-323),
            (-1075, [TOP, 0], 0.0),
            (-1075, [TOP | 1, 0], 5e-324),
            (-1076, [u128::MAX, 0], 0.0),
            (-1200, [TOP, 0], 0.0),
        ] {
            let found = nearest(exponent, bits);
            assert_eq!(
                found.to_bits(),
                f64::to_bits(number),
                "2^{exponent} × {bits:X?}: {found:e}"
            );
        }
    }

    #[test]
    fn past_the_largest_number_it_is_infinite() {
        // The largest bits would round up to the next power of 2.
        for exponent in [1024, 1025, 5_000] {
            for bits in [[TOP, 0], [u128::MAX, u128::MAX]] {
                let found = Wide256::plus(0, bits).times_power(exponent).nearest();
                assert_eq!(
                    found.to_bits(),
                    f64::INFINITY.to_bits(),
                    "2^{exponent} and more"
                );
            }
        }
    }
}
