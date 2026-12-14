//! The errors for types and calls, and their messages (LANGUAGE.md §5, §6 and §7).

use alloc::string::{String, ToString};
use core::fmt;

use super::type_names::{Articled, Names, Plural, Shown, TypeName, value_name};
use crate::builtins::{Builtin, BuiltinKind, ValueType};

/// An error in the types of a script, or in a call's arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TypeError {
    /// An argument of a type the parameter doesn't take.
    Argument {
        /// The function, or the method or header the argument is for.
        function: String,
        /// The parameter, with `:` after it for one passed by name.
        parameter: String,
        /// What the parameter takes.
        expected: TypeName,
        /// What the argument is.
        found: TypeName,
    },
    /// The condition of an `if` or a `when` that isn't a bool.
    Condition {
        /// `if` or `when`.
        keyword: Keyword,
        /// What the condition is.
        found: TypeName,
    },
    /// An operand of a type the operator doesn't take.
    Operand {
        /// The operator.
        operator: Operator,
        /// The operand's type.
        found: TypeName,
    },
    /// `+` with text on one side and something else on the other.
    TextJoin,
    /// A fraction added to a plain number, or taken from one (LANGUAGE.md §5).
    FractionAndNumber,
    /// Two fractions multiplied or divided.
    FractionProduct,
    /// A number divided by a fraction.
    DivideByFraction,
    /// The two sides of `==`, `!=` or `??` of different types.
    Sides {
        /// The operator.
        operator: Operator,
        /// The left side's type.
        left: TypeName,
        /// The right side's type.
        right: TypeName,
    },
    /// `==` or `!=` on records or lists, which they don't compare (LANGUAGE.md §7).
    NotComparable {
        /// The operator.
        operator: Operator,
        /// What the sides are.
        found: TypeName,
    },
    /// `is na`, `is not na` or `??` on a type that can't be `na`.
    NeverNa {
        /// The operator.
        operator: Operator,
        /// The operand's type.
        found: TypeName,
    },
    /// A branch of an `if` expression of another type than the first.
    Branches {
        /// The first branch's type.
        first: TypeName,
        /// This branch's type.
        found: TypeName,
    },
    /// An assignment of a value of another type than the name holds.
    Assignment {
        /// The name assigned.
        name: String,
        /// What it holds.
        holds: TypeName,
        /// What the value is.
        found: TypeName,
    },
    /// A `return` of another type than the function's other `return`s.
    Return {
        /// What the function returns.
        returns: TypeName,
        /// What this `return` gives.
        found: TypeName,
    },
    /// A call that gives no value, used as a value.
    NoValue {
        /// The function or method called.
        name: String,
    },
    /// A call whose value is thrown away.
    UnusedValue,
    /// A call of a value that isn't a function.
    NotCallable {
        /// What the value is.
        found: TypeName,
    },
    /// A function used as a value instead of called.
    FunctionAsValue {
        /// Whether it takes no arguments, as `tr()` doesn't.
        takes_nothing: bool,
    },
    /// A library used as a value.
    LibraryAsValue,
    /// A field that a record doesn't have, or a field of a value that isn't a record.
    NoField {
        /// The field.
        field: String,
        /// What the value is.
        found: TypeName,
        /// A field a few letters away.
        suggestion: Option<String>,
    },
    /// A list method named without a call, as in `xs.size`.
    MethodNotCalled,
    /// A name after `.` on a list that isn't one of its methods.
    NoMethod {
        /// A method a few letters away, or the one Pine uses the name for.
        suggestion: Option<&'static str>,
    },
    /// A list method called on a value that isn't a list.
    NotAList {
        /// What the value is.
        found: TypeName,
    },
    /// A named argument given twice, or a field of `record` named twice.
    NamedTwice,
    /// A multiple of the stop outside `take:` and `trail:` (ADR 0020).
    RiskOutsideOrder,
    /// Decimals in text for a value that isn't a number, as in `{name:2}`.
    Decimals {
        /// What the value is.
        found: TypeName,
    },
    /// A value in text that doesn't print.
    NotPrintable {
        /// What the value is.
        found: TypeName,
    },
    /// A declaration of a constant's name for a value of the constant's type (ADR 0004).
    ConstantName {
        /// The constant.
        builtin: &'static Builtin,
    },
    /// An assignment to a list (LANGUAGE.md §5).
    ListAssigned,
    /// A `for` over a value that isn't a list.
    ForOver {
        /// What the value is.
        found: TypeName,
    },
    /// An end of a `for` range that isn't a number.
    RangeEnd {
        /// What it is.
        found: TypeName,
    },
    /// An index into history that isn't a number.
    Index {
        /// What it is.
        found: TypeName,
    },
    /// `record` without named fields (ADR 0007).
    RecordFields,
    /// A list in a record's field, or in a list.
    ListInside {
        /// Whether it's in a record; otherwise in a list.
        record: bool,
    },
    /// A record with more than 64 fields, counting those of the records inside it (ADR 0014).
    RecordTooLarge,
    /// A parameter's type that isn't a type.
    UnknownType {
        /// The type the script likely meant, such as `number` for Pine's `float`.
        suggestion: Option<&'static str>,
    },
    /// An item of another type than a list holds.
    ListItem {
        /// What the list holds.
        holds: TypeName,
        /// What the item is.
        found: TypeName,
    },
}

/// The keyword of a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Keyword {
    /// `if`.
    If,
    /// `when`.
    When,
}

/// An operator, for an error about its operands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Operator {
    /// `and`
    And,
    /// `or`
    Or,
    /// `not`
    Not,
    /// `+`
    Add,
    /// `-` between two values.
    Subtract,
    /// `*`
    Multiply,
    /// `/`
    Divide,
    /// `mod`
    Mod,
    /// `-` before a value.
    Negate,
    /// `<`
    Less,
    /// `<=`
    LessOrEqual,
    /// `>`
    Greater,
    /// `>=`
    GreaterOrEqual,
    /// `==`
    Equal,
    /// `!=`
    NotEqual,
    /// `??`
    Coalesce,
    /// `is na`
    IsNa,
    /// `is not na`
    IsNotNa,
}

impl TypeError {
    /// Writes the message. `text` is the source the error points at.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per error, each its message, so the messages read as a table"
    )]
    pub(super) fn write(&self, f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
        match self {
            Self::Argument {
                function,
                parameter,
                expected,
                found,
            } => {
                let (expected_shown, found_shown) = pair(expected, found);
                write!(
                    f,
                    "`{function}`'s `{parameter}` takes {expected_shown}; this is {found_shown}"
                )?;
                write_fix(f, expected, found)
            }
            Self::Condition { keyword, found } => write!(
                f,
                "the condition of `{}` is a bool, such as `close > open`; this is {found}",
                keyword.text()
            ),
            Self::Operand { operator, found } => write_operand(f, *operator, found),
            Self::TextJoin => f.write_str(
                "`+` joins text only to text; to put a value in text, write it in braces, as in \
                 `\"RSI {r}\"`",
            ),
            Self::FractionAndNumber => f.write_str(
                "a fraction and a plain number can't be added or subtracted; for 2% more than \
                 `x`, write `x * (1 + 2%)`",
            ),
            Self::FractionProduct => f.write_str(
                "two fractions can't be multiplied or divided; write one as a plain number, \
                 such as `0.5`",
            ),
            Self::DivideByFraction => f.write_str(
                "`/` can't divide by a fraction; write it as a plain number, such as `0.5`",
            ),
            Self::Sides {
                operator,
                left,
                right,
            } => write_sides(f, *operator, left, right),
            Self::NotComparable { operator, found } => write_not_comparable(f, *operator, found),
            Self::NeverNa { operator, found } => write_never_na(f, *operator, found),
            Self::Branches { first, found } => {
                let (first_shown, found_shown) = pair(first, found);
                write!(
                    f,
                    "the branches of an `if` give one type; this one is {found_shown}, and the \
                     first is {first_shown}"
                )?;
                write_fix(f, first, found)
            }
            Self::Assignment { name, holds, found } => {
                let (holds_shown, found_shown) = pair(holds, found);
                write!(
                    f,
                    "`{name}` holds {holds_shown}, so it can't hold {found_shown}"
                )?;
                write_fix(f, holds, found)
            }
            Self::Return { returns, found } => {
                let (returns_shown, found_shown) = pair(returns, found);
                write!(
                    f,
                    "this function returns {returns_shown} above, so this `return` can't give \
                     {found_shown}"
                )
            }
            Self::ListItem { holds, found } => {
                let (holds_shown, found_shown) = pair(holds, found);
                write!(
                    f,
                    "this list holds {}; this is {found_shown}",
                    Plural(holds_shown)
                )
            }
            Self::NoValue { name } => {
                write!(f, "`{name}` gives no value, so it's a statement of its own")
            }
            Self::UnusedValue => f.write_str(
                "this call's value is never used; assign it with `let`, or pass it to a function \
                 such as `plot`",
            ),
            Self::NotCallable { found } => write!(f, "this is {found}, so it can't be called"),
            Self::FunctionAsValue { takes_nothing } => {
                let args = if *takes_nothing { "" } else { "…" };
                write!(f, "`{text}` is a function; call it, as in `{text}({args})`")
            }
            Self::LibraryAsValue => write!(
                f,
                "`{text}` is a library; call one of its functions, as in `{text}.name(…)`"
            ),
            Self::NoField {
                field,
                found,
                suggestion,
            } => write_no_field(f, field, found, suggestion.as_deref()),
            Self::MethodNotCalled => write!(
                f,
                "`{text}` is a list method; call it with brackets, as in `xs.{text}()`"
            ),
            Self::NoMethod { suggestion } => match suggestion {
                Some(meant) => write!(f, "a list has no `{text}`; did you mean `{meant}`?"),
                None => write!(
                    f,
                    "a list has no `{text}`; its methods are `push`, `at`, `set`, `remove`, \
                     `size` and `clear`"
                ),
            },
            Self::NotAList { found } => write!(f, "`{text}` is a list method, and this is {found}"),
            Self::NamedTwice => write!(f, "`{text}:` is given twice; remove one"),
            Self::RiskOutsideOrder => write!(
                f,
                "`{text}` is a multiple of the stop, so it can only be the value of `take:` or \
                 `trail:`"
            ),
            Self::Decimals { found } => write!(
                f,
                "`{text}` sets how many decimals a number prints with; this is {found}"
            ),
            Self::NotPrintable { found } => write!(
                f,
                "`{{…}}` in text prints a number, text, a bool or a timeframe; this is {found}"
            ),
            Self::ConstantName { builtin } => {
                let ty = constant_type_name(builtin);
                write!(
                    f,
                    "`{text}` is a built-in {ty} ({}), so {} can't have that name; pick another \
                     name",
                    builtin.doc,
                    Articled(ty),
                )
            }
            Self::ListAssigned => write!(
                f,
                "`{text}` is a list, so it can't be assigned after its declaration; change it \
                 with `push`, `set`, `remove` or `clear`"
            ),
            Self::ForOver { found } => write!(
                f,
                "`for` goes over a range, as in `0..length`, or over a list; this is {found}"
            ),
            Self::RangeEnd { found } => {
                write!(f, "the ends of a range are numbers; this is {found}")
            }
            Self::Index { found } => {
                write!(f, "`[…]` counts bars back with a number; this is {found}")
            }
            Self::RecordFields => f.write_str(
                "`record` takes named fields, as in `record(price: high, bar: bar_index)`",
            ),
            Self::ListInside { record: true } => f.write_str("a record's field can't hold a list"),
            Self::ListInside { record: false } => f.write_str("a list can't hold lists"),
            Self::RecordTooLarge => f.write_str(
                "a record has at most 64 fields, counting those of the records inside it",
            ),
            Self::UnknownType { suggestion } => write_unknown_type(f, text, *suggestion),
        }
    }
}

fn write_unknown_type(
    f: &mut fmt::Formatter<'_>,
    text: &str,
    suggestion: Option<&str>,
) -> fmt::Result {
    match suggestion {
        Some(meant) => write!(f, "`{text}` isn't a type; write `{meant}`"),
        None if text == "list" || text == "record" => write!(
            f,
            "a parameter's type can't be `{text}`; leave it out, and it's worked out from the \
             calls"
        ),
        None => write!(
            f,
            "`{text}` isn't a type; the types are `number`, `bool`, `text`, `color`, `dash`, \
             `kind`, `shape`, `place`, `side`, `timeframe`, `fraction`, `risk` and `symbol`"
        ),
    }
}

/// The message for an operand `operator` doesn't take.
fn write_operand(f: &mut fmt::Formatter<'_>, operator: Operator, found: &TypeName) -> fmt::Result {
    let op = operator.text();
    match operator {
        Operator::And | Operator::Or | Operator::Not => write!(
            f,
            "`{op}` takes bools, such as `close > open`; this is {found}"
        ),
        Operator::Less | Operator::LessOrEqual | Operator::Greater | Operator::GreaterOrEqual => {
            write!(f, "`{op}` compares numbers and fractions; this is {found}")
        }
        Operator::Add
        | Operator::Subtract
        | Operator::Multiply
        | Operator::Divide
        | Operator::Mod
        | Operator::Negate
        | Operator::Equal
        | Operator::NotEqual
        | Operator::Coalesce
        | Operator::IsNa
        | Operator::IsNotNa => write!(f, "`{op}` takes numbers; this is {found}"),
    }
}

fn write_sides(
    f: &mut fmt::Formatter<'_>,
    operator: Operator,
    left: &TypeName,
    right: &TypeName,
) -> fmt::Result {
    let (left_shown, right_shown) = pair(left, right);
    if operator == Operator::Coalesce {
        write!(
            f,
            "both sides of `??` have one type; this is {left_shown} and {right_shown}"
        )?;
    } else {
        write!(
            f,
            "`{}` compares two values of the same type; this is {left_shown} and {right_shown}",
            operator.text()
        )?;
    }
    write_fix(f, left, right)
}

fn write_not_comparable(
    f: &mut fmt::Formatter<'_>,
    operator: Operator,
    found: &TypeName,
) -> fmt::Result {
    let op = operator.text();
    if matches!(found, TypeName::List(_)) {
        write!(f, "`{op}` doesn't compare lists")
    } else {
        write!(
            f,
            "`{op}` doesn't compare records; compare their fields, as in `a.price {op} b.price`"
        )
    }
}

fn write_never_na(f: &mut fmt::Formatter<'_>, operator: Operator, found: &TypeName) -> fmt::Result {
    if operator == Operator::Coalesce {
        write!(
            f,
            "`??` replaces `na`, which only a number or a colour can be; this is {found}"
        )
    } else {
        write!(
            f,
            "`{}` checks a number or a colour, which can be `na`; this is {found}",
            operator.text()
        )
    }
}

fn write_no_field(
    f: &mut fmt::Formatter<'_>,
    field: &str,
    found: &TypeName,
    suggestion: Option<&str>,
) -> fmt::Result {
    let TypeName::Record(fields) = found else {
        return write!(f, "this is {found}, which has no fields");
    };
    write!(f, "this record has no field `{field}`; ")?;
    match suggestion {
        Some(meant) => write!(f, "did you mean `{meant}`?"),
        None => write!(f, "its fields are {}", Names(fields, false)),
    }
}

/// The fix a mismatch of `expected` and `found` has, after "; ", if one is likely: the Pine habits
/// and the empty value for a type that can't be `na`.
fn write_fix(f: &mut fmt::Formatter<'_>, expected: &TypeName, found: &TypeName) -> fmt::Result {
    let fix = match (expected, found) {
        (TypeName::Value(ValueType::Fraction), TypeName::Value(ValueType::Number)) => {
            "write a fraction with `%`, such as `10%`"
        }
        (TypeName::Value(ValueType::Number), TypeName::Value(ValueType::Fraction)) => {
            "write it as a plain number, such as `0.5` for `50%`"
        }
        (
            TypeName::Value(ValueType::Text),
            TypeName::Value(ValueType::Number | ValueType::Bool),
        ) => "put it in text with braces, as in `\"{x}\"`",
        (TypeName::Value(ValueType::Bool), TypeName::Value(ValueType::Number)) => {
            "compare it, as in `x > 0`"
        }
        (
            TypeName::Value(ValueType::Timeframe),
            TypeName::Value(ValueType::Number | ValueType::Text),
        ) => "write a timeframe such as `1d` or `4h`",
        (TypeName::Value(ValueType::Color), TypeName::Value(ValueType::Text)) => {
            "write a colour such as `up` or `#7c5cff`"
        }
        (TypeName::Na, TypeName::Value(value)) | (TypeName::Value(value), TypeName::Na) => {
            return write_empty_value(f, *value);
        }
        _ => return Ok(()),
    };
    write!(f, "; {fix}")
}

/// The fix for `na` given to a type that can't be `na`: its empty value (ADR 0005).
fn write_empty_value(f: &mut fmt::Formatter<'_>, value: ValueType) -> fmt::Result {
    let empty = match value {
        ValueType::Text => "`\"\"` for empty text",
        ValueType::Bool => "`false`",
        ValueType::Side => "`flat`",
        ValueType::Number
        | ValueType::Color
        | ValueType::Dash
        | ValueType::Kind
        | ValueType::Shape
        | ValueType::Place
        | ValueType::Timeframe
        | ValueType::Fraction
        | ValueType::Risk
        | ValueType::Symbol => return Ok(()),
    };
    write!(
        f,
        "; `na` is a missing number or colour, so write {empty} instead"
    )
}

impl Keyword {
    const fn text(self) -> &'static str {
        match self {
            Self::If => "if",
            Self::When => "when",
        }
    }
}

impl Operator {
    const fn text(self) -> &'static str {
        match self {
            Self::And => "and",
            Self::Or => "or",
            Self::Not => "not",
            Self::Add => "+",
            Self::Subtract | Self::Negate => "-",
            Self::Multiply => "*",
            Self::Divide => "/",
            Self::Mod => "mod",
            Self::Less => "<",
            Self::LessOrEqual => "<=",
            Self::Greater => ">",
            Self::GreaterOrEqual => ">=",
            Self::Equal => "==",
            Self::NotEqual => "!=",
            Self::Coalesce => "??",
            Self::IsNa => "is na",
            Self::IsNotNa => "is not na",
        }
    }
}

/// The type of a constant, for its name: "colour".
fn constant_type_name(builtin: &Builtin) -> &'static str {
    match builtin.kind {
        BuiltinKind::Constant(ty) => value_name(ty.value_type()),
        BuiltinKind::Function
        | BuiltinKind::Value
        | BuiltinKind::Method
        | BuiltinKind::Reserved => "value",
    }
}

/// Two types for one message. When they read the same, which happens for records whose fields
/// have the same names, each record's fields show their types too.
fn pair<'t>(a: &'t TypeName, b: &'t TypeName) -> (Shown<'t>, Shown<'t>) {
    let detailed = a.to_string() == b.to_string();
    (Shown { ty: a, detailed }, Shown { ty: b, detailed })
}
