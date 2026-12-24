//! A number's exact value, as the integers its bits hold.

/// The bits of an `f64` that hold its fraction, below the 11 bits of its exponent.
const FRACTION_BITS: u32 = 52;

/// The scale of the numbers from 2^52 to 2^53, whose last bit is worth 1.
const WHOLE_SCALE: u32 = 1075;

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
        let (significand, scale) = parts(x)?;
        Some(Self {
            significand,
            // Scales above `WHOLE_SCALE` are the numbers from 2^53 up, the infinities and the NaNs.
            binary_places: WHOLE_SCALE.checked_sub(scale)?,
        })
    }
}

/// The exact value of `|x|` from 2^52 up, as a whole number below 2^53 and how often to double it. `None` for a
/// smaller `x`, or one that isn't finite.
pub(crate) fn whole_parts(x: f64) -> Option<(u64, u32)> {
    let (significand, scale) = parts(x).filter(|_| x.is_finite())?;
    Some((significand, scale.checked_sub(WHOLE_SCALE)?))
}

/// `|x|` as `significand × 2^(scale - WHOLE_SCALE)`, with a significand below 2^53, for a finite `x`.
fn parts(x: f64) -> Option<(u64, u32)> {
    const FRACTION: u64 = (1 << FRACTION_BITS) - 1;
    const EXPONENT: u64 = 0x7FF;

    let bits = x.to_bits();
    let field = u32::try_from((bits >> FRACTION_BITS) & EXPONENT).ok()?;
    let fraction = bits & FRACTION;
    // Zero and the subnormals have the field 0. They have no leading 1, and the same scale as
    // the numbers with the field 1.
    Some(if field == 0 {
        (fraction, 1)
    } else {
        (fraction.saturating_add(1 << FRACTION_BITS), field)
    })
}
