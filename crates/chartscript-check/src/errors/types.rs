//! The errors for types and calls, and their messages (LANGUAGE.md §5, §6 and §7).

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use chartscript_syntax::{LanguageVersion, Span};

use super::constants::shown_count;
use super::history::{write_record_with_setting, write_setting};
use super::type_names::{Articled, Names, Plural, Shown, TypeName, value_name};
use super::{line_of, quoted};
use crate::builtins::{Builtin, BuiltinKind, Param, TYPE_KEYWORDS, ValueType, list_methods};
use crate::kept::ScriptText;

/// An error in the types of a script, or in a call's arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TypeError {
    /// An argument of a type the parameter doesn't take.
    ArgumentType {
        /// The function, or the method or header the argument is for.
        function: ScriptText,
        /// The parameter, with `:` after it for one passed by name.
        parameter: ScriptText,
        /// What the parameter takes.
        expected: TypeName,
        /// What the argument is.
        found: TypeName,
    },
    /// An argument of another type than an earlier call fixed for a parameter with no written
    /// type (LANGUAGE.md §5).
    ParameterTypeFixed {
        /// The function the script declares.
        function: ScriptText,
        /// The parameter.
        parameter: ScriptText,
        /// The type the earlier call fixed.
        expected: TypeName,
        /// What the argument is.
        found: TypeName,
        /// The earlier call's value for the parameter.
        call: Span,
    },
    /// A bare `na` passed to a parameter whose type nothing has fixed yet, which can't tell
    /// whether it's a number or a colour (LANGUAGE.md §5).
    NaForUntypedParameter {
        /// The function the script declares.
        function: ScriptText,
        /// The parameter.
        parameter: ScriptText,
    },
    /// A list passed for a value that keeps its history, such as `value_when`'s `src`.
    ListAsSeries {
        /// The built-in.
        function: ScriptText,
        /// The parameter.
        parameter: ScriptText,
    },
    /// A value that isn't one of the constants a parameter takes written out, such as
    /// `exit(flat)`.
    NotOneOfConstants {
        /// The built-in.
        function: ScriptText,
        /// The parameter.
        parameter: ScriptText,
        /// The constants it takes.
        constants: &'static [&'static str],
    },
    /// The condition of an `if` or a `when` that isn't a bool.
    ConditionNotBool {
        /// `if` or `when`.
        keyword: Keyword,
        /// What the condition is.
        found: TypeName,
    },
    /// An operand of a type the operator doesn't take.
    OperandType {
        /// `and`, `or`, `not`, `<`, `<=`, `>`, `>=`, `+`, `-`, `*`, `/` or `mod`.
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
    SidesDiffer {
        /// `==`, `!=` or `??`.
        operator: Operator,
        /// The left side's type.
        left: TypeName,
        /// The right side's type.
        right: TypeName,
    },
    /// `==` or `!=` on records or lists, which they don't compare (LANGUAGE.md §7).
    NotComparable {
        /// `==` or `!=`.
        operator: Operator,
        /// What the sides are.
        found: TypeName,
    },
    /// `is na`, `is not na` or `??` on a type that can't be `na`.
    NeverNa {
        /// `is na`, `is not na` or `??`.
        operator: Operator,
        /// The operand's type.
        found: TypeName,
    },
    /// A branch of an `if` expression of another type than the first.
    BranchesDiffer {
        /// The first branch's type.
        first: TypeName,
        /// This branch's type.
        found: TypeName,
    },
    /// An assignment of a value of another type than the name holds.
    AssignedType {
        /// The name assigned.
        name: ScriptText,
        /// What it holds.
        holds: TypeName,
        /// What the value is.
        found: TypeName,
    },
    /// A `return` of another type than the function's other `return`s.
    ReturnTypeDiffers {
        /// What the function returns.
        returns: TypeName,
        /// What this `return` gives.
        found: TypeName,
    },
    /// A call that gives no value, used as a value.
    NoValue {
        /// The function or method called.
        function: ScriptText,
    },
    /// A call whose value is thrown away.
    UnusedValue,
    /// A call of a value that isn't a function.
    NotCallable {
        /// What the value is.
        found: TypeName,
    },
    /// Pine's `na(x)`, which ChartScript writes as `x is na` (LANGUAGE.md §5).
    NaCalled {
        /// The value the call tests, when it passes one.
        tested: Option<Span>,
    },
    /// Pine's `nz(x)` or `nz(x, y)`, which ChartScript writes as `x ?? 0` or `x ?? y`
    /// (LANGUAGE.md §5).
    NzCalled {
        /// The value the call replaces when it's `na`, when it passes one.
        tested: Option<Span>,
        /// The value it puts in its place, when it passes one.
        replacement: Option<Span>,
    },
    /// A function used as a value instead of called.
    FunctionAsValue {
        /// Whether it takes arguments: `tr()` takes none.
        arguments: Arity,
    },
    /// A library used as a value.
    LibraryAsValue,
    /// A field that a record doesn't have, or a field of a value that isn't a record.
    NoField {
        /// The field.
        field: ScriptText,
        /// What the value is.
        found: TypeName,
        /// A field a few letters away.
        suggestion: Option<ScriptText>,
    },
    /// A list method named without a call, as in `xs.size`.
    MethodNotCalled,
    /// A name after `.` on a list that isn't one of its methods.
    NoMethod {
        /// A method a few letters away, or the one Pine uses the name for.
        suggestion: Option<&'static str>,
        /// The script's language version, whose methods the message lists.
        version: LanguageVersion,
    },
    /// A list method called on a value that isn't a list.
    NotAList {
        /// What the value is.
        found: TypeName,
    },
    /// A named argument the function doesn't take.
    UnknownArgument {
        /// The function or header.
        function: ScriptText,
        /// A parameter a few letters away, or the one Pine's name stands for.
        suggestion: Option<ScriptText>,
        /// The parameters, as BUILTINS.md writes them: `(src, length)`.
        signature: ScriptText,
    },
    /// A required argument left out.
    MissingArgument {
        /// The function.
        function: ScriptText,
        /// The parameter, with `:` after it for one passed by name.
        parameter: ScriptText,
        /// The parameters, as BUILTINS.md writes them.
        signature: ScriptText,
    },
    /// More arguments than the function takes.
    ExtraArgument {
        /// The function.
        function: ScriptText,
        /// The parameters, as BUILTINS.md writes them.
        signature: ScriptText,
    },
    /// A value passed in order for a required parameter passed by name, such as `list`'s
    /// `capacity:`.
    NeedsName {
        /// The function.
        function: ScriptText,
        /// The parameter.
        parameter: ScriptText,
    },
    /// A value passed in order for an optional parameter of a built-in with several, as Pine
    /// passes `ta.bb(close, 20, 2)` (BUILTINS.md §1).
    NeedsNameAmongOptional {
        /// The function.
        function: ScriptText,
        /// The parameter.
        parameter: ScriptText,
    },
    /// A value passed by name for a parameter passed in order.
    NameNotTaken {
        /// The function.
        function: ScriptText,
        /// The parameter.
        parameter: ScriptText,
        /// The value after the name.
        value: Span,
    },
    /// A named argument given twice, or a field of `record` named twice.
    NamedTwice,
    /// A value in order after a named one.
    InOrderAfterNamed {
        /// The first named argument's name.
        named: ScriptText,
    },
    /// A multiple of the stop outside `take:` and `trail:` (ADR 0020).
    RiskOutsideOrder,
    /// `take:` or `trail:` in R, in a call with no stop (ADR 0020).
    RiskWithoutStop,
    /// A distance and a price for the same stop or target (BUILTINS.md §14).
    DistanceAndPrice {
        /// The distance's parameter: `stop` or `take`.
        distance: &'static str,
        /// The price's parameter: `stop_price` or `take_price`.
        price: &'static str,
    },
    /// A `label` without `at:` in a script `in pane` (GRAMMAR.md §5).
    LabelNeedsAt,
    /// An input's default that isn't written out.
    InputDefaultNotWrittenOut,
    /// An input's bound, step or choice that isn't written out, such as `na`, a name or `2 * 5`
    /// (LANGUAGE.md §6).
    InputPartNotWrittenOut {
        /// Which it is.
        part: InputPart,
        /// The input's type.
        input: ValueType,
    },
    /// A script's name with a `{…}` in it (LANGUAGE.md §2).
    ScriptNameNotWrittenOut,
    /// An option of a strategy's header that isn't written out, such as `na`, `close` or
    /// `2 * 5` (LANGUAGE.md §2).
    OptionNotWrittenOut {
        /// The option.
        param: &'static Param,
    },
    /// An option of a strategy's header outside its range (LANGUAGE.md §2).
    OptionOutOfRange {
        /// The option.
        param: &'static Param,
        /// The value, as a message writes it: `-5` or `150%`.
        value: String,
    },
    /// A range, a step or choices on an input whose default is a bar field, such as `close`
    /// (LANGUAGE.md §6).
    InputFieldHasNoLimits,
    /// An input's bound, step or choice of another type than its default.
    InputLimitType {
        /// Which it is.
        part: InputPart,
        /// The input's type.
        input: ValueType,
        /// What this one is.
        found: TypeName,
        /// How the value is written, which for a number written out names the fix: a `%` or
        /// an `R` after it.
        written: WrittenAs,
    },
    /// A range on an input whose type has none.
    InputHasNoRange {
        /// The input's type.
        input: ValueType,
    },
    /// Choices on an input whose type has none.
    InputHasNoChoices {
        /// The input's type.
        input: ValueType,
    },
    /// Decimals in text for a value that isn't a number, as in `{name:2}`.
    DecimalsOnNonNumber {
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
    /// A list that changes inside a `for` over it (ADR 0017).
    ListChangedInItsLoop,
    /// A list that a function is passed and changes (ADR 0017).
    ListParameterChanged,
    /// `push`, `set`, `remove` or `clear` on a list that isn't a name declared with `let` or `state`, such as one
    /// that a call gives (ADR 0017).
    ListNotDeclared,
    /// A `for` over a value that isn't a list.
    ForOverNonList {
        /// What the value is.
        found: TypeName,
    },
    /// An end of a `for` range that isn't a number.
    RangeEndNotNumber {
        /// What it is.
        found: TypeName,
    },
    /// An index into history that isn't a number.
    IndexNotNumber {
        /// What it is.
        found: TypeName,
    },
    /// `record` without named fields (ADR 0007).
    RecordFieldsUnnamed,
    /// A list in a record's field.
    ListInRecord,
    /// A list in a list.
    ListInList,
    /// A setting, such as a dash, given to a list by `push` or `set` (ADR 0005).
    SettingInList {
        /// The method.
        method: &'static str,
        /// The value's type.
        found: ValueType,
    },
    /// A record with a field that's a setting, given to a list by `push` or `set`.
    RecordWithSettingInList {
        /// The method.
        method: &'static str,
        /// The field, with the fields around it for one inside another record.
        field: ScriptText,
        /// The field's type.
        found: ValueType,
    },
    /// A new list whose items turn out to be settings, though nothing gives it one.
    ListOfSettings {
        /// The type of the items.
        found: ValueType,
    },
    /// A new list whose items turn out to be records with a field that's a setting.
    ListOfRecordsWithSetting {
        /// The field, with the fields around it for one inside another record.
        field: ScriptText,
        /// The field's type.
        found: ValueType,
    },
    /// A function that returns a value on some paths and reaches the end of its body on others
    /// (LANGUAGE.md §5).
    NotEveryPathReturns,
    /// A record with more than 64 fields, counting those of the records inside it (ADR 0014).
    RecordTooLarge,
    /// A text with more than 1,024 bytes written out, its `{…}` left aside (LANGUAGE.md §5).
    TextTooLong {
        /// The bytes that are written out, with the escapes read.
        bytes: u32,
    },
    /// A parameter's type that isn't a type.
    UnknownType {
        /// The type the script likely meant, such as `number` for Pine's `float`.
        suggestion: Option<&'static str>,
    },
    /// An item of another type than a list holds.
    ListItemType {
        /// What the list holds.
        holds: TypeName,
        /// What the item is.
        found: TypeName,
    },
}

/// How an input's bound, step or choice is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WrittenAs {
    /// As a number, such as `0.5`.
    Number,
    /// Some other way.
    Other,
}

/// Whether a function takes arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Arity {
    /// None, as `tr()`.
    None,
    /// Some.
    Some,
}

/// The keyword of a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Keyword {
    /// `if`.
    If,
    /// `when`.
    When,
    /// `for`.
    For,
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

/// A part of an input: its default, or a part after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum InputPart {
    /// The default, after `=`.
    Default,
    /// `from 1`
    From,
    /// `to 100`
    To,
    /// `step 5`
    Step,
    /// A choice in `from [...]`.
    Choice,
}

impl InputPart {
    /// How a message names the part, as the script writes it: "default", "`from`", "`to`",
    /// "`step`" or "choice".
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::From => "`from`",
            Self::To => "`to`",
            Self::Step => "`step`",
            Self::Choice => "choice",
        }
    }
}

impl TypeError {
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
            Self::ArgumentType {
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
                write_fix(f, expected, found, text)
            }
            Self::ParameterTypeFixed {
                function,
                parameter,
                expected,
                found,
                call,
            } => {
                let (expected_shown, found_shown) = pair(expected, found);
                let line = line_of(source, *call);
                write!(
                    f,
                    "`{function}`'s `{parameter}` takes {expected_shown} (fixed as {expected_shown} \
                     by the call on line {line}); this is {found_shown}; write the parameter's \
                     type, or write a second function"
                )
            }
            Self::NaForUntypedParameter {
                function,
                parameter,
            } => write!(
                f,
                "`{function}`'s `{parameter}` has no type yet, and `na` could be a number or a \
                 colour; write the parameter's type, as in `{parameter}: number`"
            ),
            Self::ListAsSeries {
                function,
                parameter,
            } => write!(
                f,
                "`{function}`'s `{parameter}` keeps values from earlier bars, which a list has \
                 none of; pass one of its items"
            ),
            Self::NotOneOfConstants {
                function,
                parameter,
                constants,
            } => write!(
                f,
                "`{function}`'s `{parameter}` is {}, written out",
                Alternatives(constants)
            ),
            Self::ConditionNotBool { keyword, found } => write!(
                f,
                "the condition of `{}` is a bool, such as `close > open`; this is {found}",
                keyword.text()
            ),
            Self::OperandType { operator, found } => write_operand(f, *operator, found),
            Self::TextJoin => f.write_str(
                "`+` joins text only to text; to put a value in text, write it in braces, as in \
                 `\"RSI {r}\"`",
            ),
            Self::FractionAndNumber => f.write_str(
                "a fraction and a plain number can't be added or subtracted; for 2% more than \
                 `x`, write `x + x * 2%`",
            ),
            Self::FractionProduct => f.write_str(
                "two fractions can't be multiplied or divided; write one as a plain number, \
                 such as `0.5`",
            ),
            Self::DivideByFraction => f.write_str(
                "`/` can't divide by a fraction; write it as a plain number, such as `0.5`",
            ),
            Self::SidesDiffer {
                operator,
                left,
                right,
            } => write_sides(f, *operator, left, right),
            Self::NotComparable { operator, found } => write_not_comparable(f, *operator, found),
            Self::NeverNa { operator, found } => write_never_na(f, *operator, found),
            Self::BranchesDiffer { first, found } => {
                let (first_shown, found_shown) = pair(first, found);
                write!(
                    f,
                    "the branches of an `if` give one type; this one is {found_shown}, and the \
                     first is {first_shown}"
                )?;
                write_fix(f, first, found, text)
            }
            Self::AssignedType { name, holds, found } => {
                let (holds_shown, found_shown) = pair(holds, found);
                write!(
                    f,
                    "`{name}` holds {holds_shown}, so it can't hold {found_shown}"
                )?;
                write_fix(f, holds, found, text)
            }
            Self::ReturnTypeDiffers { returns, found } => {
                let (returns_shown, found_shown) = pair(returns, found);
                write!(
                    f,
                    "an earlier `return` gives {returns_shown}, so this one can't give \
                     {found_shown}"
                )
            }
            Self::ListItemType { holds, found } => {
                let (holds_shown, found_shown) = pair(holds, found);
                write!(
                    f,
                    "this list holds {}; this is {found_shown}",
                    Plural(holds_shown)
                )
            }
            Self::NoValue { function } => write!(
                f,
                "`{function}` gives no value; call it on its own line, without `let`"
            ),
            Self::UnusedValue => f.write_str(
                "this call's value is never used; assign it with `let`, or pass it to a function \
                 such as `plot`",
            ),
            Self::NotCallable { found } => write!(f, "this is {found}, so it can't be called"),
            Self::NaCalled { tested } => write!(
                f,
                "`na` isn't a function; to test for it, write `{} is na`",
                tested.map_or("x", |span| quoted(span.text(source)))
            ),
            Self::NzCalled {
                tested,
                replacement,
            } => {
                let value = tested.map_or("x", |span| quoted(span.text(source)));
                match replacement {
                    Some(span) => {
                        let instead = quoted(span.text(source));
                        write!(
                            f,
                            "`nz` isn't built in; to replace `na` with `{instead}`, write \
                             `{value} ?? {instead}`"
                        )
                    }
                    None => write!(
                        f,
                        "`nz` isn't built in; to replace `na` with 0, write `{value} ?? 0`"
                    ),
                }
            }
            Self::FunctionAsValue { arguments } => {
                let args = match arguments {
                    Arity::None => "",
                    Arity::Some => "…",
                };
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
            } => write_no_field(
                f,
                field.as_str(),
                found,
                suggestion.as_ref().map(ScriptText::as_str),
            ),
            Self::MethodNotCalled => write!(
                f,
                "`{text}` is a list method; call it with brackets, as in `xs.{text}()`"
            ),
            Self::NoMethod {
                suggestion: Some(meant),
                ..
            } => write!(f, "a list has no `{text}`; did you mean `{meant}`?"),
            Self::NoMethod {
                suggestion: None,
                version,
            } => {
                let methods: Vec<&str> = list_methods(*version).collect();
                write!(
                    f,
                    "a list has no `{text}`; its methods are {}",
                    Listed(&methods)
                )
            }
            Self::NotAList { found } => write!(f, "`{text}` is a list method, and this is {found}"),
            Self::UnknownArgument {
                function,
                suggestion,
                signature,
            } => match suggestion {
                Some(meant) => write!(f, "`{function}` has no `{text}:`; did you mean `{meant}:`?"),
                None => write!(f, "`{function}` has no `{text}:`; it takes `{signature}`"),
            },
            Self::MissingArgument {
                function,
                parameter,
                signature,
            } => write!(
                f,
                "`{function}` needs `{parameter}`; it takes `{signature}`"
            ),
            Self::ExtraArgument {
                function,
                signature,
            } => write!(f, "`{function}` takes `{signature}`; remove this value"),
            Self::NeedsName {
                function,
                parameter,
            } => write!(
                f,
                "`{function}` takes `{parameter}:` by name; write `{parameter}: {text}`"
            ),
            Self::NeedsNameAmongOptional {
                function,
                parameter,
            } => write!(
                f,
                "`{function}` has more than one optional parameter, so it takes `{parameter}:` by \
                 name; write `{parameter}: {text}`"
            ),
            Self::NameNotTaken {
                function,
                parameter,
                value,
            } => write!(
                f,
                "`{function}` takes `{parameter}` in order, without its name; write `{}`",
                value.text(source)
            ),
            Self::NamedTwice => write!(f, "`{text}:` is given twice; remove one"),
            Self::InOrderAfterNamed { named } => write!(
                f,
                "values in order come before named ones; move this one before `{named}:`"
            ),
            Self::RiskOutsideOrder => write!(
                f,
                "`{text}` is a multiple of the stop, so it can only be the value of `take:` or \
                 `trail:`"
            ),
            Self::RiskWithoutStop => write!(
                f,
                "`{text}` is a multiple of the stop, so this call needs `stop:` or \
                 `stop_price:` too"
            ),
            Self::DistanceAndPrice { distance, price } => write!(
                f,
                "`{distance}:` and `{price}:` are two ways to set one thing; keep one"
            ),
            Self::LabelNeedsAt => f.write_str(
                "`label` in a pane needs `at:`, because its default, `close`, is on the chart's \
                 price scale",
            ),
            Self::InputDefaultNotWrittenOut => f.write_str(
                "an input's default is written out, such as `14`, `25%`, `\"EMA\"`, `up` or \
                 `close`; work out other values in a `let` below the input",
            ),
            Self::ScriptNameNotWrittenOut => f.write_str(
                "a script's name can't change, so it can't have a `{…}`; for plain braces, write `{{` \
                 and `}}`",
            ),
            Self::OptionNotWrittenOut { param } => {
                let option = param.name;
                let example = match option {
                    "capital" => "10_000",
                    "pyramiding" => "2",
                    _ => "0.05%",
                };
                write!(
                    f,
                    "`{option}:` has to be a plain value, such as `{example}`, because it's read before \
                     the script runs; it can't be `na`, and it can't have a name, brackets or arithmetic"
                )
            }
            Self::OptionOutOfRange { param, value } => match param.name {
                "capital" => write!(
                    f,
                    "`capital:` has to be above 0, because the account starts with it; this one is \
                     {value}"
                ),
                "pyramiding" => {
                    // Someone who writes 0 means one entry, as in Pine.
                    let fix = if value == "0" {
                        "; write `1` to never add to a position"
                    } else {
                        ""
                    };
                    write!(
                        f,
                        "`pyramiding:` has to be a whole number from 1 to 1,000, because it's the most \
                         entries a position can have, the first one included; this one is {value}{fix}"
                    )
                }
                option => write!(
                    f,
                    "`{option}:` has to be from 0% to 100%; this one is {value}"
                ),
            },
            Self::InputPartNotWrittenOut { part, input } => {
                let example = if *input == ValueType::Fraction {
                    "`25%`"
                } else if *input == ValueType::Risk {
                    "`3R`"
                } else if *input == ValueType::Text {
                    "`\"EMA\"`"
                } else {
                    "`14`"
                };
                write!(
                    f,
                    "{} {} of a {} input is written out, such as {example}; write the value \
                     itself, without a name, brackets or arithmetic",
                    article_of(*part),
                    part.name(),
                    input_name(*input),
                )
            }
            Self::InputFieldHasNoLimits => f.write_str(
                "an input whose default is a bar field lets the user pick another one, so it has \
                 no range, step or choices; leave them out",
            ),
            Self::InputLimitType {
                part,
                input,
                found,
                written,
            } => {
                let part_text = part.name();
                let article = article_of(*part);
                match (input, written) {
                    (ValueType::Risk, WrittenAs::Number) => write!(
                        f,
                        "{article} {part_text} of a risk input is a multiple of R; write `{text}R`"
                    ),
                    (ValueType::Fraction, WrittenAs::Number) => write!(
                        f,
                        "{article} {part_text} of a fraction input is a fraction; write it with \
                         `%`, as in `{text}%`"
                    ),
                    _ => write!(
                        f,
                        "{article} {part_text} of a {} input is {}; this is {found}",
                        input_name(*input),
                        TypeName::Value(*input),
                    ),
                }
            }
            Self::InputHasNoRange { input } => write_no_range(f, *input),
            Self::InputHasNoChoices { input } => {
                write!(f, "{} input has no choices", TypeName::Value(*input))
            }
            Self::DecimalsOnNonNumber { found } => write!(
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
            Self::ListChangedInItsLoop => write!(
                f,
                "`{text}` can't change inside a `for` over its own items; loop over its places with `at` \
                 instead"
            ),
            Self::ListParameterChanged => write!(
                f,
                "`{text}` is a parameter, and a function can't change a list it's passed; change a copy, as \
                 in `let copy = {text}`"
            ),
            Self::ListNotDeclared => write!(
                f,
                "`{text}` only changes a list declared with `let` or `state`, by its name; a `let` of this one \
                 is a new list, so changing it changes no other"
            ),
            Self::ForOverNonList { found } => write!(
                f,
                "`for` goes over a range, as in `0..length`, or over a list; this is {found}"
            ),
            Self::RangeEndNotNumber { found } => {
                write!(f, "the ends of a range are numbers; this is {found}")
            }
            Self::IndexNotNumber { found } => {
                write!(f, "`[…]` counts bars back with a number; this is {found}")
            }
            Self::RecordFieldsUnnamed => f.write_str(
                "`record` takes named fields, as in `record(price: high, bar: bar_index)`",
            ),
            Self::ListInRecord => f.write_str("a record's field can't hold a list"),
            Self::ListInList => f.write_str("a list can't hold lists"),
            Self::SettingInList { method, found } => write_setting(f, method, *found),
            Self::RecordWithSettingInList {
                method,
                field,
                found,
            } => write_record_with_setting(f, method, field, *found),
            Self::ListOfSettings { found } => write!(
                f,
                "a list can't hold {}, which is a setting without history",
                Articled(value_name(*found)),
            ),
            Self::ListOfRecordsWithSetting { field, found } => write!(
                f,
                "a list can't hold a record whose `{field}` is {}, which is a setting without history",
                Articled(value_name(*found)),
            ),
            Self::NotEveryPathReturns => write!(
                f,
                "`{text}` doesn't return a value on every path; end its body with a `return`"
            ),
            Self::RecordTooLarge => f.write_str(
                "a record has at most 64 fields, counting those of the records inside it",
            ),
            Self::TextTooLong { bytes } => write!(
                f,
                "this text has {} bytes written out; text can be at most 1,024 bytes",
                shown_count(*bytes)
            ),
            Self::UnknownType { suggestion } => write_unknown_type(f, text, *suggestion),
        }
    }
}

/// "each" for a choice, of which an input has several, and "the" for another part.
fn article_of(part: InputPart) -> &'static str {
    if part == InputPart::Choice {
        "each"
    } else {
        "the"
    }
}

fn write_no_range(f: &mut fmt::Formatter<'_>, input: ValueType) -> fmt::Result {
    if input == ValueType::Text {
        f.write_str(
            "a text input has no range; list its choices instead, as in `from [\"A\", \"B\"]`",
        )
    } else {
        write!(f, "{} input has no range", TypeName::Value(input))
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
        None if text == "risk" => f.write_str(
            "a parameter's type can't be `risk`, because a multiple of the stop only goes in \
             `take:` and `trail:`; pass it to `enter` there",
        ),
        None => {
            let types: Vec<&str> = TYPE_KEYWORDS
                .iter()
                .filter(|(_, ty)| *ty != ValueType::Risk)
                .map(|(name, _)| *name)
                .collect();
            write!(f, "`{text}` isn't a type; the types are {}", Listed(&types))
        }
    }
}

/// Names in backticks joined with commas and "and": "`a`, `b` and `c`".
struct Listed<'a>(&'a [&'a str]);

impl fmt::Display for Listed<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        joined(f, self.0, " and ")
    }
}

/// Names in backticks joined with commas and "or": "`long`, `short` or `all`".
struct Alternatives<'a>(&'a [&'a str]);

impl fmt::Display for Alternatives<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        joined(f, self.0, " or ")
    }
}

/// Writes `names` in backticks, with `last` before the last one and commas before the others.
fn joined(f: &mut fmt::Formatter<'_>, names: &[&str], last: &str) -> fmt::Result {
    let count = names.len();
    for (index, name) in names.iter().enumerate() {
        let joint = if index == 0 {
            ""
        } else if index.saturating_add(1) == count {
            last
        } else {
            ", "
        };
        write!(f, "{joint}`{name}`")?;
    }
    Ok(())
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
        | Operator::Negate => write!(f, "`{op}` takes numbers; this is {found}"),
        // No operand error names these; see `check_equality_sides` and `can_be_na`.
        Operator::Equal
        | Operator::NotEqual
        | Operator::Coalesce
        | Operator::IsNa
        | Operator::IsNotNa => Ok(()),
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
            "both sides of `??` have one type; the sides are {left_shown} and {right_shown}"
        )?;
    } else {
        write!(
            f,
            "`{}` compares two values of the same type; the sides are {left_shown} and \
             {right_shown}",
            operator.text()
        )?;
    }
    write_fix(f, left, right, "")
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

/// What an input of type `value` is called: "a risk input", "a number input".
const fn input_name(value: ValueType) -> &'static str {
    match value {
        ValueType::Risk => "risk",
        ValueType::Number
        | ValueType::Bool
        | ValueType::Text
        | ValueType::Color
        | ValueType::Dash
        | ValueType::PlotKind
        | ValueType::Shape
        | ValueType::Place
        | ValueType::Side
        | ValueType::Timeframe
        | ValueType::Fraction
        | ValueType::Symbol => value_name(value),
    }
}

/// The fix a mismatch of `expected` and `found` has, after "; ", if one is likely: the Pine habits
/// and the empty value for a type that can't be `na`. `text` is the value that's wrong, which a
/// fraction written out names the plain number for.
fn write_fix(
    f: &mut fmt::Formatter<'_>,
    expected: &TypeName,
    found: &TypeName,
    text: &str,
) -> fmt::Result {
    let fix = match (expected, found) {
        (TypeName::Value(ValueType::Fraction), TypeName::Value(ValueType::Number)) => {
            "write a fraction with `%`, such as `10%`"
        }
        (TypeName::Value(ValueType::Number), TypeName::Value(ValueType::Fraction)) => {
            if let Some(plain) = plain_number_of(text) {
                return write!(f, "; write it as the plain number `{plain}`");
            }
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
        | ValueType::PlotKind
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
    pub(super) const fn text(self) -> &'static str {
        match self {
            Self::If => "if",
            Self::When => "when",
            Self::For => "for",
        }
    }

    /// The statement it starts, as a message names it: "an `if`".
    pub(super) const fn statement(self) -> &'static str {
        match self {
            Self::If => "an `if`",
            Self::When => "a `when`",
            Self::For => "a `for`",
        }
    }
}

impl Operator {
    pub(super) const fn text(self) -> &'static str {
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
pub(crate) fn constant_type_name(builtin: &Builtin) -> &'static str {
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

/// The plain number a fraction written out stands for, as `0.01` for `1%`, or `None` for anything
/// else. It moves the decimal point in the text, so the number is exact.
fn plain_number_of(text: &str) -> Option<String> {
    let digits_text: String = text
        .strip_suffix('%')?
        .chars()
        .filter(|c| *c != '_')
        .collect();
    let (whole, part) = digits_text.split_once('.').unwrap_or((&digits_text, ""));
    let all_digits = |digits: &str| digits.chars().all(|c| c.is_ascii_digit());
    if whole.is_empty() || !all_digits(whole) || !all_digits(part) {
        return None;
    }
    // Two places to the left: `1.5` hundredths is `0.015`.
    let padded = alloc::format!("00{whole}");
    let point = padded.len().checked_sub(2)?;
    let (before_point, moved) = padded.split_at(point);
    let after_point = alloc::format!("{moved}{part}");
    let units = match before_point.trim_start_matches('0') {
        "" => "0",
        units => units,
    };
    match after_point.trim_end_matches('0') {
        "" => Some(String::from(units)),
        decimals => Some(alloc::format!("{units}.{decimals}")),
    }
}

#[cfg(test)]
mod tests {
    use super::plain_number_of;

    // LANGUAGE.md §7: the fix for a fraction written out names its plain number, moved exactly.
    #[test]
    fn a_fraction_written_out_has_a_plain_number() {
        let cases = [
            ("1%", Some("0.01")),
            ("50%", Some("0.5")),
            ("12.5%", Some("0.125")),
            ("150%", Some("1.5")),
            ("100%", Some("1")),
            ("1_000%", Some("10")),
            ("0.5%", Some("0.005")),
            ("0%", Some("0")),
            ("x%", None),
            ("5", None),
            ("%", None),
            (".5%", None),
            ("1.a%", None),
        ];
        for (text, plain) in cases {
            assert_eq!(plain_number_of(text).as_deref(), plain, "{text}");
        }
    }
}
