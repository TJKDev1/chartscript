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
//! §9 and §11). [`check_constants`] checks the arguments that
//! must be constants, such as lengths, works out their values and checks the inputs passed as
//! them (BUILTINS.md §2).
//!
//! ```
//! use chartscript_check::{
//!     Folded, TypeKind, builtins::ValueType, check_constants, check_history, check_placement,
//!     check_types, resolve_names,
//! };
//! use chartscript_syntax::parse;
//!
//! let source = "chartscript 1\nindicator \"x\"\nlet fast = ema(close, 12)\nplot(fast, \"Fast\")\n";
//! let tree = parse(source).expect("the script is under 1 MiB");
//! let names = resolve_names(&tree);
//! assert!(names.errors().is_empty());
//! assert_eq!(names.uses().len(), 4, "`ema`, `close`, `plot` and `fast`");
//! let types = check_types(&tree, &names);
//! assert!(types.errors().is_empty());
//! let fast = names.declared_by(names.declarations()[0].node).unwrap();
//! let ty = types.of_declaration(fast).unwrap();
//! assert_eq!(types.kind(ty), TypeKind::Value(ValueType::Number));
//! let history = check_history(&tree, &names, &types);
//! assert!(history.errors().is_empty());
//! assert_eq!(history.depth_of(fast), None, "nothing reads `fast[n]`");
//! let placement = check_placement(&tree, &names, &history);
//! assert!(placement.errors().is_empty());
//! assert_eq!(placement.stateful_calls().len(), 1, "`ema` keeps state");
//! let constants = check_constants(&tree, &names, &types, &history, &placement);
//! assert!(constants.errors().is_empty());
//! assert_eq!(constants.values()[0].value, Folded::Number(12.0), "`ema`'s length");
//! ```
#![no_std]

extern crate alloc;

pub mod builtins;
mod constants;
mod errors;
mod history;
mod names;
mod placement;
mod types;
mod written;

pub use constants::{Constants, Folded, FoldedConstant, InputLimits, check_constants};
pub use errors::{
    Arity, Assigned, Brackets, CheckError, CheckErrorKind, ConstantError, ConstantUse, Enclosing,
    HistoryError, InputPart, Keyword, NameKind, NeedsConstant, Operator, Passed, PlacementError,
    ScriptValue, Skipped, TypeError, TypeName, ValueFrom, WrittenAs,
};
pub use history::{Depth, History, HistoryOf, HistoryRead, check_history};
pub use names::{Declaration, DeclarationId, DeclarationKind, Names, Resolution, resolve_names};
pub use placement::{Placement, StatefulCall, StatefulKind, check_placement};
pub use types::{Field, Type, TypeKind, Types, check_types};
