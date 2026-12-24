//! The ways an input can contradict itself (LANGUAGE.md §6): a default the settings window couldn't
//! show, a range nothing fits in, or a step that goes nowhere.

use alloc::string::String;
use core::cmp::Ordering;

use chartscript_syntax::ast::{
    Expr, InputChoices, InputDecl, InputDefault, InputFrom, InputStep, InputTo,
};

use crate::work::Counted as _;
use crate::written::text_value;

/// How an input contradicts itself. The numbers are in the input's own unit: 0.25 for `25%`, and 3
/// for `3R`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Contradiction {
    /// `from` is above `to`.
    Reversed { from: f64, to: f64 },
    /// `step` is 0 or below.
    Step(f64),
    /// The default is outside `from … to`.
    DefaultOutside { default: f64, from: f64, to: f64 },
    /// The default isn't one of the choices.
    NotAChoice,
}

/// How `input` contradicts itself, if it does. `number` gives the value of a part that's a number.
///
/// A range that nothing fits in comes first, because then every default is outside it. A default
/// needn't be a whole number of steps from `from`.
pub(super) fn contradiction<'a>(
    input: InputDecl<'a>,
    number: impl Fn(Expr<'a>) -> Option<f64>,
) -> Option<Contradiction> {
    let default = input.default().and_then(InputDefault::value)?;
    let from = input.from().and_then(InputFrom::value).and_then(&number);
    let to = input.to().and_then(InputTo::value).and_then(&number);
    let range = from.zip(to);
    if let Some((least, most)) = range
        && least > most
    {
        return Some(Contradiction::Reversed {
            from: least,
            to: most,
        });
    }
    let step = input.step().and_then(InputStep::value).and_then(&number);
    if let Some(size) = step.filter(|size| *size <= 0.0) {
        return Some(Contradiction::Step(size));
    }
    if let (Some((least, most)), Some(value)) = (range, number(default))
        && !(least..=most).contains(&value)
    {
        return Some(Contradiction::DefaultOutside {
            default: value,
            from: least,
            to: most,
        });
    }
    let choices = input.choices()?;
    (!is_a_choice(default, choices, number)).then_some(Contradiction::NotAChoice)
}

/// Whether `default` is one of `choices`, or can't be compared with them, which has an error of its
/// own.
fn is_a_choice<'a>(
    default: Expr<'a>,
    choices: InputChoices<'a>,
    number: impl Fn(Expr<'a>) -> Option<f64>,
) -> bool {
    if let Some(value) = number(default) {
        return choices.values().counted().any(|choice| {
            number(choice).is_none_or(|other| other.partial_cmp(&value) == Some(Ordering::Equal))
        });
    }
    let text = |value: Expr<'a>| -> Option<String> {
        let Expr::Text(written) = value else {
            return None;
        };
        text_value(written)
    };
    let Some(value) = text(default) else {
        return true;
    };
    choices
        .values()
        .counted()
        .any(|choice| text(choice).is_none_or(|other| other == value))
}
