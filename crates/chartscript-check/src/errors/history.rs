//! The errors for history, `state` reads and `na`, and their messages (LANGUAGE.md §5 and §6).

use core::fmt;

use chartscript_syntax::Span;

use super::type_names::{Articled, value_name};
use super::types::{Keyword, Operator};
use super::{line_of, quoted};
use crate::builtins::ValueType;
use crate::kept::ScriptText;

/// An error in a read of history, of a `state` before it's assigned, or of `na`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HistoryError {
    /// A constant index below 0, as in `x[-1]`, which would read a later bar (LANGUAGE.md §3).
    NegativeIndex,
    /// A constant index that isn't a whole number, as in `x[1.5]` (LANGUAGE.md §3).
    FractionalIndex,
    /// `x[na]`, which counts no bars.
    NaIndex,
    /// History on a list, as in `pivots[1]` (LANGUAGE.md §5).
    HistoryOfList {
        /// The list, before `[`.
        list: Span,
        /// The index between the brackets.
        index: Span,
    },
    /// History on a setting, a type that has none, such as a timeframe (ADR 0005).
    HistoryOfSetting {
        /// The value's type.
        found: ValueType,
        /// The index between the brackets.
        index: Span,
    },
    /// History on a record with a field that's a setting (ADR 0005, ADR 0007).
    HistoryOfRecordWithSetting {
        /// The field, with the fields around it for one inside another record: `style` or
        /// `line.style`.
        field: ScriptText,
        /// The field's type.
        found: ValueType,
        /// A field that has history, which the fix reads, written the same way, if the record
        /// has one.
        field_with_history: Option<ScriptText>,
        /// The index between the brackets.
        index: Span,
    },
    /// A setting passed for a value that's kept from bar to bar, such as `value_when`'s `src`
    /// (ADR 0005).
    SettingAsSeries {
        /// The built-in.
        function: &'static str,
        /// The value's type.
        found: ValueType,
    },
    /// A record with a field that's a setting, passed for such a value (ADR 0005, ADR 0007).
    RecordWithSettingAsSeries {
        /// The built-in.
        function: &'static str,
        /// The field, with the fields around it for one inside another record.
        field: ScriptText,
        /// The field's type.
        found: ValueType,
    },
    /// History on a name declared inside an `if`, `when` or `for` block (GRAMMAR.md §5).
    HistoryOfBlockName {
        /// The block's keyword.
        keyword: Keyword,
    },
    /// History on a name declared after an `if` or a `for` with a `return` in it, which may end the
    /// function first (ADR 0026).
    HistoryOfNameAfterReturn {
        /// The keyword of the outermost block the `return` is in.
        block: Keyword,
    },
    /// History on a `for` loop's variable (GRAMMAR.md §5).
    HistoryOfLoopVariable,
    /// A bare read of a `state` before the first statement that assigns it (ADR 0003).
    StateReadBeforeAssignment {
        /// That statement.
        assigned: Span,
    },
    /// `+=`, `-=`, `*=` or `/=` as the first assignment of a `state`, which reads it before it's
    /// assigned (ADR 0003, LANGUAGE.md §6).
    CompoundFirstAssignment {
        /// `+`, `-`, `*` or `/`.
        operator: Operator,
        /// The value after the operator.
        value: Span,
        /// Whether the fix puts the value in brackets.
        brackets: Brackets,
    },
    /// `==`, `!=`, `<`, `<=`, `>` or `>=` with `na` on one side, which never tests for `na`
    /// (LANGUAGE.md §5).
    ComparedWithNa {
        /// The comparison.
        operator: Operator,
        /// The other side.
        other: Span,
    },
    /// A comparison with `na` on both sides, which is always `false`, or `true` for `!=`
    /// (LANGUAGE.md §5).
    NaComparedWithNa {
        /// The comparison.
        operator: Operator,
    },
}

/// Whether a fix puts brackets around a value it quotes after an operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Brackets {
    /// `total[1] * (close - open)`: an operator expression, an `if` or `is na`, whatever the
    /// operator before it.
    Needed,
    /// `total[1] + 1`.
    NotNeeded,
}

impl HistoryError {
    /// Writes the message. `text` is the source the error points at.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per error, each its message, so the messages read as a table"
    )]
    pub(super) fn write(
        &self,
        f: &mut fmt::Formatter<'_>,
        text: &str,
        source: &str,
    ) -> fmt::Result {
        match self {
            Self::NegativeIndex => write!(
                f,
                "`[…]` counts bars back from 0, so `{}` would be a bar that hasn't happened yet; \
                 write `1` for the bar before",
                quoted(text)
            ),
            Self::FractionalIndex => write!(
                f,
                "`[…]` counts whole bars back, and `{}` isn't a whole number; write a whole \
                 number, such as `1`",
                quoted(text)
            ),
            Self::NaIndex => f.write_str(
                "`[na]` counts no bars, so it always gives the empty value; write a whole number \
                 of bars back, such as `1`",
            ),
            Self::HistoryOfList { list, index } => write!(
                f,
                "a list has no history, so `[…]` can't read it; read an item with `{}.at({})`, \
                 or keep a value in a `state` to read it on later bars",
                quoted(list.text(source)),
                quoted(index.text(source)),
            ),
            Self::HistoryOfSetting { found, index } => write!(
                f,
                "{} is a setting, which has no history; remove `[{}]`",
                Articled(value_name(*found)),
                quoted(index.text(source)),
            ),
            Self::HistoryOfRecordWithSetting {
                field,
                found,
                field_with_history,
                index,
            } => {
                write!(
                    f,
                    "this record's `{field}` is {}, a setting with no history; ",
                    Articled(value_name(*found))
                )?;
                match field_with_history {
                    Some(name) => write!(
                        f,
                        "read the history of a field that has it, as in `{}.{name}`",
                        quoted(text)
                    ),
                    None => write!(f, "remove `[{}]`", quoted(index.text(source))),
                }
            }
            Self::SettingAsSeries { function, found } => write_setting(f, function, *found),
            Self::RecordWithSettingAsSeries {
                function,
                field,
                found,
            } => write_record_with_setting(f, function, field, *found),
            Self::HistoryOfBlockName { keyword } => write!(
                f,
                "`{text}` is declared inside `{block}`, so it has no history; declare it above \
                 the `{block}` with `let`, and assign it in the block",
                block = keyword.text()
            ),
            Self::HistoryOfNameAfterReturn { block } => write!(
                f,
                "`{text}` is declared after {statement} with a `return` in it, which ends the \
                 function on some bars, so `{text}` has no history; declare it above that \
                 `{block}`",
                statement = block.statement(),
                block = block.text()
            ),
            Self::HistoryOfLoopVariable => write!(
                f,
                "`{text}` is a loop variable, which has no history; use it as an index instead, \
                 as in `close[{text}]`"
            ),
            Self::StateReadBeforeAssignment { assigned } => write!(
                f,
                "`{text}` is a `state`, and this reads it before line {} assigns it; write \
                 `{text}[1]` for its value on the bar before",
                line_of(source, *assigned)
            ),
            Self::CompoundFirstAssignment {
                operator,
                value,
                brackets,
            } => write_compound(f, text, *operator, quoted(value.text(source)), *brackets),
            Self::ComparedWithNa { operator, other } => {
                write_compared_with_na(f, *operator, quoted(other.text(source)))
            }
            Self::NaComparedWithNa { operator } => {
                let always = *operator == Operator::NotEqual;
                write!(
                    f,
                    "both sides of `{}` are `na`, so it's always `{always}`; write `{always}`",
                    operator.text()
                )
            }
        }
    }
}

/// The message for `name` changed by `operator` and `value`, as in `name += value`, before its
/// first assignment.
fn write_compound(
    f: &mut fmt::Formatter<'_>,
    name: &str,
    operator: Operator,
    value: &str,
    brackets: Brackets,
) -> fmt::Result {
    let symbol = operator.text();
    write!(
        f,
        "`{name}` is a `state`, and `{symbol}=` reads it before it's first assigned; write \
         `{name} = {name}[1] {symbol} "
    )?;
    match brackets {
        Brackets::Needed => write!(f, "({value})`"),
        Brackets::NotNeeded => write!(f, "{value}`"),
    }
}

/// The message for `operator` with `na` on one side and `other` on the other.
fn write_compared_with_na(
    f: &mut fmt::Formatter<'_>,
    operator: Operator,
    other: &str,
) -> fmt::Result {
    match operator {
        Operator::NotEqual => write!(
            f,
            "`!=` with `na` is always true, because `na` equals nothing, not even `na`; write \
             `{other} is not na`"
        ),
        Operator::Equal => write!(
            f,
            "`==` with `na` is always false, because `na` equals nothing, not even `na`; write \
             `{other} is na`"
        ),
        Operator::Less
        | Operator::LessOrEqual
        | Operator::Greater
        | Operator::GreaterOrEqual
        // Only comparisons get this error.
        | Operator::And
        | Operator::Or
        | Operator::Not
        | Operator::Add
        | Operator::Subtract
        | Operator::Multiply
        | Operator::Divide
        | Operator::Mod
        | Operator::Negate
        | Operator::Coalesce
        | Operator::IsNa
        | Operator::IsNotNa => write!(
            f,
            "`{}` with `na` is always false; to test for `na`, write `{other} is na`",
            operator.text()
        ),
    }
}

/// Writes that a value of type `found` is a setting, which `function` doesn't take because it has no history.
pub(super) fn write_setting(
    f: &mut fmt::Formatter<'_>,
    function: &str,
    found: ValueType,
) -> fmt::Result {
    write!(
        f,
        "{} is a setting, which has no history; pass `{function}` a number, bool, text, colour or side",
        Articled(value_name(found)),
    )
}

/// The same for a record whose field `field` is one, of type `found`.
pub(super) fn write_record_with_setting(
    f: &mut fmt::Formatter<'_>,
    function: &str,
    field: &ScriptText,
    found: ValueType,
) -> fmt::Result {
    write!(
        f,
        "this record's `{field}` is {}, a setting with no history; pass `{function}` a record without it",
        Articled(value_name(found)),
    )
}
