//! ChartScript's checker: what a script means, past its syntax (ADR 0011).
//!
//! It reads the syntax tree from `chartscript-syntax` through its typed views and skips each
//! statement that holds a syntax error, so a mistake gives one error (ADR 0015). This first part
//! resolves names: [`resolve_names`] finds the declaration or [built-in](builtins) each name
//! means, and the errors LANGUAGE.md §6 lists for names. Later passes check types, history and
//! `na`, where each statement may go, and constants (#15 to #18).
//!
//! ```
//! use chartscript_check::{Resolution, resolve_names};
//! use chartscript_syntax::parse;
//!
//! let source = "chartscript 1\nindicator \"x\"\nlet fast = ema(close, 12)\nplot(fast, \"Fast\")\n";
//! let tree = parse(source).expect("the script is under 1 MiB");
//! let names = resolve_names(&tree);
//! assert!(names.errors().is_empty());
//! let resolved: Vec<Resolution> = names.uses().iter().map(|(_, resolution)| *resolution).collect();
//! assert_eq!(resolved.len(), 4, "`ema`, `close`, `plot` and `fast`");
//! ```
#![no_std]

extern crate alloc;

pub mod builtins;
mod errors;
mod names;
mod types;

pub use errors::{CheckError, CheckErrorKind, NameKind, ScriptValue, TypeName};
pub use names::{Declaration, DeclarationId, DeclarationKind, Names, Resolution, resolve_names};
