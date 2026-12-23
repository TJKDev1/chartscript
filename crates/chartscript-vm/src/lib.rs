//! ChartScript's compiler from a checked script to bytecode, and the VM that runs it
//! ([ADR 0014]).
//!
//! [`compile`] takes a script [`check`](chartscript_check::check) found no errors in, and the
//! values of its inputs, and gives a [`Program`]. It works in two steps. The first walks the tree
//! once and writes each function as flat code with addresses of its own. The second copies that
//! code for every call, because a call is expanded in place, and counts what the script costs as
//! it goes (ADR 0023). So the work after the first step is at most a fixed multiple of the
//! operations counted, and those stop at [`MAX_OPERATIONS`].
//!
//! The VM isn't here yet (#20), and neither is all of the language: what the compiler can't
//! translate gives [`CompileErrorKind::Missing`].
//!
//! ```
//! use chartscript_check::check;
//! use chartscript_syntax::parse;
//! use chartscript_vm::{Settings, compile};
//!
//! let source = "chartscript 1\nindicator \"x\"\ninput n = 3 \"N\"\nlet x = close * n + 1\n";
//! let tree = parse(source).expect("the script is under 1 MiB");
//! let checked = check(&tree);
//! let program = compile(&checked, &Settings::new()).expect("the script compiles");
//! assert_eq!(program.operations(), 3, "`*`, `+` and `let`");
//! assert_eq!(
//!     program.listing().to_string(),
//!     "n0 = close\nn1 = 3\nn2 = 1\n\
//!      0: charge 3\n1: multiply n4, n0, n1\n2: add n3, n4, n2\n"
//! );
//! ```
//!
//! [ADR 0014]: https://github.com/TJKDev1/chartscript/blob/main/docs/adr/0014-the-vm.md
#![no_std]

extern crate alloc;

mod error;
mod expand;
mod instruction;
mod ir;
mod lower;
mod missing;
mod prices;
mod program;
mod registers;
mod settings;

use chartscript_check::{Checked, ScriptError};
use chartscript_syntax::Span;

pub use error::{Caller, CompileError, CompileErrorKind, LimitPassed, SettingError, Storage};
pub use missing::Missing;
pub use program::{BarField, Program};
pub use settings::{InputValue, Settings};

/// The most operations a script has once its calls are expanded and its loops that keep state are
/// unrolled (ADR 0014, ADR 0023).
pub const MAX_OPERATIONS: u32 = 250_000;

/// The most functions deep a call goes (ADR 0014).
pub const MAX_CALL_DEPTH: usize = 32;

/// The most bytes a script keeps from bar to bar: 32 MiB (ADR 0014, "Limits checked before the first
/// bar").
pub const MAX_STORAGE: u64 = 33_554_432;

/// The bars a series keeps when the compiler can't bound how far back it's read (ADR 0006).
pub const FALLBACK_BARS: u32 = 5_000;

/// Compiles `checked`, with the values `settings` gives its inputs.
///
/// # Errors
///
/// A [`CompileError`] if the script has errors, a setting doesn't suit its input, a constant that
/// depends on the settings or on a function's arguments is out of its range, the script passes a
/// limit of ADR 0014, or it uses something the compiler can't translate yet. It's the first one in
/// the order the script runs, because a limit ends the work.
pub fn compile(checked: &Checked<'_>, settings: &Settings) -> Result<Program, CompileError> {
    if checked.has_errors() {
        let span = checked
            .errors()
            .first()
            .map_or(Span::new(0, 0), ScriptError::span);
        return Err(CompileError::new(span, CompileErrorKind::ScriptHasErrors));
    }
    let script = lower::lower(checked)?;
    expand::expand(&script, settings)
}
