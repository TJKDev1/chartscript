//! ChartScript, a scripting language for chart indicators, alerts and strategies.
//!
//! This is the crate for a program that runs scripts, such as a chart or a backtester (ADR 0011).
//! [`Script::compile`] takes a script's text and gives a [`Script`], which runs on bars. The
//! language is described in the repository's `docs/LANGUAGE.md`.
//!
//! Not all of the language runs yet. A script that uses a part that doesn't gets an error that names
//! it.
//!
//! ```
//! use chartscript::{Bars, Drawn, Error, Pass, Script, Settings};
//!
//! let source = "\
//! chartscript 1
//! indicator \"Running total\"
//! state total = 0
//! total = total[1] + close
//! plot(total, \"Total\")
//! ";
//! let mut script = Script::compile(source, &Settings::new())?;
//!
//! let bars = Bars { close: &[2.0, 5.0], ..Bars::default() };
//! let mut totals = Vec::new();
//! for _ in bars.close {
//!     script.run(&bars, Pass::Close)?;
//!     for drawn in script.machine().drawn() {
//!         if let Drawn::Plot { value, .. } = drawn {
//!             totals.push(value);
//!         }
//!     }
//! }
//! assert_eq!(totals, [2.0, 7.0]);
//!
//! // What the user sees when a script is wrong.
//! let wrong = source.replace("+ close", "+ clse");
//! let error = Script::compile(&wrong, &Settings::new()).expect_err("`clse` isn't a name");
//! assert_eq!(
//!     error.located(&wrong).to_string(),
//!     "Line 4, column 20: `clse` isn't declared; did you mean `close`?"
//! );
//! # Ok::<(), Error>(())
//! ```
#![no_std]

extern crate alloc;

mod error;

use alloc::vec::Vec;

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::compile;

pub use chartscript_check::{CheckWarning, ScriptError};
pub use chartscript_syntax::{LineColumn, LineIndex, Span};
pub use chartscript_vm::{
    BarField, Bars, Color, ColorId, CompileError, Dash, Drawn, InputValue, Machine, Output,
    OutputKind, Paint, Pass, Place, PlotKind, Program, Role, RunError, Settings, Shape, Shown,
    Side, Value, WrittenColor,
};
pub use error::Error;

/// A compiled script, with what it carries from one bar to the next.
///
/// [`machine`](Self::machine) gives what it draws. Its page also says how a host loads history, runs
/// ticks and revises a bar.
#[derive(Clone, Debug)]
pub struct Script {
    machine: Machine,
    warnings: Vec<CheckWarning>,
    more_warnings: usize,
}

impl Script {
    /// Compiles `source`, with the values `settings` gives its inputs. Any other input has its default.
    ///
    /// # Errors
    ///
    /// [`Error::Script`] if the script has errors, and [`Error::Compile`] if a setting doesn't suit it, or
    /// it passes a limit that only its whole code shows.
    pub fn compile(source: &str, settings: &Settings) -> Result<Self, Error> {
        let tree = parse(source).map_err(|error| Error::Script {
            errors: Vec::from([ScriptError::Syntax(error)]),
            more: 0,
        })?;
        let checked = check(&tree);
        if checked.has_errors() {
            return Err(Error::Script {
                errors: checked.errors().to_vec(),
                more: checked.more_errors(),
            });
        }
        let program = compile(&checked, settings).map_err(Error::Compile)?;
        Ok(Self {
            machine: Machine::new(program),
            warnings: checked.warnings().to_vec(),
            more_warnings: checked.more_warnings(),
        })
    }

    /// Runs the script once on the bar after the last one that closed, as [`Machine::run`] says.
    ///
    /// # Errors
    ///
    /// [`Error::Run`] if the script runs out of fuel, or `bars` has no row for the bar.
    pub fn run(&mut self, bars: &Bars<'_>, pass: Pass) -> Result<(), Error> {
        self.machine.run(bars, pass).map_err(Error::Run)
    }

    /// Goes back to before the first bar, as [`Machine::restart`] says.
    pub fn restart(&mut self) {
        self.machine.restart();
    }

    /// The machine that runs it: its outputs and colours in [`Machine::program`], and what they draw on
    /// the newest bar in [`Machine::drawn`].
    #[must_use]
    pub const fn machine(&self) -> &Machine {
        &self.machine
    }

    /// What may be a mistake in the script, though it runs: the first 100, in source order.
    #[must_use]
    pub fn warnings(&self) -> &[CheckWarning] {
        &self.warnings
    }

    /// How many warnings past those were left out.
    #[must_use]
    pub const fn more_warnings(&self) -> usize {
        self.more_warnings
    }
}
