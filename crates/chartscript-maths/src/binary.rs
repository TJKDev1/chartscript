//! A number's exact value, as the integers its bits hold.

/// The bits of an `f64` that hold its fraction, below the 11 bits of its exponent.
pub(crate) const FRACTION_BITS: u32 = 52;

/// What the exponent's bits hold for a number from 1 to 2. For one from 2 to 4 they hold 1 more, and so on.
pub(crate) const EXPONENT_OF_ONE: u16 = 1023;

/// The exact value of `|x|` below 2^53, as `significand / 2^binary_places`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Binary {
    /// Below 2^53.
    pub(crate) significand: u64,
    /// The binary places after the point, at most 1,074.
    pub(crate) binary_places: u32,
}

impl Binary {
    /// The exact value of `|x|`, or `None` if it's 2^53 or more, where every number is whole, or
    /// if `x` isn't finite.
    pub(crate) fn of(x: f64) -> Option<Self> {
        let (significand, scale) = significand_and_scale(x);
        Some(Self {
            significand,
            // Scales above `WHOLE_SCALE` are the numbers from 2^53 up, the infinities and the NaNs.
            binary_places: WHOLE_SCALE.checked_sub(scale)?,
        })
    }
}

/// The scale of the numbers from 2^52 to 2^53, whose last bit is worth 1.
pub(crate) const WHOLE_SCALE: u32 = 1075;

/// The whole number, below 2^53, that the bits of a finite `x` hold, and its scale: `|x|` is
/// `significand × 2^(scale - WHOLE_SCALE)`.
pub(crate) fn significand_and_scale(x: f64) -> (u64, u32) {
    const FRACTION: u64 = (1 << FRACTION_BITS) - 1;
    const EXPONENT: u64 = 0x7FF;

    let bits = x.to_bits();
    let field = u32::try_from((bits >> FRACTION_BITS) & EXPONENT).unwrap_or(0);
    let fraction = bits & FRACTION;
    // Zero and the subnormals have the field 0. They have no leading 1, and the same scale as the
    // numbers with the field 1.
    if field == 0 {
        (fraction, 1)
    } else {
        (fraction.saturating_add(1 << FRACTION_BITS), field)
    }
}

/// The exact value of `|x|` from 2^52 up, as a whole number below 2^53 and how often to double it. `None` for a
/// smaller `x`, or one that isn't finite.
pub(crate) fn whole_parts(x: f64) -> Option<(u64, u32)> {
    if !x.is_finite() {
        return None;
    }
    let (significand, scale) = significand_and_scale(x);
    Some((significand, scale.checked_sub(WHOLE_SCALE)?))
}

/// `significand × 2^(scale - WHOLE_SCALE)`, for a significand below 2^53 and a scale that a finite number can have.
pub(crate) fn assembled(significand: u64, scale: u32) -> f64 {
    if significand == 0 {
        return 0.0;
    }
    // Up to the 53 bits of a normal number, or as far as the least scale allows.
    let spare = significand
        .leading_zeros()
        .saturating_sub(63 - FRACTION_BITS);
    let below = scale.saturating_sub(1);
    let up = spare.min(below);
    // A leading 1 adds 1 to the field.
    let field = u64::from(below.saturating_sub(up));
    f64::from_bits((field << FRACTION_BITS).saturating_add(significand << up))
}
