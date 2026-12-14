//! ChartScript's checker: what a script means, past its syntax (ADR 0011).
//!
//! It reads the syntax tree from `chartscript-syntax` through its typed views and skips each
//! statement that holds a syntax error, so a mistake gives one error (ADR 0015). Two passes run so
//! far. [`resolve_names`] finds the declaration or [built-in](builtins) each name means, with the
//! errors LANGUAGE.md §6 lists for names. [`check_types`] then works out the type of every value
//! and checks each call's arguments against the built-ins' signatures, with the errors
//! LANGUAGE.md §7 lists for types and calls. Later passes check history and `na`, where each
//! statement may go, and constants (#16 to #18).
//!
//! ```
//! use chartscript_check::{TypeKind, builtins::ValueType, check_types, resolve_names};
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
//! ```
#![no_std]

extern crate alloc;

pub mod builtins;
mod errors;
mod names;
mod types;

pub use errors::{
    Arity, CheckError, CheckErrorKind, InputPart, Keyword, NameKind, Operator, ScriptValue,
    TypeError, TypeName, WrittenAs,
};
pub use names::{Declaration, DeclarationId, DeclarationKind, Names, Resolution, resolve_names};
pub use types::{Field, Type, TypeKind, Types, check_types};
