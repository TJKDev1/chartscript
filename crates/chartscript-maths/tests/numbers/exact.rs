//! Exact arithmetic on fractions of big integers, to check rounded results against.

use core::cmp::Ordering;

/// A whole number of any size, 0 or more: 32-bit digits, the lowest first, with no zeros at the
/// top.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Big(Vec<u32>);

impl Big {
    fn new(value: u64) -> Self {
        let (low, high) = split(value);
        Self(vec![low, high]).trimmed()
    }

    fn trimmed(mut self) -> Self {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
        self
    }

    /// `self × factor + extra`.
    fn times_plus(&self, factor: u32, extra: u32) -> Self {
        let mut carry = extra;
        let mut digits = Vec::with_capacity(self.0.len().saturating_add(1));
        for digit in &self.0 {
            let (low, high) = split(
                u64::from(*digit)
                    .strict_mul(u64::from(factor))
                    .strict_add(u64::from(carry)),
            );
            digits.push(low);
            carry = high;
        }
        digits.push(carry);
        Self(digits).trimmed()
    }

    fn times(&self, other: &Self) -> Self {
        let mut digits = vec![0_u32; self.0.len().strict_add(other.0.len()).strict_add(1)];
        for (i, a) in self.0.iter().enumerate() {
            let mut carry = 0;
            for (j, slot) in digits[i..].iter_mut().enumerate() {
                let b = other.0.get(j).copied().unwrap_or(0);
                let sum = u64::from(*a)
                    .strict_mul(u64::from(b))
                    .strict_add(u64::from(*slot))
                    .strict_add(u64::from(carry));
                (*slot, carry) = split(sum);
            }
        }
        Self(digits).trimmed()
    }

    fn plus(&self, other: &Self) -> Self {
        let mut carry = 0;
        let digits = (0..=self.0.len().max(other.0.len()))
            .map(|i| {
                let a = self.0.get(i).copied().unwrap_or(0);
                let b = other.0.get(i).copied().unwrap_or(0);
                let sum = u64::from(a)
                    .strict_add(u64::from(b))
                    .strict_add(u64::from(carry));
                let (low, high) = split(sum);
                carry = high;
                low
            })
            .collect();
        Self(digits).trimmed()
    }

    /// `self - other`, which isn't below 0.
    fn minus(&self, other: &Self) -> Self {
        let mut borrow = false;
        let digits = self
            .0
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let b = other.0.get(i).copied().unwrap_or(0);
                let (partial, first) = a.overflowing_sub(b);
                let (digit, second) = partial.overflowing_sub(u32::from(borrow));
                borrow = first || second;
                digit
            })
            .collect();
        assert!(!borrow, "the difference isn't below 0");
        Self(digits).trimmed()
    }

    /// `2^exponent`.
    fn power_of_two(exponent: u32) -> Self {
        let zeros = usize::try_from(exponent.strict_div(32)).unwrap();
        let mut digits = vec![0; zeros];
        digits.push(1 << exponent.strict_rem(32));
        Self(digits)
    }

    /// `5^exponent`.
    fn power_of_five(exponent: u32) -> Self {
        /// The largest power of 5 in a `u32` is this one's.
        const STEP: u32 = 13;
        let steps = (0..exponent.strict_div(STEP)).fold(Self::new(1), |power, _| {
            power.times_plus(5_u32.strict_pow(STEP), 0)
        });
        steps.times_plus(5_u32.strict_pow(exponent.strict_rem(STEP)), 0)
    }

    /// The decimal digits, with no zeros in front, so none for 0.
    fn decimal(&self) -> String {
        const CHUNK: u64 = 1_000_000_000;
        let mut rest = self.clone();
        let mut chunks = Vec::new();
        while !rest.0.is_empty() {
            let mut remainder = 0;
            for digit in rest.0.iter_mut().rev() {
                let value = (remainder << 32) | u64::from(*digit);
                *digit = u32::try_from(value.strict_div(CHUNK)).unwrap();
                remainder = value.strict_rem(CHUNK);
            }
            rest = rest.trimmed();
            chunks.push(format!("{remainder:09}"));
        }
        chunks.reverse();
        chunks.concat().trim_start_matches('0').to_owned()
    }
}

impl Ord for Big {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .len()
            .cmp(&other.0.len())
            .then_with(|| self.0.iter().rev().cmp(other.0.iter().rev()))
    }
}

impl PartialOrd for Big {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The low and the high half of `value`.
fn split(value: u64) -> (u32, u32) {
    let low = u32::try_from(value & u64::from(u32::MAX)).unwrap();
    let high = u32::try_from(value >> 32).unwrap();
    (low, high)
}

/// The integer and the power of two that `|x|` is the product of, for a finite `x`.
pub(crate) fn parts(x: f64) -> (u64, i32) {
    assert!(x.is_finite(), "{x} has an exact value");
    let bits = x.abs().to_bits();
    let field = i32::try_from(bits >> 52).unwrap();
    let fraction = bits & 0x000F_FFFF_FFFF_FFFF;
    if field == 0 {
        (fraction, -1074)
    } else {
        (fraction | 0x0010_0000_0000_0000, field.strict_sub(1075))
    }
}

/// An exact fraction.
#[derive(Clone, Debug)]
pub(crate) struct Exact {
    negative: bool,
    top: Big,
    bottom: Big,
}

impl Exact {
    /// The exact value of `x`, which is finite.
    pub(crate) fn of(x: f64) -> Self {
        let (significand, exponent) = parts(x);
        Self {
            negative: x < 0.0,
            ..Self::scaled(
                Big::new(significand),
                exponent,
                &Big::power_of_two(exponent.unsigned_abs()),
            )
        }
    }

    pub(crate) fn whole(value: u32) -> Self {
        Self::scaled(Big::new(u64::from(value)), 0, &Big::new(1))
    }

    /// `digits × 10^exponent`.
    pub(crate) fn decimal(digits: &str, exponent: i32) -> Self {
        let value = digits.chars().fold(Big::new(0), |value, digit| {
            value.times_plus(10, digit.to_digit(10).unwrap())
        });
        let places = exponent.unsigned_abs();
        let power = Big::power_of_five(places).times(&Big::power_of_two(places));
        Self::scaled(value, exponent, &power)
    }

    /// `value × power`, or `value / power` for an `exponent` below 0.
    fn scaled(value: Big, exponent: i32, power: &Big) -> Self {
        let (top, bottom) = if exponent < 0 {
            (value, power.clone())
        } else {
            (value.times(power), Big::new(1))
        };
        Self {
            negative: false,
            top,
            bottom,
        }
    }

    pub(crate) fn negated(self) -> Self {
        Self {
            negative: !self.negative,
            ..self
        }
    }

    pub(crate) fn abs(self) -> Self {
        Self {
            negative: false,
            ..self
        }
    }

    pub(crate) fn plus(&self, other: &Self) -> Self {
        let a = self.top.times(&other.bottom);
        let b = other.top.times(&self.bottom);
        let bottom = self.bottom.times(&other.bottom);
        let (negative, top) = if self.negative == other.negative {
            (self.negative, a.plus(&b))
        } else if a >= b {
            (self.negative, a.minus(&b))
        } else {
            (other.negative, b.minus(&a))
        };
        Self {
            negative,
            top,
            bottom,
        }
    }

    pub(crate) fn minus(&self, other: &Self) -> Self {
        self.plus(&other.clone().negated())
    }

    pub(crate) fn times(&self, other: &Self) -> Self {
        Self {
            negative: self.negative != other.negative,
            top: self.top.times(&other.top),
            bottom: self.bottom.times(&other.bottom),
        }
    }

    /// `self / other`, where `other` isn't 0.
    pub(crate) fn over(&self, other: &Self) -> Self {
        assert!(!other.is_zero(), "a fraction isn't divided by 0");
        Self {
            negative: self.negative != other.negative,
            top: self.top.times(&other.bottom),
            bottom: self.bottom.times(&other.top),
        }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.top.0.is_empty()
    }

    pub(crate) fn compare(&self, other: &Self) -> Ordering {
        let sizes = || {
            let a = self.top.times(&other.bottom);
            a.cmp(&other.top.times(&self.bottom))
        };
        let below_zero = |value: &Self| value.negative && !value.is_zero();
        match (below_zero(self), below_zero(other)) {
            (false, false) => sizes(),
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (true, true) => sizes().reverse(),
        }
    }
}

/// The midpoints between `|x|` and the numbers just below and above it. For 0 the lower one is
/// negative, so every size is above it. The number above the largest counts as 2^1024.
pub(crate) fn midpoints_around(x: f64) -> (Exact, Exact) {
    let size = Exact::of(x).abs();
    let half = Exact::of(0.5);
    let above = if x.abs().to_bits() == f64::MAX.to_bits() {
        Exact::scaled(Big::power_of_two(1024), 0, &Big::new(1))
    } else {
        Exact::of(x.abs().next_up())
    };
    let below = Exact::of(x.abs().next_down());
    (
        size.plus(&below).times(&half),
        size.plus(&above).times(&half),
    )
}

/// Whether `result` is `exact` rounded once: the nearest number, with ties to even, or `na` when
/// that's past the largest number.
pub(crate) fn is_nearest(exact: &Exact, result: f64) -> bool {
    let size = exact.clone().abs();
    if result.is_nan() {
        return size.compare(&midpoints_around(f64::MAX).1) != Ordering::Less;
    }
    let same_sign = result == 0.0 || exact.is_zero() || (result < 0.0) == exact.negative;
    let (low, high) = midpoints_around(result);
    let even = result.to_bits() & 1 == 0;
    let within = |order: Ordering, side: Ordering| order == side || (order.is_eq() && even);
    same_sign
        && within(size.compare(&low), Ordering::Greater)
        && within(size.compare(&high), Ordering::Less)
}

/// Every decimal digit of `|x|`: the ones before the point, at least one, and the ones after it.
pub(crate) fn digits_of(x: f64) -> (String, String) {
    let (significand, exponent) = parts(x);
    digits_of_binary(significand, exponent)
}

/// Every decimal digit of the midpoint between `|x|` and the number above it, as [`digits_of`]
/// gives them.
pub(crate) fn digits_of_midpoint_above(x: f64) -> (String, String) {
    let (significand, exponent) = parts(x);
    digits_of_binary(
        significand.strict_mul(2).strict_add(1),
        exponent.strict_sub(1),
    )
}

/// Every decimal digit of `significand × 2^exponent`.
fn digits_of_binary(significand: u64, exponent: i32) -> (String, String) {
    let value = Big::new(significand);
    let places = exponent.unsigned_abs();
    if exponent >= 0 {
        let whole = value.times(&Big::power_of_two(places)).decimal();
        return (whole, String::new());
    }
    // `s / 2^p` is `s × 5^p / 10^p`, so its digits are those of `s × 5^p` with `p` places.
    let digits = value.times(&Big::power_of_five(places)).decimal();
    let places_width = usize::try_from(places).unwrap();
    let padded = format!("{digits:0>width$}", width = places_width.strict_add(1));
    let (whole, fraction) = padded.split_at(padded.len().strict_sub(places_width));
    (whole.to_owned(), fraction.to_owned())
}
