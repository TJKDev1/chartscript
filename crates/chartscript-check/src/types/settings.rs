//! Which types are settings, such as a dash. They come from literals and inputs, so they have no history and no
//! empty value (ADR 0005), and neither does a record with one in it.

use alloc::vec::Vec;

use super::table::{MAX_FIELDS, TypeTable};
use super::{Type, TypeKind};
use crate::builtins::ValueType;
use crate::work::{Counted as _, count_steps};

/// Whether a record type has history.
#[derive(Clone, Debug)]
pub(crate) enum RecordHistory<'a> {
    Kept {
        /// Whether the type of a field isn't known, so that it may turn out to be a setting.
        is_open: bool,
        /// Whether a field is a list, which a record can't hold.
        holds_list: bool,
    },
    /// It has a field that's a setting.
    Setting(RecordSetting<'a>),
    /// It has more fields than a record may, which is an error where it's built.
    TooLarge,
}

/// The first field of a record that's a setting, for the error on reading the record's history.
#[derive(Clone, Debug)]
pub(crate) struct RecordSetting<'a> {
    /// Its name after those of the fields around it: `style`, or `line` and `style`.
    pub(crate) path: Vec<&'a str>,
    pub(crate) found: ValueType,
    /// The first field that has history, the same way, if the record has one.
    pub(crate) path_with_history: Option<Vec<&'a str>>,
}

/// Whether values of type `value` have history: numbers, bools, text, colours and sides. The rest
/// are settings, which come from literals and inputs (ADR 0005).
pub(crate) const fn has_history(value: ValueType) -> bool {
    match value {
        ValueType::Number
        | ValueType::Bool
        | ValueType::Text
        | ValueType::Color
        | ValueType::Side => true,
        ValueType::Dash
        | ValueType::PlotKind
        | ValueType::Shape
        | ValueType::Place
        | ValueType::Timeframe
        | ValueType::Fraction
        | ValueType::Risk
        | ValueType::Symbol => false,
    }
}

/// Looks for the first field, by name and depth first, of the record type `record` that's a
/// setting, and the first one that has history. Of a value whose type isn't known yet, or a field with one, it
/// looks at the fields that the script reads.
///
/// A record holds at most [`MAX_FIELDS`] fields, nested ones included (ADR 0014). One that has
/// more has an error, but it still has its type, which can stand for more fields than there's
/// memory for. So the walk stops there.
pub(super) fn record_history(types: &TypeTable, record: Type) -> RecordHistory<'_> {
    // Each field met, as its name and the place in `met` of the field it's in.
    let mut met: Vec<(&str, Option<usize>)> = Vec::new();
    let mut setting = None;
    let mut with_history = None;
    let mut is_open = false;
    let mut holds_list = false;
    let mut stack: Vec<(&str, Type, Option<usize>)> = Vec::new();
    push_fields(&mut stack, types.known_fields(record), None);
    while let Some((name, ty, parent)) = stack.pop() {
        count_steps(1);
        let place = met.len();
        if place == MAX_FIELDS {
            return RecordHistory::TooLarge;
        }
        met.push((name, parent));
        match types.kind(ty) {
            TypeKind::Value(found) if !has_history(found) => {
                setting = setting.or(Some((place, found)));
            }
            TypeKind::Value(_) => with_history = with_history.or(Some(place)),
            TypeKind::Record(_) => push_fields(&mut stack, types.known_fields(ty), Some(place)),
            TypeKind::Unknown => {
                is_open = true;
                push_fields(&mut stack, types.known_fields(ty), Some(place));
            }
            TypeKind::List(_) => holds_list = true,
            TypeKind::Nothing => {}
        }
    }
    let Some((place, found)) = setting else {
        return RecordHistory::Kept {
            is_open,
            holds_list,
        };
    };
    RecordHistory::Setting(RecordSetting {
        path: field_path(&met, place),
        found,
        path_with_history: with_history.map(|other| field_path(&met, other)),
    })
}

/// Pushes `fields` onto `stack` so they pop in order, each with `parent`, the place of the field they're in.
fn push_fields<'t>(
    stack: &mut Vec<(&'t str, Type, Option<usize>)>,
    fields: Vec<(&'t str, Type)>,
    parent: Option<usize>,
) {
    let last_first = fields.into_iter().rev().counted();
    stack.extend(last_first.map(|(name, ty)| (name, ty, parent)));
}

/// The names of the fields around the one at `place` in `met`, outermost first, and then its own:
/// `line`, `style`.
fn field_path<'t>(met: &[(&'t str, Option<usize>)], place: usize) -> Vec<&'t str> {
    let mut names = Vec::new();
    let mut next = Some(place);
    while let Some((name, parent)) = next.and_then(|at| met.get(at)) {
        count_steps(1);
        names.push(*name);
        next = *parent;
    }
    names.reverse();
    names
}
