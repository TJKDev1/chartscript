//! Numbers held as the sum of two `f64`s: about 106 bits, from operations that each round once.
//!
//! `sum` and `product` take two `f64`s and are exact. `add`, `multiply`, `fused` and `multiply_add` take pairs,
//! and round.
//!
//! Ported from `src/binary64/exp/exp.c` of CORE-MATH, commit
//! 441f0ee772d5643ff21b223ebdaf320505302694.
//! Copyright (c) 2022-2026 Alexei Sibidanov <sibid@uvic.ca>.
//! `product` and `fused` are from `src/binary64/pow/pow.h` there.
//! Copyright (c) 2022-2025 CERN and Inria. Authors: Tom Hubrecht and Paul Zimmermann.
//! MIT licence, see LICENSE-CORE-MATH.

use super::fma::fma;

/// `high + low`, where `low` is what `high` lacks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DoubleDouble {
    pub(crate) high: f64,
    pub(crate) low: f64,
}

impl DoubleDouble {
    /// The number `high + low`, given as the bits of both.
    pub(crate) const fn from_bits([high, low]: [u64; 2]) -> Self {
        Self {
            high: f64::from_bits(high),
            low: f64::from_bits(low),
        }
    }

    /// `x + y` exactly, for an `x` that isn't smaller in size than `y`.
    pub(crate) const fn sum(x: f64, y: f64) -> Self {
        let high = x + y;
        Self {
            high,
            low: y - (high - x),
        }
    }

    /// `x × y` exactly, unless it's too small for that.
    pub(crate) fn product(x: f64, y: f64) -> Self {
        let high = x * y;
        Self {
            high,
            low: fma(x, y, -high),
        }
    }

    /// `self × other`, in the order of operations `pow.h` uses. [`multiply`](Self::multiply) keeps that of `exp.c`,
    /// because the exceptions of `exp` were found with it.
    pub(crate) fn fused(self, other: Self) -> Self {
        let highs = Self::product(self.high, other.high);
        let low = fma(self.low, other.high, highs.low);
        Self {
            high: highs.high,
            low: fma(self.high, other.low, low),
        }
    }

    /// The number nearest `self`, which is up to `error` off. `None` if the error leaves two possible results. The
    /// sign of `error` doesn't matter.
    pub(crate) fn rounded_if_certain(self, error: f64) -> Option<f64> {
        let lower = self.high + (self.low - error);
        let upper = self.high + (self.low + error);
        (lower.to_bits() == upper.to_bits()).then_some(lower)
    }

    /// `self + other`, for a `self` that isn't smaller in size than `other`.
    pub(crate) const fn add(self, other: Self) -> Self {
        let highs = Self::sum(self.high, other.high);
        Self {
            high: highs.high,
            low: (self.low + other.low) + highs.low,
        }
    }

    /// `self × other`
    pub(crate) fn multiply(self, other: Self) -> Self {
        let highs = Self::product(other.high, self.high);
        Self {
            high: highs.high,
            low: (other.high * self.low + other.low * self.high) + highs.low,
        }
    }

    /// `self × other + added`: algorithm 4 of C.-P. Jeannerod, M. Joldes, N. Louvet and J.-M. Muller,
    /// "Extended-Precision FMA under Parameterized DoubleDouble-Word Overlap", ARITH 2026, with the last two
    /// `fma`s as a product and a sum, as CORE-MATH has them.
    pub(crate) fn multiply_add(self, other: Self, added: Self) -> Self {
        let high = fma(self.high, other.high, added.high);
        let lost = fma(self.high, other.high, added.high - high);
        let low = self.high * other.low + (lost + added.low);
        Self {
            high,
            low: self.low * other.high + low,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DoubleDouble;

    // A quick result counts only when the whole range of its error rounds to one number.
    #[test]
    fn a_number_is_told_only_when_its_error_leaves_no_doubt() {
        // Halfway from 1 to the next number is 2^-53.
        let half = f64::EPSILON / 2.0;
        for (low, error, told) in [
            (0.0, half / 4.0, Some(1.0)),
            (half / 2.0, half / 4.0, Some(1.0)),
            (half / 2.0, half / -4.0, Some(1.0)),
            (half * 1.5, half / 4.0, Some(1.0 + f64::EPSILON)),
            (half, half / 4.0, None),
            (half / 2.0, half, None),
        ] {
            let found = DoubleDouble { high: 1.0, low };
            assert_eq!(
                found.rounded_if_certain(error),
                told,
                "1 + {low:e}, give or take {error:e}"
            );
        }
    }
}
