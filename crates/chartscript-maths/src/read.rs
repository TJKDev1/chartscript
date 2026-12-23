//! Reading `NUMBER` and `PERCENT` literals (GRAMMAR.md §2).

use alloc::string::String;
use core::error::Error;
use core::fmt::{self, Write as _};

/// Why [`read_literal`] can't read a text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LiteralError {
    /// It isn't written as a `NUMBER` or a `PERCENT`.
    Malformed,
    /// Its value rounds past the largest number.
    TooLarge,
}

impl fmt::Display for LiteralError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "this isn't a number",
            Self::TooLarge => "this number is too large; the largest is about 1.8e308",
        })
    }
}

impl Error for LiteralError {}

/// The value of a `NUMBER` such as `10_000` or `1.5e3`, or of a `PERCENT` such as `25%`: the
/// number nearest it, or nearest a hundredth of it for a `PERCENT`, rounded once with ties to
/// even. For a `RISK` such as `3R`, pass the number before the `R`.
///
/// # Errors
///
/// [`LiteralError::Malformed`] if `text` isn't exactly one such token, and
/// [`LiteralError::TooLarge`] if its value rounds past the largest number.
pub fn read_literal(text: &str) -> Result<f64, LiteralError> {
    let (number, percent_shift) = text
        .strip_suffix('%')
        .map_or((text, 0), |number| (number, 2));
    let (mantissa, exponent) = match number.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, read_exponent(exponent)?),
        None => (number, 0),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, checked_digits(fraction)?),
        None => (mantissa, ""),
    };
    let decimal_exponent = exponent.saturating_sub(percent_shift);
    let value = nearest(checked_digits(whole)?, fraction, decimal_exponent)
        .ok_or(LiteralError::Malformed)?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(LiteralError::TooLarge)
    }
}

/// `run` if it's a `digits` of GRAMMAR.md §2: digits, with single `_`s between them.
fn checked_digits(run: &str) -> Result<&str, LiteralError> {
    let valid = run
        .split('_')
        .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    valid.then_some(run).ok_or(LiteralError::Malformed)
}

/// The value of an exponent's sign and digits, saturated at the ends of an `i64`. No text is long
/// enough for its digits to make up for an exponent that large.
fn read_exponent(text: &str) -> Result<i64, LiteralError> {
    let (negative, run) = match text.strip_prefix('-') {
        Some(run) => (true, run),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let magnitude = checked_digits(run)?
        .chars()
        .filter_map(|digit| digit.to_digit(10))
        .fold(0_i64, |value, digit| {
            value.saturating_mul(10).saturating_add(i64::from(digit))
        });
    Ok(if negative {
        magnitude.saturating_neg()
    } else {
        magnitude
    })
}

/// The `f64` nearest `whole.fraction × 10^exponent`, which is infinite past the largest number.
///
/// `core` reads decimals correctly rounded, except that it stops reading an exponent once it
/// passes 65,536, and a long run of zeros can bring such a number back into range. So `core` gets
/// the digits from the first that isn't zero, as `0.digits`, whose exponent is then the size of
/// the number.
///
/// `None` never happens for checked digits; it's here because library code can't panic.
fn nearest(whole: &str, fraction: &str, exponent: i64) -> Option<f64> {
    /// Past the largest number, and as a negative exponent below the smallest, both by far.
    const FAR: i64 = 1_000;

    let is_digit = |character: &char| *character != '_';
    let all_digits = whole.chars().chain(fraction.chars()).filter(is_digit);
    let whole_digits = whole.chars().filter(is_digit).count();
    let zeros = all_digits.clone().take_while(|digit| *digit == '0').count();
    let leading_exponent = exponent
        .saturating_add(i64::try_from(whole_digits).ok()?)
        .saturating_sub(i64::try_from(zeros).ok()?);

    let mut decimal = String::with_capacity(whole.len().saturating_add(fraction.len()));
    decimal.push_str("0.");
    decimal.extend(all_digits.skip(zeros));
    write!(decimal, "e{}", leading_exponent.clamp(-FAR, FAR)).ok()?;
    decimal.parse().ok()
}
