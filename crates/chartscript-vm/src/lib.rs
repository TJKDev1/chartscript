//! ChartScript's compiler from a checked script to bytecode, and the VM that runs it
//! ([ADR 0014]).
//!
//! [`compile`] takes a script [`check`](chartscript_check::check) found no errors in, and the
//! values of its inputs, and gives a [`Program`]. It works in two stages. `lower` walks the tree once
//! and writes each function as flat code (`ir`). `expand` copies that code for every call, counts what
//! the script costs and writes the [`Program`]. So the work after the first stage is at most a fixed
//! multiple of the operations counted (ADR 0023), and those stop at [`MAX_OPERATIONS`].
//!
//! A [`Machine`] runs the program, once for each bar and for each tick of the open one. What the script
//! draws is in two parts: [`Program::outputs`] has what stays the same on every bar, and
//! [`Machine::drawn`] the values of the last run. A colour in either is a [`ColorId`], a place in
//! [`Program::colors`]. [`Machine::fired`] has the alerts and orders of the last run.
//!
//! Not all of the language is here yet: what the compiler can't translate gives
//! [`CompileErrorKind::Missing`].
//!
//! ```
//! use chartscript_check::check;
//! use chartscript_syntax::parse;
//! use chartscript_vm::{Bars, Machine, Pass, Settings, Value, compile};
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
//!
//! let mut machine = Machine::new(program);
//! let bars = Bars { close: &[2.0, 5.0], ..Bars::default() };
//! for expected in [7.0, 16.0] {
//!     machine.run(&bars, Pass::Close).expect("it has fuel to spare");
//!     let (_, x) = machine.values(source).next().expect("it has one name");
//!     assert_eq!(x, Value::Number(expected));
//! }
//! ```
//!
//! [ADR 0014]: https://github.com/TJKDev1/chartscript/blob/main/docs/adr/0014-the-vm.md
#![no_std]

extern crate alloc;

mod bars;
mod colors;
mod effects;
mod error;
mod expand;
mod instruction;
mod ir;
mod kernels;
mod lists;
mod lower;
mod machine;
mod missing;
mod outputs;
mod prices;
mod program;
mod registers;
mod settings;
mod strategy;
mod texts;
mod value_when;

use chartscript_check::{Checked, ScriptError};
use chartscript_syntax::Span;

pub use bars::Bars;
pub use colors::{Color, ColorId, MAX_COLORS, Paint, Role, WrittenColor};
pub use effects::{Amount, Effect, Entry, ExitSide, Fired};
pub use error::{Caller, CompileError, CompileErrorKind, LimitPassed, SettingError, StoragePart};
pub use machine::{Machine, Pass, RunError, RunErrorKind, UNITS_PER_RUN, Value};
pub use missing::Missing;
pub use outputs::{Dash, Drawn, Output, OutputKind, Place, PlotKind, Shape, Shown};
pub use program::{BarField, Program};
pub use settings::{InputType, InputValue, Settings, Side};
pub use strategy::{Account, StrategyOptions};

/// The most operations a script has once its calls are expanded and its loops that keep state are
/// unrolled (ADR 0014, ADR 0023).
pub const MAX_OPERATIONS: u32 = 250_000;

/// The most functions deep a call goes (ADR 0014).
pub const MAX_CALL_DEPTH: usize = 32;

/// The most bytes a script's state, history, lists and indicators take: 32 MiB (ADR 0014, "Limits checked
/// before the first bar").
pub const MAX_STORAGE: u64 = 33_554_432;

/// The bars a script keeps of a value when nothing bounds how far back it's read (ADR 0006).
pub const FALLBACK_BARS: u32 = 5_000;

/// The most colours the outputs have, added up over all of them (ADR 0023, "Colours"). A colour counts
/// once for each output that can have it.
pub const MAX_OUTPUT_COLORS: u32 = 4_096;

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
