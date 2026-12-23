//! How an error names a type: "a number", "a list of colours", "a record with `price` and
//! `bar`".

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;

use crate::builtins::ValueType;

/// A type, as an error names it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TypeName {
    /// A value type: "a number".
    Value(ValueType),
    /// Any of these types: "a number or a fraction".
    OneOf(&'static [ValueType]),
    /// `na`, before anything says whether it's a number or a colour.
    Na,
    /// A record with these fields and their types.
    Record(Vec<(Arc<str>, TypeName)>),
    /// A list, of these items if they're known.
    List(Option<Box<TypeName>>),
    /// What an output or an effect gives.
    Nothing,
    /// A type not known yet.
    Unknown,
}

/// Writes "a number", "text", "a list of numbers", "a record with `a` and `b`".
impl fmt::Display for TypeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Value(value) => Articled(value_name(*value)).fmt(f),
            Self::OneOf(values) => {
                for (index, value) in values.iter().enumerate() {
                    let joint = match values.len().saturating_sub(index) {
                        _ if index == 0 => "",
                        1 => " or ",
                        _ => ", ",
                    };
                    write!(f, "{joint}{}", Articled(value_name(*value)))?;
                }
                Ok(())
            }
            Self::Na => f.write_str("`na`"),
            Self::Record(_) | Self::List(_) => Shown {
                ty: self,
                detailed: false,
            }
            .fmt(f),
            Self::Nothing => f.write_str("no value"),
            Self::Unknown => f.write_str("a value"),
        }
    }
}

/// A type name, with the types of a record's fields when `detailed`: "a record with `bar` (a
/// number)".
#[derive(Clone, Copy)]
pub(super) struct Shown<'a> {
    pub(super) ty: &'a TypeName,
    pub(super) detailed: bool,
}

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.ty {
            TypeName::Record(fields) => {
                write!(f, "a record with {}", Names(fields, self.detailed))
            }
            TypeName::List(None) => f.write_str("a list"),
            TypeName::List(Some(item)) => write!(
                f,
                "a list of {}",
                Plural(Shown {
                    ty: item,
                    detailed: self.detailed
                })
            ),
            TypeName::Value(_)
            | TypeName::OneOf(_)
            | TypeName::Na
            | TypeName::Nothing
            | TypeName::Unknown => self.ty.fmt(f),
        }
    }
}

/// A type name for "a list of …": "numbers", "records with `a`".
pub(super) struct Plural<'a>(pub(super) Shown<'a>);

impl fmt::Display for Plural<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.ty {
            TypeName::Value(value) => f.write_str(value_plural(*value)),
            TypeName::Record(fields) => {
                write!(f, "records with {}", Names(fields, self.0.detailed))
            }
            TypeName::Na => f.write_str("numbers"),
            TypeName::Unknown => f.write_str("values"),
            TypeName::OneOf(_) | TypeName::List(_) | TypeName::Nothing => self.0.fmt(f),
        }
    }
}

/// A type's name with "a" before it, or none for "text".
pub(super) struct Articled<'a>(pub(super) &'a str);

impl fmt::Display for Articled<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // No type's name starts with a vowel, so "a" is always the article.
        match self.0 {
            "text" => f.write_str("text"),
            word => write!(f, "a {word}"),
        }
    }
}

/// Fields' names in backticks joined with commas and "and": "`a`, `b` and `c`", each with its
/// type in brackets when the second is `true`.
pub(super) struct Names<'a>(pub(super) &'a [(Arc<str>, TypeName)], pub(super) bool);

impl fmt::Display for Names<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.0.len();
        for (index, (name, ty)) in self.0.iter().enumerate() {
            let joint = if index == 0 {
                ""
            } else if index.saturating_add(1) == count {
                " and "
            } else {
                ", "
            };
            write!(f, "{joint}`{name}`")?;
            if self.1 {
                write!(f, " ({ty})")?;
            }
        }
        Ok(())
    }
}

/// The name of a value type with no article: "number", "colour", "text".
pub(super) const fn value_name(value: ValueType) -> &'static str {
    match value {
        ValueType::Number => "number",
        ValueType::Bool => "bool",
        ValueType::Text => "text",
        ValueType::Color => "colour",
        ValueType::Dash => "dash",
        ValueType::PlotKind => "plot kind",
        ValueType::Shape => "marker shape",
        ValueType::Place => "place",
        ValueType::Side => "side",
        ValueType::Timeframe => "timeframe",
        ValueType::Fraction => "fraction",
        ValueType::Risk => "multiple of the stop",
        ValueType::Symbol => "symbol",
    }
}

/// The plural of a value type's name: "numbers", "text".
const fn value_plural(value: ValueType) -> &'static str {
    match value {
        ValueType::Number => "numbers",
        ValueType::Bool => "bools",
        ValueType::Text => "text",
        ValueType::Color => "colours",
        ValueType::Dash => "dashes",
        ValueType::PlotKind => "plot kinds",
        ValueType::Shape => "marker shapes",
        ValueType::Place => "places",
        ValueType::Side => "sides",
        ValueType::Timeframe => "timeframes",
        ValueType::Fraction => "fractions",
        ValueType::Risk => "multiples of the stop",
        ValueType::Symbol => "symbols",
    }
}

#[cfg(test)]
mod tests {
    use alloc::boxed::Box;
    use alloc::string::ToString;
    use alloc::sync::Arc;
    use alloc::vec::Vec;

    use super::{Shown, TypeName};
    use crate::builtins::ValueType;

    fn record(fields: &[(&str, TypeName)]) -> TypeName {
        TypeName::Record(
            fields
                .iter()
                .map(|(name, ty)| (Arc::from(*name), ty.clone()))
                .collect::<Vec<_>>(),
        )
    }

    // Each type has the name LANGUAGE.md's messages give it.
    #[test]
    fn types_are_named() {
        let number = TypeName::Value(ValueType::Number);
        let text = TypeName::Value(ValueType::Text);
        let cases = [
            (number.clone(), "a number"),
            (text.clone(), "text"),
            (TypeName::Value(ValueType::Color), "a colour"),
            (TypeName::Value(ValueType::PlotKind), "a plot kind"),
            (TypeName::Value(ValueType::Risk), "a multiple of the stop"),
            (
                TypeName::OneOf(&[ValueType::Number, ValueType::Fraction]),
                "a number or a fraction",
            ),
            (
                TypeName::OneOf(&[ValueType::Number, ValueType::Text, ValueType::Bool]),
                "a number, text or a bool",
            ),
            (TypeName::Na, "`na`"),
            (record(&[("a", number.clone())]), "a record with `a`"),
            (
                record(&[
                    ("a", number.clone()),
                    ("b", text.clone()),
                    ("c", text.clone()),
                ]),
                "a record with `a`, `b` and `c`",
            ),
            (TypeName::List(None), "a list"),
            (
                TypeName::List(Some(Box::new(number.clone()))),
                "a list of numbers",
            ),
            (
                TypeName::List(Some(Box::new(text.clone()))),
                "a list of text",
            ),
            (
                TypeName::List(Some(Box::new(TypeName::Na))),
                "a list of numbers",
            ),
            (
                TypeName::List(Some(Box::new(TypeName::Unknown))),
                "a list of values",
            ),
            (
                TypeName::List(Some(Box::new(record(&[("bar", number.clone())])))),
                "a list of records with `bar`",
            ),
            (
                TypeName::List(Some(Box::new(TypeName::Nothing))),
                "a list of no value",
            ),
            (TypeName::Nothing, "no value"),
            (TypeName::Unknown, "a value"),
        ];
        for (ty, name) in cases {
            assert_eq!(ty.to_string(), name, "{ty:?}");
        }
    }

    // Detailed, a record's fields show their types, which tells two records with the same names
    // apart.
    #[test]
    fn detailed_records_show_their_fields_types() {
        let bar = record(&[("bar", TypeName::Value(ValueType::Number))]);
        let detailed = Shown {
            ty: &bar,
            detailed: true,
        };
        assert_eq!(
            detailed.to_string(),
            "a record with `bar` (a number)",
            "a record"
        );
        let list = TypeName::List(Some(Box::new(bar)));
        let detailed_list = Shown {
            ty: &list,
            detailed: true,
        };
        assert_eq!(
            detailed_list.to_string(),
            "a list of records with `bar` (a number)",
            "a list of records"
        );
    }
}
