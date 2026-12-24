//! Numbers as text: `{x}` and `{x:n}` (ADR 0013, "Literals and printing").

use core::fmt::{self, Write as _};

use crate::arithmetic::equal;
use crate::buffer::Buffer;
use crate::round::{MAX_PLACES, scaled_to_places};
use crate::whole::Whole;

/// `{x}`: the shortest decimal that reads back as the same number, in the format of ECMAScript's
/// `Number::toString`. Plain digits from 10^-6 up to 10^21, and an exponent such as `1e-7` or
/// `1e+21` outside that. `na` prints as `na`, and `-0` as `0`.
///
/// A formatter's width and precision don't change it.
#[derive(Clone, Copy, Debug)]
pub struct Shortest(f64);

impl Shortest {
    /// The number `x`, to print.
    #[must_use]
    pub const fn new(x: f64) -> Self {
        Self(x)
    }
}

impl fmt::Display for Shortest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.0.is_finite() {
            return f.write_str("na");
        }
        if self.0 < 0.0 {
            f.write_str("-")?;
        }
        let scientific = shortest_scientific(self.0.abs())?;
        let (mantissa, exponent_text) = scientific.text().split_once('e').ok_or(fmt::Error)?;
        let exponent: i16 = exponent_text.parse().map_err(|_cause| fmt::Error)?;
        let (first, rest) = mantissa.split_once('.').unwrap_or((mantissa, ""));

        match exponent {
            0..=20 => {
                let whole = usize::from(exponent.unsigned_abs());
                f.write_str(first)?;
                match rest.split_at_checked(whole) {
                    Some((whole_digits, "")) => f.write_str(whole_digits),
                    Some((whole_digits, fraction)) => write!(f, "{whole_digits}.{fraction}"),
                    None => write!(f, "{rest:0<whole$}"),
                }
            }
            -6..=-1 => {
                let places = usize::from(exponent.unsigned_abs());
                write!(f, "0.{first:0>places$}{rest}")
            }
            _ => write!(f, "{mantissa}e{exponent:+}"),
        }
    }
}

/// A number in scientific form, such as `1.25e-7`: at most 17 digits, a point, and an exponent as
/// long as `e-308`.
type Scientific = Buffer<23>;

/// The shortest decimal that reads back as `size`, which is finite and not below 0. Of several
/// with as many digits it's the one nearest `size`, and of two as near, the even one, as
/// ECMAScript recommends.
fn shortest_scientific(size: f64) -> Result<Scientific, fmt::Error> {
    let mut shortest = Scientific::new();
    write!(shortest, "{size:e}")?;
    // `core` finds the fewest digits, but of two as near it takes the larger: 2^-25 would end in
    // 3, not 2. Asked for that many digits, it gives the nearest decimal and takes the even one of
    // two. That's the answer unless it reads back as another number, which can happen at a power
    // of two, where the numbers below are closer together than those above. Then `shortest` is the
    // nearest one that does read back.
    let decimals = shortest
        .text()
        .split_once('e')
        .and_then(|(mantissa, _)| mantissa.split_once('.'))
        .map_or(0, |(_, fraction)| fraction.len());
    let mut nearest = Scientific::new();
    write!(nearest, "{size:.decimals$e}")?;
    let reads_back = nearest
        .text()
        .parse()
        .is_ok_and(|value: f64| equal(value, size));
    Ok(if reads_back { nearest } else { shortest })
}

/// `{x:n}`: the decimal with `n` places nearest the exact value of `x`, halves away from zero, in
/// plain digits. A result of zero has no sign, and `na` prints as `na`.
///
/// A formatter's width and precision don't change it.
#[derive(Clone, Copy, Debug)]
pub struct Fixed {
    x: f64,
    places: u8,
}

impl Fixed {
    /// The number `x`, to print with `places` decimals, or `None` if that's more than
    /// [`MAX_PLACES`].
    #[must_use]
    pub const fn new(x: f64, places: u8) -> Option<Self> {
        if places > MAX_PLACES {
            return None;
        }
        Some(Self { x, places })
    }
}

impl fmt::Display for Fixed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.x.is_finite() {
            return f.write_str("na");
        }
        let places = usize::from(self.places);
        let Some(scaled) = scaled_to_places(self.x, self.places) else {
            // Whole already, so there's nothing to round.
            let sign = if self.x.is_sign_negative() { "-" } else { "" };
            write!(f, "{sign}{}", Whole::of(self.x).ok_or(fmt::Error)?)?;
            return match places {
                0 => Ok(()),
                _ => write!(f, ".{:0<places$}", ""),
            };
        };
        if self.x.is_sign_negative() && scaled > 0 {
            f.write_str("-")?;
        }
        let one = 10_u128
            .checked_pow(u32::from(self.places))
            .ok_or(fmt::Error)?;
        let whole = scaled.checked_div(one).ok_or(fmt::Error)?;
        write!(f, "{whole}")?;
        if places == 0 {
            return Ok(());
        }
        let fraction = scaled.checked_rem(one).ok_or(fmt::Error)?;
        write!(f, ".{fraction:0places$}")
    }
}
