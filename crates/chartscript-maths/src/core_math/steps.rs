//! How `exp` and `pow` take a power of e apart.
//!
//! Ported from `src/binary64/exp/exp.c` of CORE-MATH, commit
//! 441f0ee772d5643ff21b223ebdaf320505302694.
//! Copyright (c) 2022-2026 Alexei Sibidanov <sibid@uvic.ca>.
//! MIT licence, see LICENSE-CORE-MATH.

use super::double_double::DoubleDouble;
use crate::binary::FRACTION_BITS;

/// How many whole steps of `ln 2 / 4096` are in a number `x`. So `e^x` is
/// `2^power × 2^(i/64) × 2^(j/4096) × e^rest`, where the steps are `4096 × power + 64 × i + j`, and `rest` is less
/// than one of them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Steps {
    /// The number of steps. Its size is below 2^23.
    pub(super) count: f64,
    /// The same number, in the lowest bits. The highest ones are of no use.
    bits: u64,
}

impl Steps {
    /// The whole number of steps nearest `x`, whose size is below 750.
    pub(super) fn nearest(x: f64) -> Self {
        /// `4096 / ln 2`
        const PER_ONE: f64 = f64::from_bits(0x40B7_1547_652B_82FE);
        /// 1.5 × 2^52. A sum with it is rounded to a whole number, a half to the even one, and has that
        /// number in its lowest bits.
        const TO_WHOLE: f64 = 6_755_399_441_055_744.0;

        let shifted = x * PER_ONE + TO_WHOLE;
        Self {
            count: shifted - TO_WHOLE,
            bits: shifted.to_bits(),
        }
    }

    /// `2^(i/64)`, from the table of them.
    pub(super) fn coarse(self, table: &[[u64; 2]; 64]) -> DoubleDouble {
        entry(table, self.bits >> 6)
    }

    /// `2^(j/4096)`, from the table of them.
    pub(super) fn fine(self, table: &[[u64; 2]; 64]) -> DoubleDouble {
        entry(table, self.bits)
    }

    /// `2^power × number`, for a result in the range of the normal numbers.
    pub(super) const fn times_power(self, number: f64) -> f64 {
        f64::from_bits(number.to_bits().wrapping_add(self.power_field()))
    }

    /// `power`, in the bits that hold a number's exponent.
    pub(super) const fn power_field(self) -> u64 {
        (self.bits >> 12) << FRACTION_BITS
    }
}

/// The entry of `table` at the lowest 6 bits of `index`.
fn entry(table: &[[u64; 2]; 64], index: u64) -> DoubleDouble {
    let place = usize::try_from(index & 63).unwrap_or(0);
    DoubleDouble::from_bits(table.get(place).copied().unwrap_or_default())
}
