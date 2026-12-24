//! ChartScript, a scripting language for chart indicators, alerts and strategies.
//!
//! This is the crate for a program that runs scripts, such as a chart or a backtester.
//! [`Script::compile`] takes a script's text and gives a [`Script`], which runs on bars. The language
//! is described in [LANGUAGE.md].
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
//! let total = |script: &Script| match script.machine().drawn().next() {
//!     Some(Drawn::Plot { value, .. }) => value,
//!     _ => panic!("the script has one plot"),
//! };
//!
//! // Two bars of history, then the open bar: a tick at 1, and one at 4.
//! let mut close = vec![2.0, 5.0];
//! for _ in 0..2 {
//!     script.run(&Bars { close: &close, ..Bars::default() }, Pass::Close)?;
//! }
//! assert_eq!(total(&script), 7.0);
//! close.push(1.0);
//! script.run(&Bars { close: &close, ..Bars::default() }, Pass::Tick)?;
//! assert_eq!(total(&script), 8.0);
//! close[2] = 4.0;
//! script.run(&Bars { close: &close, ..Bars::default() }, Pass::Tick)?;
//! assert_eq!(total(&script), 11.0, "each tick starts from the last closed bar");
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
//!
//! [LANGUAGE.md]: https://github.com/TJKDev1/chartscript/blob/main/docs/LANGUAGE.md
#![no_std]

extern crate alloc;

mod error;

use alloc::vec::Vec;
use core::fmt;

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::compile;

pub use chartscript_check::{
    CheckError, CheckErrorKind, CheckWarning, CheckWarningKind, ScriptError,
};
pub use chartscript_syntax::{LineColumn, LineIndex, Span, SyntaxError, SyntaxErrorKind};
pub use chartscript_vm::{
    BarField, Bars, Caller, Color, ColorId, CompileError, CompileErrorKind, Dash, Drawn, InputType,
    InputValue, LimitPassed, MAX_COLORS, Machine, Missing, Output, OutputKind, Paint, Pass, Place,
    PlotKind, Program, Role, RunError, RunErrorKind, SettingError, Settings, Shape, Shown, Side,
    StoragePart, UNITS_PER_RUN, Value, WrittenColor,
};
pub use error::Error;

/// A compiled script, with what it carries from one bar to the next.
///
/// Every [`run`](Self::run) takes the bars from the first one on, and runs the script on the next bar
/// that hasn't closed. [`machine`](Self::machine) gives what it drew.
///
/// - **Load history:** run once with [`Pass::Close`] for each closed bar.
/// - **A new price on the open bar:** put it in the last row, and run with [`Pass::Tick`].
/// - **The open bar closes:** put its final prices in the row, and run with [`Pass::Close`].
/// - **A closed bar changes, or older bars are added:** [`restart`](Self::restart), and load history
///   again.
/// - **An input changes:** compile again, and load history.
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
    /// [`Error::Script`] if the script has errors. [`Error::Compile`] if a setting doesn't suit its input,
    /// the script uses a part of the language that doesn't run yet, or it's too large once its functions
    /// and loops are expanded.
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

    /// Runs the script once on the bar after the last one that closed. `bars` holds every bar from the
    /// first to this one, and the closed ones must not have changed since they were run. Later rows are
    /// ignored.
    ///
    /// # Errors
    ///
    /// [`Error::Run`] if the script runs out of fuel, or `bars` has no row for the bar. After a failed
    /// [`Pass::Tick`] the script can run again. A script that runs out of fuel on a [`Pass::Close`] has
    /// stopped: every later run gives the same error until [`restart`](Self::restart). The last bar drawn
    /// stays in [`Machine::drawn`].
    pub fn run(&mut self, bars: &Bars<'_>, pass: Pass) -> Result<(), Error> {
        self.machine.run(bars, pass).map_err(Error::Run)
    }

    /// Goes back to before the first bar, as if the script had just been compiled.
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

    /// The warnings as a user sees them, each on a line of its own with its place in `source`, the
    /// script's text: `Line 5, column 6: …`. With more than 100, a last line says how many more there are.
    /// Empty if there are none.
    #[must_use]
    pub fn located_warnings<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        fmt::from_fn(move |f| {
            let lines = self
                .warnings
                .iter()
                .map(|found| (found.span, found.message(source)));
            error::write_lines(f, lines, (self.more_warnings, "warning"), source)
        })
    }

    /// How many warnings past those were left out.
    #[must_use]
    pub const fn more_warnings(&self) -> usize {
        self.more_warnings
    }
}
