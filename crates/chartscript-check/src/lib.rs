//! ChartScript's checker: what a script means, past its syntax (ADR 0011).
//!
//! It reads the syntax tree from `chartscript-syntax` through its typed views and skips each
//! statement that holds a syntax error, so a mistake gives one error (ADR 0015). Five passes run
//! so far. [`resolve_names`] finds the declaration or [built-in](builtins) each name means, with
//! the errors LANGUAGE.md §6 lists for names. [`check_types`] then works out the type of every
//! value and checks each call's arguments against the built-ins' signatures, with the errors
//! LANGUAGE.md §7 lists for types and calls. [`check_history`] checks each read of history, of a
//! `state` and of `na`, and gives how far back each value is read (LANGUAGE.md §5).
//! [`check_placement`] checks where effects, outputs, `when`, `state` and stateful calls go, and
//! that only strategies use orders and the position, and lists what keeps state (LANGUAGE.md §8,
//! §9 and §11). [`check_constants`] checks the arguments that must be constants, such as lengths,
//! works out their values and checks the inputs passed as them (BUILTINS.md §2).
//!
//! [`check`] runs them all in order and gives one list of errors, the syntax errors and those of
//! every pass, in source order and limited to the first 100 (GRAMMAR.md §7). Its result, a
//! [`Checked`], is what a script is compiled from, once it [has no errors](Checked::has_errors).
//! The [warnings](CheckWarning) come in a list of their own.
//!
//! ```
//! use chartscript_check::{Folded, TypeKind, builtins::ValueType, check};
//! use chartscript_syntax::parse;
//!
//! let source = "chartscript 1\nindicator \"x\"\nlet fast = ema(close, 12)\nplot(fast, \"Fast\")\n";
//! let tree = parse(source).expect("the script is under 1 MiB");
//! let checked = check(&tree);
//! assert!(!checked.has_errors());
//! let names = checked.names();
//! assert_eq!(names.uses().len(), 4, "`ema`, `close`, `plot` and `fast`");
//! let fast = names.declared_by(names.declarations()[0].node).unwrap();
//! let ty = checked.types().of_declaration(fast).unwrap();
//! assert_eq!(checked.types().kind(ty), TypeKind::Value(ValueType::Number));
//! assert_eq!(checked.history().depth_of(fast), None, "nothing reads `fast[n]`");
//! assert_eq!(checked.placement().stateful_calls().len(), 1, "`ema` keeps state");
//! let length = checked.constants().values()[0].value;
//! assert_eq!(length, Folded::Number(12.0), "`ema`'s length");
//!
//! let broken = parse("chartscript 1\nindicator \"x\"\nlet fast = 1_\nplot(fats, \"Fast\")\n").unwrap();
//! let messages: Vec<String> = check(&broken)
//!     .errors()
//!     .iter()
//!     .map(|error| error.message(broken.source()).to_string())
//!     .collect();
//! assert_eq!(
//!     messages,
//!     [
//!         "a `_` in a number goes between two digits, as in `10_000`",
//!         "`fats` isn't declared; did you mean `fast`?",
//!     ]
//! );
//! ```
#![no_std]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod builtins;
mod checked;
mod constants;
mod errors;
mod history;
mod kept;
mod names;
mod placement;
mod returns;
mod types;
mod walk;
mod warnings;
mod work;
mod written;

pub use checked::{Checked, ScriptError, check};
pub use constants::{
    Constants, Folded, FoldedConstant, InputLimits, check_argument_value, check_constants,
    check_index_value,
};
pub use errors::{
    Arity, Assigned, Bound, Brackets, CheckError, CheckErrorKind, ConstantError, ConstantUse,
    Enclosing, HistoryError, InputPart, Keyword, NameKind, NeedsConstant, Operator, Passed,
    PlacementError, ScriptValue, Skipped, TypeError, TypeName, ValueFrom, WrittenAs, shown_number,
    shown_percent,
};
pub use history::{Depth, History, HistoryOf, HistoryRead, check_history};
pub use kept::ScriptText;
pub use names::{Declaration, DeclarationId, DeclarationKind, Names, Resolution, resolve_names};
pub use placement::{Placement, StatefulCall, StatefulKind, check_placement};
pub use types::{BuiltinParam, Field, Type, TypeKind, Types, check_types};
pub use warnings::{CheckWarning, CheckWarningKind, MAX_WARNINGS};
