//! The values a user gives a script's inputs (LANGUAGE.md §6, BUILTINS.md §2).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_check::DeclarationId;
use chartscript_maths::{Shortest, equal, multiply, round};

use crate::error::{CompileError, CompileErrorKind, SettingError};
use crate::ir::{Input, InputKind, Unit};
use crate::program::BarField;

/// The value of each input that doesn't have its default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    values: BTreeMap<DeclarationId, InputValue>,
}

/// An input's value.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum InputValue {
    /// Of a number, a fraction (`25%` is 0.25) or a multiple of the stop (`3R` is 3).
    Number(f64),
    /// Of a bool.
    Bool(bool),
    /// Of an input whose default is a bar field, such as `close`.
    Column(BarField),
}

impl Settings {
    /// Every input at its default.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Gives the input `id` the value `value`. [`compile`](crate::compile) checks that it suits the
    /// input, and ignores an `id` that isn't an input of the script.
    pub fn set(&mut self, id: DeclarationId, value: InputValue) {
        self.values.insert(id, value);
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
            InputKind::Column { default } => InputValue::Column(default),
            InputKind::Missing => return Ok(None),
        };
        let Some(value) = self.values.get(&input.id) else {
            return Ok(Some(default));
        };
        match refusal(*value, &input.kind) {
            None => Ok(Some(*value)),
            Some(error) => Err(CompileError::new(
                input.name,
                CompileErrorKind::Setting(error),
            )),
        }
    }
}

/// Why an input of `kind` doesn't take `value`, if it doesn't.
fn refusal(value: InputValue, kind: &InputKind) -> Option<SettingError> {
    match (value, kind) {
        (
            InputValue::Number(number),
            InputKind::Number {
                unit,
                range,
                choices,
                ..
            },
        ) => {
            let outside = range.filter(|(from, to)| number < *from || number > *to);
            let unlisted =
                !choices.is_empty() && !choices.iter().any(|choice| equal(*choice, number));
            if !number.is_finite() {
                Some(SettingError::NotFinite)
            } else if let Some((from, to)) = outside {
                Some(SettingError::OutOfRange {
                    value: shown(number, *unit),
                    from: shown(from, *unit),
                    to: shown(to, *unit),
                })
            } else {
                unlisted.then(|| SettingError::NotAChoice {
                    value: shown(number, *unit),
                })
            }
        }
        (InputValue::Bool(_), InputKind::Bool { .. })
        | (InputValue::Column(_), InputKind::Column { .. })
        | (_, InputKind::Missing) => None,
        (
            InputValue::Number(_) | InputValue::Bool(_) | InputValue::Column(_),
            InputKind::Number { .. } | InputKind::Bool { .. } | InputKind::Column { .. },
        ) => Some(SettingError::WrongType),
    }
}

/// A setting as a script writes it: `0.5`, `50%` or `0.5R`.
fn shown(number: f64, unit: Unit) -> String {
    /// Enough decimals for any percentage someone writes, and few enough to leave out what
    /// `0.07 * 100` adds.
    const DECIMALS: f64 = 10.0;
    match unit {
        Unit::Plain => format!("{}", Shortest::new(number)),
        Unit::Percent => {
            let percent = round(multiply(number, 100.0), DECIMALS);
            format!("{}%", Shortest::new(percent))
        }
        Unit::Risk => format!("{}R", Shortest::new(number)),
    }
}
