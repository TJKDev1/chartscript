//! A number's exact value, as the integers its bits hold.

/// The bits of an `f64` that hold its fraction, below the 11 bits of its exponent.
const FRACTION_BITS: u32 = 52;

/// The exact value of `|x|` below 2^53, as `significand / 2^places`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Binary {
    /// Below 2^53.
    pub(crate) significand: u64,
    /// The binary places after the point, at most 1,074.
    pub(crate) places: u32,
}

impl Binary {
    /// The exact value of `|x|`, or `None` if it's 2^53 or more, where every number is whole, or
    /// if `x` isn't finite.
    pub(crate) fn of(x: f64) -> Option<Self> {
        const FRACTION: u64 = (1 << FRACTION_BITS) - 1;
        const EXPONENT: u64 = 0x7FF;
        /// The exponent field of the numbers from 2^52 to 2^53, whose last bit is worth 1.
        const WHOLE: u32 = 1075;

        let bits = x.to_bits();
        let field = u32::try_from((bits >> FRACTION_BITS) & EXPONENT).ok()?;
        let fraction = bits & FRACTION;
        // Zero and the subnormals have the field 0. They have no leading 1, and the same scale as
        // the numbers with the field 1.
        let (significand, scale) = if field == 0 {
            (fraction, 1)
        } else {
            (fraction | (1 << FRACTION_BITS), field)
        };
        Some(Self {
            significand,
            places: WHOLE.checked_sub(scale)?,
        })
    }
}

/// The whole number a computed index `x[n]` or a list's place means: `n` rounded down. `None` if
/// `n` is `na`, below 0, or 2^32 or more, which is further back than any script keeps
/// (LANGUAGE.md §5).
#[must_use]
pub fn whole_index(n: f64) -> Option<u32> {
    if n < 0.0 {
        return None;
    }
    let Binary {
        significand,
        places,
    } = Binary::of(n)?;
    // A shift by 64 or more leaves nothing of the significand: `n` is below 1.
    u32::try_from(significand.checked_shr(places).unwrap_or(0)).ok()
}
