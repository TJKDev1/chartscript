//! The VM: a program's memory, and a run of it on a bar (ADR 0014, "A run").
//!
//! [`Machine::run`] goes through the program once, for the bar after the last one that closed. A run's
//! `state` lives in registers, which it fills from what the last closed bar left. A [`Pass::Close`]
//! leaves the new values for the next bar, and adds this bar's to each series. A [`Pass::Tick`] writes
//! none of that, so the next run starts from the same place without copying anything back.
//!
//! The check of a finished program proves that every register, slot and series it names exists, that
//! every pass of a loop pays, and so that a run ends. The machine still reads and writes through
//! `get`, with the empty value for what isn't there, so a mistake there can't make it panic.

mod execute;
mod memory;

use alloc::vec::Vec;

use chartscript_syntax::{LineIndex, Span};
use core::fmt;

use crate::bars::Bars;
use crate::error::{Caller, write_position};
use crate::program::{BarField, Fill, NameKind, Program, callers};
use crate::settings::Side;
use memory::File;

/// The units each run of a bar gets (LANGUAGE.md §8).
pub const UNITS_PER_RUN: u32 = 1_000_000;

/// A program and its memory.
#[derive(Clone, Debug)]
pub struct Machine {
    program: Program,
    nums: File<f64>,
    words: File<u32>,
    /// How many bars have closed, which is the row of the bar a run is for.
    closed: usize,
    /// The pass of the run in progress, or of the last one.
    pass: Pass,
    /// The units the last run used.
    spent: u32,
    /// The error that stopped the script for good.
    stopped: Option<RunError>,
}

/// Whether a run is for a bar that's still open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Pass {
    /// The bar is open, and the run is one of any number on it.
    Tick,
    /// The bar has closed, and this is the last run on it.
    Close,
}

/// Why a run stopped, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RunError {
    /// The source of the operation it stopped at.
    pub span: Span,
    /// The calls that led there, the innermost first, if it's in a function.
    pub calls: Vec<Caller>,
    /// The bar it was on, from 0.
    pub bar: usize,
    /// What's wrong.
    pub kind: RunErrorKind,
}

/// What's wrong, for a [`RunError`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum RunErrorKind {
    /// The run used up its [`UNITS_PER_RUN`].
    OutOfFuel,
}

/// What a name holds.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Value {
    /// A number, a fraction or a multiple of the stop. `na` is NaN.
    Number(f64),
    /// A bool.
    Bool(bool),
    /// A side.
    Side(Side),
}

impl Machine {
    /// A machine for `program`, before the first bar.
    #[must_use]
    pub fn new(program: Program) -> Self {
        let registers = program.registers;
        let mut nums = File::new(registers.nums, program.slots.nums, &program.num_rings);
        let mut words = File::new(registers.words, program.slots.words, &program.word_rings);
        for (register, fill) in (0_u32..).zip(&program.nums) {
            if let Fill::Constant(value) = fill {
                nums.set(register, *value);
            }
        }
        for (register, fill) in (0_u32..).zip(&program.words) {
            if let Fill::Constant(value) = fill {
                words.set(register, *value);
            }
        }
        Self {
            program,
            nums,
            words,
            closed: 0,
            pass: Pass::Tick,
            spent: 0,
            stopped: None,
        }
    }

    /// How many bars have closed. The next run is for the bar at this row, counted from 0.
    #[must_use]
    pub const fn closed_bars(&self) -> usize {
        self.closed
    }

    /// The units of fuel the last run used, with what it paid for what the script keeps. A host counts
    /// them to load history in steps (ADR 0014, "Loading history").
    #[must_use]
    pub const fn units_spent(&self) -> u32 {
        self.spent
    }

    /// Runs the script once on the bar after the last one that closed, which is the row
    /// [`closed_bars`](Self::closed_bars) of `bars`.
    ///
    /// # Errors
    ///
    /// A [`RunError`] if the script runs out of fuel. In a tick, nothing the run did counts, and the
    /// bar can run again. In a bar's last run it stops the script for good, and every later run
    /// gives the same error (ADR 0014, "Running out").
    pub fn run(&mut self, bars: &Bars<'_>, pass: Pass) -> Result<(), RunError> {
        if let Some(error) = &self.stopped {
            return Err(error.clone());
        }
        self.pass = pass;
        self.fill_from(bars);
        let result = self.execute(bars);
        if pass == Pass::Close {
            if let Err(error) = &result {
                self.stopped = Some(error.clone());
            } else {
                self.closed = self.closed.saturating_add(1);
            }
        }
        result
    }

    /// Puts the bar's values in the registers the program reads them from.
    fn fill_from(&mut self, bars: &Bars<'_>) {
        for (register, fill) in (0_u32..).zip(&self.program.nums) {
            if let Fill::Bar(field) = fill {
                self.nums.set(register, bars.num(*field, self.closed));
            }
        }
        for (register, fill) in (0_u32..).zip(&self.program.words) {
            if let Fill::Bar(BarField::IsClosed) = fill {
                self.words
                    .set(register, u32::from(self.pass == Pass::Close));
            }
        }
    }

    /// The error of a run that has `left` units, where the operations from the cost `costs` on need
    /// more: at the first of them it can't pay for, as a run in source order would stop.
    fn out_of_fuel(&self, costs: u32, left: u32) -> RunError {
        let from = usize::try_from(costs).unwrap_or(usize::MAX);
        let mut spent = 0_u32;
        let stopped_at = self.program.costs.iter().skip(from).find(|cost| {
            spent = spent.saturating_add(cost.units);
            spent > left
        });
        let origin = stopped_at.map(|cost| cost.origin);
        RunError {
            span: origin.map_or(Span::new(0, 0), |found| found.span),
            calls: callers(&self.program.calls, origin.and_then(|found| found.call)).collect(),
            bar: self.closed,
            kind: RunErrorKind::OutOfFuel,
        }
    }

    /// The numbers, bools and sides of the script's own `let`s and `state`s, outside its blocks and
    /// functions, as the last run left them, with their names in `source`, the script compiled. For
    /// tests and debuggers: what a script draws comes from its outputs.
    pub fn values<'a>(&'a self, source: &'a str) -> impl Iterator<Item = (&'a str, Value)> + 'a {
        self.program.names.iter().map(move |name| {
            let value = match name.kind {
                NameKind::Number => Value::Number(self.nums.get(name.register)),
                NameKind::Bool => Value::Bool(self.words.get(name.register) != 0),
                NameKind::Side => Value::Side(Side::of_word(self.words.get(name.register))),
            };
            (name.at.text(source), value)
        })
    }
}

impl RunError {
    /// The error as a user sees it, with its place in `source`, the script compiled, before the
    /// message: `Line 12, column 5: the script ran out of fuel on bar 4210; …`.
    #[must_use]
    pub fn located<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        fmt::from_fn(move |f| {
            let lines = LineIndex::new(source);
            write_position(f, (source, &lines), self.span, self.calls.iter().copied())?;
            match self.kind {
                RunErrorKind::OutOfFuel => write!(
                    f,
                    ": the script ran out of fuel on bar {}; each run of a bar gets 1,000,000 units",
                    self.bar
                ),
            }
        })
    }
}
