//! The values a user gives a script's inputs (LANGUAGE.md §6, BUILTINS.md §2).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_check::builtins::ValueType;
use chartscript_maths::{MAX_PLACES, Shortest, equal, multiply, read_literal, round};

use crate::error::{CompileError, CompileErrorKind, SettingError};
use crate::ir::{Input, InputKind};
use crate::program::BarField;

/// The value of each input that doesn't have its default, by the input's name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    values: BTreeMap<String, InputValue>,
}

/// An input's value.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum InputValue {
    /// Of a number, a fraction (`25%` is 0.25) or a multiple of the stop (`3R` is 3).
    Number(f64),
    /// Of a bool.
    Bool(bool),
    /// Of a side.
    Side(Side),
    /// Of an input whose default is a bar field, such as `close`.
    Column(BarField),
}

/// What an input takes, for a setting of another type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InputType {
    /// A number.
    Number,
    /// A fraction.
    Fraction,
    /// A multiple of the stop.
    Risk,
    /// A bool.
    Bool,
    /// A side.
    Side,
    /// A price of the bar, or its volume.
    Column,
}

/// The side of a position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Side {
    /// No position.
    Flat,
    /// A position that gains when the price goes up.
    Long,
    /// One that gains when it goes down.
    Short,
}

impl Side {
    /// The word it is (ADR 0014, "Values").
    pub(crate) const fn word(self) -> u32 {
        match self {
            Self::Flat => 0,
            Self::Long => 1,
            Self::Short => 2,
        }
    }

    /// The side the word `word` is.
    pub(crate) const fn of_word(word: u32) -> Self {
        match word {
            1 => Self::Long,
            2 => Self::Short,
            _ => Self::Flat,
        }
    }
}

impl Settings {
    /// Every input at its default.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Gives the input named `name` the value `value`. [`compile`](crate::compile) checks that it
    /// suits the input, and ignores a name the script has no input for, such as one an edit removed.
    pub fn set(&mut self, name: impl Into<String>, value: InputValue) {
        self.values.insert(name.into(), value);
    }

    /// The value of each of `inputs`, in order, or `None` for one the compiler can't translate
    /// yet.
    pub(crate) fn values_of(
        &self,
        inputs: &[Input],
    ) -> Result<Vec<Option<InputValue>>, CompileError> {
        inputs.iter().map(|input| self.value_of(input)).collect()
    }

    fn value_of(&self, input: &Input) -> Result<Option<InputValue>, CompileError> {
        let default = match input.kind {
            InputKind::Number { default, .. } => InputValue::Number(default),
            InputKind::Bool { default } => InputValue::Bool(default),
            InputKind::Side { default } => InputValue::Side(Side::of_word(default)),
            InputKind::Column { default } => InputValue::Column(default),
            InputKind::Missing(_) => return Ok(None),
        };
        let Some(value) = self.values.get(&input.name) else {
            return Ok(Some(default));
        };
        match refusal(*value, &input.kind) {
            None => Ok(Some(*value)),
            Some(error) => Err(CompileError::new(
                input.at,
                CompileErrorKind::Setting(error),
            )),
        }
    }
}

/// Why an input of `kind` doesn't take `value`, if it doesn't.
fn refusal(value: InputValue, kind: &InputKind) -> Option<SettingError> {
    let takes = match kind {
        InputKind::Number { ty, .. } if *ty == ValueType::Fraction => InputType::Fraction,
        InputKind::Number { ty, .. } if *ty == ValueType::Risk => InputType::Risk,
        InputKind::Number { .. } => InputType::Number,
        InputKind::Bool { .. } => InputType::Bool,
        InputKind::Side { .. } => InputType::Side,
        InputKind::Column { .. } => InputType::Column,
        InputKind::Missing(_) => return None,
    };
    let suits = match value {
        InputValue::Number(_) => matches!(kind, InputKind::Number { .. }),
        InputValue::Bool(_) => matches!(kind, InputKind::Bool { .. }),
        InputValue::Side(_) => matches!(kind, InputKind::Side { .. }),
        InputValue::Column(field) => matches!(kind, InputKind::Column { .. }) && field.is_column(),
    };
    if !suits {
        return Some(SettingError::WrongType {
            given: value,
            takes,
        });
    }
    let (
        InputValue::Number(number),
        InputKind::Number {
            ty, range, choices, ..
        },
    ) = (value, kind)
    else {
        return None;
    };
    if !number.is_finite() {
        return Some(SettingError::NotFinite);
    }
    if let Some((from, to)) = range.filter(|(from, to)| number < *from || number > *to) {
        return Some(SettingError::OutOfRange {
            value: shown(number, *ty),
            from: shown(from, *ty),
            to: shown(to, *ty),
        });
    }
    let listed = choices.is_empty() || choices.iter().any(|choice| equal(*choice, number));
    (!listed).then(|| SettingError::NotAChoice {
        value: shown(number, *ty),
    })
}

/// A setting of type `ty` as the checker's messages write one: `20,000`, `50%` or `3R`.
fn shown(number: f64, ty: ValueType) -> String {
    if ty == ValueType::Fraction {
        return percent(number).unwrap_or_else(|| grouped(number));
    }
    let unit = if ty == ValueType::Risk { "R" } else { "" };
    format!("{}{unit}", grouped(number))
}

/// The percentage with the fewest decimals that a script reads as `fraction`: `7%` for 0.07, though
/// `0.07 * 100` is a little more than 7. `None` if there's none, for a fraction too large or too
/// small to write as one.
fn percent(fraction: f64) -> Option<String> {
    let hundredths = multiply(fraction.abs(), 100.0);
    (0..=MAX_PLACES).find_map(|places| {
        let rounded = round(hundredths, f64::from(places));
        let literal = format!("{}%", Shortest::new(rounded));
        let is_it = read_literal(&literal).is_ok_and(|read| equal(read, fraction.abs()));
        let sign = if fraction < 0.0 { "-" } else { "" };
        is_it.then(|| format!("{sign}{}%", grouped(rounded)))
    })
}

/// `number` with a comma between each group of three digits before its point: `20,000.5`.
fn grouped(number: f64) -> String {
    let text = format!("{}", Shortest::new(number));
    if text.contains('e') {
        return text;
    }
    let (sign, size) = text
        .strip_prefix('-')
        .map_or(("", text.as_str()), |size| ("-", size));
    let (whole, fraction) = size
        .split_once('.')
        .map_or((size, None), |(whole, fraction)| (whole, Some(fraction)));
    let mut out = String::from(sign);
    for (index, digit) in whole.chars().enumerate() {
        let left = whole.len().saturating_sub(index);
        if index > 0 && left.is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    if let Some(digits) = fraction {
        out.push('.');
        out.push_str(digits);
    }
    out
}

#[cfg(test)]
mod tests {
    use chartscript_check::builtins::ValueType;

    use super::shown;

    // BUILTINS.md §2: a message writes a number as the checker's do, and a fraction with `%`.
    #[test]
    fn settings_read_as_the_script_writes_them() {
        for (number, ty, expected) in [
            (300.0, ValueType::Number, "300"),
            (20_000.0, ValueType::Number, "20,000"),
            (-1_234_567.5, ValueType::Number, "-1,234,567.5"),
            (0.5, ValueType::Number, "0.5"),
            (1e30, ValueType::Number, "1e+30"),
            (0.07, ValueType::Fraction, "7%"),
            (0.005, ValueType::Fraction, "0.5%"),
            (15.0, ValueType::Fraction, "1,500%"),
            (3.0, ValueType::Risk, "3R"),
            (-0.07, ValueType::Fraction, "-7%"),
            (0.0, ValueType::Fraction, "0%"),
            // Just past 50%, so it doesn't read as the 50% it's refused for.
            (0.5_f64.next_up(), ValueType::Fraction, "50.00000000000001%"),
            (1.5e308, ValueType::Fraction, "1.5e+308"),
        ] {
            assert_eq!(shown(number, ty), expected, "{number} as {ty:?}");
        }
    }
}
