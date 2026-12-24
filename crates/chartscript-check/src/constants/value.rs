//! What a constant argument or index takes, and the check of one value against it. The constants
//! pass checks what it can work out with the inputs' defaults, and the compiler checks the rest,
//! which depends on the settings or on a function's parameters (ADR 0014), by the same functions.

use alloc::string::String;

use super::InputLimits;
use super::fold::{ROUNDING, is_nearly_whole, is_whole};
use crate::builtins::{Builtin, Constancy, Param, ValueType};
use crate::errors::{
    Bound, ConstantError, HistoryError, Passed, ValueFrom, shown_number, shown_percent,
};

/// The values a constant argument or an index takes, if they have a range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Range {
    /// The whole numbers a length, an offset, an index or a place takes.
    Whole(InputLimits),
    /// A share, from 0% to 100%.
    Share,
}

impl Range {
    /// The least it takes, if there is one.
    pub(crate) fn least(self) -> Option<Bound> {
        match self {
            Self::Whole(limits) => limits.from.map(Bound::Count),
            Self::Share => Some(Bound::Percent(0)),
        }
    }

    /// The most it takes, if there is one.
    pub(crate) fn most(self) -> Option<Bound> {
        match self {
            Self::Whole(limits) => limits.to.map(Bound::Count),
            Self::Share => Some(Bound::Percent(100)),
        }
    }

    /// The type of the values in it.
    pub(super) const fn value_type(self) -> ValueType {
        match self {
            Self::Whole(_) => ValueType::Number,
            Self::Share => ValueType::Fraction,
        }
    }

    /// Whether `value` has to be a whole number and isn't.
    pub(super) fn misses_whole(self, value: f64) -> bool {
        matches!(self, Self::Whole(_)) && !is_whole(value)
    }

    /// The values that both ranges take. Two of different types have none in common, and an input
    /// has one type, so then this is the first.
    pub(super) fn and(self, other: Self) -> Self {
        let (Self::Whole(a), Self::Whole(b)) = (self, other) else {
            return self;
        };
        Self::Whole(InputLimits {
            from: a.from.max(b.from),
            to: match (a.to, b.to) {
                (Some(x), Some(y)) => Some(x.min(y)),
                (x, y) => x.or(y),
            },
        })
    }

    /// `value` as a message writes it: `20,000`, or `150%` for a share.
    pub(super) fn shown(self, value: f64) -> String {
        match self {
            Self::Whole(_) => shown_number(value),
            Self::Share => shown_percent(value),
        }
    }

    /// How far `value` is below the least or past the most, if it's outside.
    fn distance_outside(self, value: f64) -> Option<f64> {
        let below = self.least().map(|least| least.value() - value);
        let past = self.most().map(|most| value - most.value());
        [below, past]
            .into_iter()
            .flatten()
            .find(|distance| *distance > 0.0)
    }
}

/// The error in `value`, passed to `builtin`'s constant parameter `param`, if it has one: a length
/// out of its range or not whole, a share outside 0% to 100%, `na` where that's no value
/// (BUILTINS.md §2 and §12). A parameter whose value may vary, or that takes a literal or an input
/// alone, takes any value.
///
/// A share's `value` is a fraction, so 1 is 100%. A value that isn't finite counts as `na`
/// (ADR 0013).
///
/// `from` says what the value was worked out from, for the message. `through` is the function's
/// parameter the value is passed to, if the function passes it on unchanged, as `f(0)` does for
/// `fn f(n) = sma(close, n)`. It's `None` where the function works the argument out from the
/// parameter, as in `sma(close, n * 2)`, because `value` isn't what the call passes there.
///
/// The [`CheckError`](crate::CheckError) goes on the value in the call of the function with
/// `through`, the `0` of `f(0)`, and on the built-in's argument without it.
///
/// [`check_constants`](crate::check_constants) checks what it can work out with the inputs'
/// defaults. The compiler checks each value that depends on the settings or on a function's
/// parameters with this function, so both refuse the same values in the same words.
#[must_use]
pub fn check_argument_value(
    builtin: &'static Builtin,
    param: &'static Param,
    value: f64,
    from: ValueFrom,
    through: Option<Passed>,
) -> Option<ConstantError> {
    let out_of_range = |shown_value| ConstantError::OutOfRange {
        builtin,
        param,
        value: shown_value,
        from,
        through,
    };
    let not_whole = |shown_value| ConstantError::NotWholeNumber {
        builtin,
        param,
        value: shown_value,
        from,
        through,
    };
    if !value.is_finite() {
        let na = Some(String::from("na"));
        return match param.constancy {
            // A length's `na` counts no bars, so it's out of its range.
            Constancy::Length { .. } => Some(out_of_range(na)),
            Constancy::Offset => Some(not_whole(na)),
            Constancy::Constant | Constancy::Share => Some(ConstantError::IsNa {
                builtin,
                param,
                from,
                through,
            }),
            // A place's `na` gives the type's empty value (BUILTINS.md §12), and an opacity's draws
            // nothing (§13).
            Constancy::Place
            | Constancy::Opacity
            | Constancy::Varies
            | Constancy::LiteralOrInput
            | Constancy::Title => None,
        };
    }
    let range = param.constancy.range()?;
    if let Some(distance) = range.distance_outside(value) {
        return Some(out_of_range(
            (distance >= ROUNDING).then(|| range.shown(value)),
        ));
    }
    range
        .misses_whole(value)
        .then(|| not_whole((!is_nearly_whole(value)).then(|| range.shown(value))))
}

/// The error in the constant index `value` of a read of history, `n` in `x[n]`, if it has one:
/// it's a whole number, 0 or more, and not `na` (LANGUAGE.md §3). A value that isn't finite counts
/// as `na` (ADR 0013). The [`CheckError`](crate::CheckError) goes on the index between the brackets,
/// which its message quotes.
///
/// The compiler checks an index that depends on the settings or on a function's parameters with
/// it, as [`check_argument_value`] does an argument.
#[must_use]
pub fn check_index_value(value: f64) -> Option<HistoryError> {
    if !value.is_finite() {
        Some(HistoryError::NaIndex)
    } else if value < 0.0 {
        Some(HistoryError::NegativeIndex)
    } else if !is_whole(value) {
        Some(HistoryError::FractionalIndex)
    } else {
        None
    }
}
