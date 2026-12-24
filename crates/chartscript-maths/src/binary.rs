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
        const FRACTION: u64 = (1 << FRACTION_BITS) - 1;
        const EXPONENT: u64 = 0x7FF;
        /// The exponent field of the numbers from 2^52 to 2^53, whose last bit is worth 1.
        const WHOLE_FIELD: u32 = 1075;

        let bits = x.to_bits();
        let field = u32::try_from((bits >> FRACTION_BITS) & EXPONENT).ok()?;
        let fraction = bits & FRACTION;
        // Zero and the subnormals have the field 0. They have no leading 1, and the same scale as
        // the numbers with the field 1.
        let (significand, scale) = if field == 0 {
            (fraction, 1)
        } else {
            (fraction.saturating_add(1 << FRACTION_BITS), field)
        };
        Some(Self {
            significand,
            // Fields above `WHOLE_FIELD` are the numbers from 2^53 up, the infinities and the NaNs.
            binary_places: WHOLE_FIELD.checked_sub(scale)?,
        })
    }
}
