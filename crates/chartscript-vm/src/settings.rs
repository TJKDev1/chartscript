//! The values a user gives a script's inputs (LANGUAGE.md §6, BUILTINS.md §2).

use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_check::builtins::ValueType;
use chartscript_check::{shown_number, shown_percent};
use chartscript_maths::equal;

use crate::colors::WrittenColor;
use crate::error::{CompileError, CompileErrorKind, SettingError};
use crate::ir::{Input, InputKind};
use crate::outputs::{Dash, Named as _, Place, PlotKind, Shape};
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
    /// Of a colour, with an opacity from 0 to 1.
    Color(WrittenColor),
    /// Of a dash.
    Dash(Dash),
    /// Of a plot kind.
    PlotKind(PlotKind),
    /// Of a marker shape.
    Shape(Shape),
    /// Of a marker's place.
    Place(Place),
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
    /// A colour.
    Color,
    /// A dash.
    Dash,
    /// A plot kind.
    PlotKind,
    /// A marker shape.
    Shape,
    /// A marker's place.
    Place,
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

impl InputValue {
    /// The type of an input it suits, as far as the value says. A number can be a fraction or a
    /// multiple of the stop too.
    const fn input_type(self) -> InputType {
        match self {
            Self::Number(_) => InputType::Number,
            Self::Bool(_) => InputType::Bool,
            Self::Side(_) => InputType::Side,
            Self::Column(_) => InputType::Column,
            Self::Color(_) => InputType::Color,
            Self::Dash(_) => InputType::Dash,
            Self::PlotKind(_) => InputType::PlotKind,
            Self::Shape(_) => InputType::Shape,
            Self::Place(_) => InputType::Place,
        }
    }

    /// The number it is, if it's one.
    pub(crate) const fn number(self) -> Option<f64> {
        if let Self::Number(number) = self {
            return Some(number);
        }
        None
    }

    /// The word it is, if it's one, with `color` for the word of a colour.
    pub(crate) fn word(self, color: impl Fn(WrittenColor) -> Option<u32>) -> Option<u32> {
        match self {
            Self::Bool(on) => Some(u32::from(on)),
            Self::Side(side) => Some(side.word()),
            Self::Color(written) => color(written),
            Self::Dash(dash) => Some(dash.word()),
            Self::PlotKind(kind) => Some(kind.word()),
            Self::Shape(shape) => Some(shape.word()),
            Self::Place(place) => Some(place.word()),
            Self::Number(_) | Self::Column(_) => None,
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
            InputKind::Column { default } => InputValue::Column(default),
            InputKind::Word { default } => default,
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
        InputKind::Column { .. } => InputType::Column,
        InputKind::Word { default } => default.input_type(),
        InputKind::Missing(_) => return None,
    };
    let suits = match value {
        InputValue::Number(_) => matches!(kind, InputKind::Number { .. }),
        InputValue::Column(field) => matches!(kind, InputKind::Column { .. }) && field.is_column(),
        InputValue::Bool(_)
        | InputValue::Side(_)
        | InputValue::Color(_)
        | InputValue::Dash(_)
        | InputValue::PlotKind(_)
        | InputValue::Shape(_)
        | InputValue::Place(_) => value.input_type() == takes,
    };
    if !suits {
        return Some(SettingError::WrongType {
            given: value,
            takes,
        });
    }
    if let InputValue::Color(WrittenColor { opacity, .. }) = value {
        let opaque = (0.0, 1.0);
        return number_refusal(opacity, ValueType::Fraction, Some(opaque), &[]);
    }
    let InputKind::Number {
        ty, range, choices, ..
    } = kind
    else {
        return None;
    };
    number_refusal(value.number()?, *ty, *range, choices)
}

/// Why an input of type `ty`, with this range and these choices, doesn't take `number`, if it doesn't.
fn number_refusal(
    number: f64,
    ty: ValueType,
    range: Option<(f64, f64)>,
    choices: &[f64],
) -> Option<SettingError> {
    if !number.is_finite() {
        return Some(SettingError::NotFinite);
    }
    if let Some((from, to)) = range.filter(|(from, to)| number < *from || number > *to) {
        return Some(SettingError::OutOfRange {
            value: shown(number, ty),
            from: shown(from, ty),
            to: shown(to, ty),
        });
    }
    let listed = choices.is_empty() || choices.iter().any(|choice| equal(*choice, number));
    (!listed).then(|| SettingError::NotAChoice {
        value: shown(number, ty),
    })
}

/// A setting of type `ty` as the checker's messages write one: `20,000`, `50%` or `3R`.
fn shown(number: f64, ty: ValueType) -> String {
    if ty == ValueType::Fraction {
        return shown_percent(number);
    }
    let unit = if ty == ValueType::Risk { "R" } else { "" };
    format!("{}{unit}", shown_number(number))
}

#[cfg(test)]
mod tests {
    use chartscript_check::builtins::ValueType;

    use super::shown;

    // BUILTINS.md §2: a message writes a number as the checker's do, and a fraction with `%`.
    #[test]
    fn settings_read_as_the_script_writes_them() {
        for (number, ty, expected) in [
            (20_000.0, ValueType::Number, "20,000"),
            (-0.5, ValueType::Number, "-0.5"),
            (0.07, ValueType::Fraction, "7%"),
            (15.0, ValueType::Fraction, "1,500%"),
            (3.0, ValueType::Risk, "3R"),
            // Just past 50%, so it doesn't read as the 50% it's refused for.
            (0.5_f64.next_up(), ValueType::Fraction, "50.00000000000001%"),
        ] {
            assert_eq!(shown(number, ty), expected, "{number} as {ty:?}");
        }
    }
}
