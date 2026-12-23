//! The values a user gives a script's inputs (LANGUAGE.md §6, BUILTINS.md §2).

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use chartscript_check::DeclarationId;
use chartscript_maths::equal;

use crate::error::{CompileError, CompileErrorKind, SettingError};
use crate::ir::{Input, InputKind};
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
        (InputValue::Number(number), InputKind::Number { range, choices, .. }) => {
            let outside = range.filter(|(from, to)| number < *from || number > *to);
            let unlisted =
                !choices.is_empty() && !choices.iter().any(|choice| equal(*choice, number));
            if !number.is_finite() {
                Some(SettingError::NotFinite)
            } else if let Some((from, to)) = outside {
                Some(SettingError::OutOfRange {
                    value: number,
                    from,
                    to,
                })
            } else {
                unlisted.then_some(SettingError::NotAChoice { value: number })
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
