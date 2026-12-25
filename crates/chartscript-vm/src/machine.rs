//! The VM: a program's memory, and a run of it on a bar (ADR 0014, "A run").
//!
//! [`Machine::run`] goes through the program once, for the bar after the last one that closed. A run's
//! `state`, apart from its lists, lives in registers, which it fills from what the last closed bar left. A [`Pass::Close`]
//! leaves the new values for the next bar, and adds this bar's to each ring. A [`Pass::Tick`] writes
//! none of that, so the next run starts from the same place. Only a `state` list that a tick changed has to be
//! copied back, and the change has paid for that ([`Lists`]). The first
//! bar's runs also put each `state`'s initial value in its slots, and each run writes them again.
//!
//! `Program::is_sound` proves that every register, slot and ring a program names exists, that every
//! pass of a loop pays, and so that a run ends. The machine still reads and writes through `get`,
//! with the empty value for what isn't there, so a mistake in the check can't make it panic.

mod execute;
mod firing;
mod lists;
mod memory;
mod printer;
mod texts;

use alloc::string::String;
use alloc::vec::Vec;
use core::{fmt, mem};

use chartscript_syntax::{LineIndex, Span};

use crate::bars::Bars;
use crate::colors::ColorId;
use crate::effects::Fired;
use crate::error::{Caller, grouped, write_position};
use crate::kernels::Kernel;
use crate::outputs::{Drawn, Values};
use crate::program::{BarField, Fill, NameKind, Origin, Program, callers};
use crate::settings::Side;
use crate::strategy::{Account, AccountField};
use crate::texts::MAX_TEXT_BYTES;
use firing::Firing;
use lists::Lists;
use memory::{Memory, index};
use texts::Texts;

/// The units each run of a bar gets (LANGUAGE.md §8).
pub const UNITS_PER_RUN: u32 = 1_000_000;

/// Runs a [`Program`] bar by bar, and keeps what the script carries from one bar to the next.
///
/// Every [`run`](Self::run) takes the chart's bars from the first one on:
///
/// - **Load history:** run once with [`Pass::Close`] for each closed bar. It needs no tick first.
/// - **Tick:** put the open bar's latest prices in its row, and run with [`Pass::Tick`].
/// - **Close the open bar:** put its final prices in its row, and run with [`Pass::Close`]. The
///   next run is for the bar after it.
/// - **Revise a closed bar, or add older bars:** a machine can't go back, so
///   [`restart`](Self::restart) it and load history again. Then set the live bars and the account again.
/// - **Change an input:** compile again, and load history on a new machine.
/// - **Alerts and orders:** once history is loaded, say [which bars are live](Self::set_live_from). After each
///   run, take what it [`fired`](Self::fired), and send only what's live. For a strategy, give each run
///   [the account](Self::set_account) first.
///
/// A machine reserves its memory when it's made, and a run allocates only for the texts it makes. A clone holds the same
/// and gives the same results, but it has no room reserved, so its first runs may allocate some.
///
/// ```
/// use chartscript_check::check;
/// use chartscript_syntax::parse;
/// use chartscript_vm::{
///     Bars, Color, Drawn, Machine, OutputKind, Pass, Role, RunError, Settings, WrittenColor, compile,
/// };
///
/// let source = "\
/// chartscript 1
/// indicator \"x\"
/// state total = 0
/// total = total[1] + close
/// plot(total, \"Total\")
/// ";
/// let tree = parse(source).expect("the script is under 1 MiB");
/// let program = compile(&check(&tree), &Settings::new()).expect("the script compiles");
/// let mut machine = Machine::new(program);
///
/// let run = |machine: &mut Machine, close: &[f64], pass| {
///     machine.run(&Bars { close, ..Bars::default() }, pass)
/// };
/// // What stays the same on every bar, such as a title, is there before the first run.
/// let plot = &machine.program().outputs()[0];
/// assert!(matches!(&plot.kind, OutputKind::Plot { title, .. } if title == "Total"));
///
/// // Every colour the plot can have. The host knows what `accent` looks like in its theme.
/// let colors = machine.program().colors();
/// for id in &plot.colors {
///     let place = usize::try_from(id.index()).expect("at most 256 colours");
///     assert_eq!(colors[place], Color::Written(WrittenColor::role(Role::Accent)));
/// }
///
/// // What the chart shows on the bar of the last run that finished. A run that fails leaves it.
/// let shown = |machine: &Machine| match machine.drawn().next() {
///     Some(Drawn::Plot { value, .. }) => Some(value),
///     _ => None,
/// };
/// assert_eq!(shown(&machine), None, "nothing has run");
///
/// // Two bars have closed, and the third is open.
/// let mut close = [2.0, 5.0, 4.0];
/// for _ in 0..2 {
///     if let Err(error) = run(&mut machine, &close, Pass::Close) {
///         // The script has stopped for good: the user sees why, and it isn't run again.
///         panic!("{}", error.located(source));
///     }
/// }
/// assert_eq!(shown(&machine), Some(7.0));
///
/// for price in [4.5, 3.0] {
///     close[2] = price;
///     if let Err(error) = run(&mut machine, &close, Pass::Tick) {
///         // The chart keeps showing the tick before this one, and the next tick can run.
///         println!("{}", error.located(source));
///     }
/// }
/// assert_eq!(shown(&machine), Some(10.0), "each tick starts from the last closed bar");
///
/// close[2] = 3.5;
/// run(&mut machine, &close, Pass::Close)?;
/// assert_eq!(shown(&machine), Some(10.5));
///
/// // The exchange corrects the first bar.
/// close[0] = 1.0;
/// machine.restart();
/// for _ in &close {
///     run(&mut machine, &close, Pass::Close)?;
/// }
/// assert_eq!(shown(&machine), Some(9.5));
/// # Ok::<(), RunError>(())
/// ```
#[derive(Clone, Debug)]
pub struct Machine {
    program: Program,
    nums: Memory<f64>,
    words: Memory<u32>,
    texts: Texts,
    lists: Lists,
    /// The registers that hold a value of the bar, at most one for each field, and which it is.
    bar_values: Vec<(u32, BarField)>,
    /// The same for the values of the account.
    account_values: Vec<(u32, AccountField)>,
    /// What the outputs draw: in the run in progress, and in the last one that finished.
    drawing: Values,
    drawn: Values,
    /// Whether a run has finished since the start.
    has_drawn: bool,
    /// The kernels of the program, each as the last closed bar left it. Each is `Some`, because
    /// `Program::is_sound` has started every one.
    kernels: Vec<Option<Kernel>>,
    /// How many closed bars there have been where the condition of each `value_when` held.
    times_held: Vec<usize>,
    /// Which alerts and orders have fired, and the values they last did with.
    firing: Firing,
    effects: Values,
    /// The characters of the text that the run is making. It has room for the longest.
    making: String,
    /// What a strategy reads of its account.
    account: Account,
    /// Whether the bar of the most recent run was live when the run started.
    is_live: bool,
    /// The first bar that's live, and the first that hasn't had a run.
    live_from: usize,
    untouched: usize,
    /// How many bars have closed, which is the row of the bar a run is for.
    closed: usize,
    /// The pass of the run in progress, or of the most recent one.
    pass: Pass,
    /// The units the most recent run used.
    spent: u32,
    /// How many colours runs made that the table lacks.
    missed_colors: u32,
    /// The error of a closing run, which stops the script for good, because it may have written only
    /// some of the slots and rings.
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
    /// The source of the operation it stopped at. Empty for [`RunErrorKind::NoBar`], which isn't
    /// about the script.
    pub span: Span,
    /// The calls that led there, the innermost first, if it's in a function.
    pub calls: Vec<Caller>,
    /// The bar the run was for, from 0.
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
    /// The run made a text longer than 1,024 bytes.
    TextTooLong {
        /// The bytes it would have.
        bytes: u32,
    },
    /// The bars given have no row for the bar the run is for, so nothing ran.
    NoBar,
}

/// What a name holds.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Value<'a> {
    /// A number, a fraction or a multiple of the stop. `na` is NaN.
    Number(f64),
    /// A bool.
    Bool(bool),
    /// A side.
    Side(Side),
    /// A colour, or `None` for `na`.
    Color(Option<ColorId>),
    /// A text, at most 1,024 bytes.
    Text(&'a str),
}

impl Machine {
    /// A machine for `program`, before the first bar.
    #[must_use]
    pub fn new(program: Program) -> Self {
        let registers = program.registers;
        let nums = Memory::new(registers.nums, program.slots.nums, &program.num_rings);
        let words = Memory::new(registers.words, program.slots.words, &program.word_rings);
        let texts = Texts::new(registers.texts, &program.texts);
        let lists = Lists::new(&program.lists);
        let bar_values = values_among(&program.nums, bar_field)
            .chain(values_among(&program.words, bar_field))
            .collect();
        let account_values = values_among(&program.nums, account_field)
            .chain(values_among(&program.words, account_field))
            .collect();
        let effects = Values::new(program.fires);
        let account = first_account(&program);
        let kernels = started(&program).collect();
        let times_held = program.value_whens.iter().map(|_| 0).collect();
        let values = Values::new(program.draws);
        let firing = Firing::new(program.signals.len());
        let mut machine = Self {
            program,
            nums,
            words,
            texts,
            lists,
            bar_values,
            account_values,
            drawing: values.clone(),
            drawn: values,
            has_drawn: false,
            firing,
            effects,
            making: String::with_capacity(index(MAX_TEXT_BYTES)),
            kernels,
            times_held,
            account,
            is_live: false,
            live_from: usize::MAX,
            untouched: 0,
            closed: 0,
            pass: Pass::Tick,
            spent: 0,
            missed_colors: 0,
            stopped: None,
        };
        machine.set_constants();
        machine
    }

    /// Goes back to before the first bar, as if the machine were new. It also starts a script again
    /// that an error had stopped, and forgets [which bars are live](Self::set_live_from) and the
    /// [account](Self::set_account). It allocates only what the indicators look back over.
    pub fn restart(&mut self) {
        self.nums.clear();
        self.words.clear();
        // The constants stay.
        self.texts.drop_written();
        self.lists.clear(&self.program.lists);
        self.set_constants();
        self.has_drawn = false;
        self.firing.clear();
        // The old windows go before the new ones come, so that both never take room at once.
        self.kernels.clear();
        self.kernels.extend(started(&self.program));
        self.times_held.fill(0);
        self.account = first_account(&self.program);
        self.is_live = false;
        self.live_from = usize::MAX;
        self.untouched = 0;
        self.closed = 0;
        self.pass = Pass::Tick;
        self.spent = 0;
        self.missed_colors = 0;
        self.stopped = None;
    }

    /// Puts the constants in their registers, which nothing writes after this.
    fn set_constants(&mut self) {
        for (register, fill) in (0_u32..).zip(&self.program.nums) {
            if let Fill::Constant(value) = fill {
                self.nums.set(register, *value);
            }
        }
        for (register, fill) in (0_u32..).zip(&self.program.words) {
            if let Fill::Constant(value) = fill {
                self.words.set(register, *value);
            }
        }
    }

    /// The program it runs.
    #[must_use]
    pub const fn program(&self) -> &Program {
        &self.program
    }

    /// How many bars have closed. The next run is for the bar at this row, counted from 0.
    #[must_use]
    pub const fn closed_bars(&self) -> usize {
        self.closed
    }

    /// The units the most recent run used, including those for what the script keeps from bar to bar.
    /// A run that's refused, because the script has stopped or its bar isn't there, doesn't change it.
    /// A host counts them to load history in steps (ADR 0014, "Loading history").
    #[must_use]
    pub const fn units_spent(&self) -> u32 {
        self.spent
    }

    /// Runs the script once on the bar after the last one that closed: row
    /// [`closed_bars`](Self::closed_bars) of `bars`.
    ///
    /// `bars` holds every bar from the first to this one, and the closed ones must not have changed
    /// since they were run. Later rows are ignored, so a host can pass all of history at once.
    ///
    /// # Errors
    ///
    /// A [`RunError`] if the script runs out of fuel, or makes a text that's too long. After a failed
    /// [`Pass::Tick`] the bar can run again, and the next run starts as if the tick hadn't happened. A
    /// failed [`Pass::Close`] stops the script for good: every later run gives the same error and does
    /// nothing. After either, [`drawn`](Self::drawn) still gives the last run that finished.
    /// [`values`](Self::values) mixes what the run gave before it stopped with what the run before it left. A text
    /// that the run didn't get to is empty.
    ///
    /// Also if no column of `bars` has a row for this bar. Such a run changes nothing, whichever pass
    /// it is.
    pub fn run(&mut self, bars: &Bars<'_>, pass: Pass) -> Result<(), RunError> {
        // A run that's refused fires nothing.
        self.firing.start();
        if let Some(error) = &self.stopped {
            return Err(error.clone());
        }
        if self.closed >= bars.rows() {
            return Err(RunError {
                span: Span::new(0, 0),
                calls: Vec::new(),
                bar: self.closed,
                kind: RunErrorKind::NoBar,
            });
        }
        self.pass = pass;
        self.is_live = self.closed >= self.live_from;
        self.untouched = self.closed.saturating_add(1);
        self.fill_from(bars);
        self.texts.drop_written();
        self.lists.start_run(&self.program.lists);
        let result = self.execute(bars);
        if result.is_ok() {
            // Every run gives every output its values, so what the other set holds doesn't matter.
            mem::swap(&mut self.drawing, &mut self.drawn);
            self.has_drawn = true;
        } else {
            self.firing.take_back();
        }
        if pass == Pass::Close {
            if let Err(error) = &result {
                self.stopped = Some(error.clone());
            } else {
                self.lists.close_bar(&self.program.lists);
                self.closed = self.closed.saturating_add(1);
            }
        }
        result
    }

    /// Puts the values of the bar and of the account in the registers the program reads them from. That's at
    /// most 16, however large the script is, because nothing pays for it.
    fn fill_from(&mut self, bars: &Bars<'_>) {
        for (register, field) in &self.bar_values {
            if *field == BarField::IsClosed {
                let is_closed = u32::from(self.pass == Pass::Close);
                self.words.set(*register, is_closed);
            } else {
                self.nums.set(*register, bars.num(*field, self.closed));
            }
        }
        for (register, field) in &self.account_values {
            if *field == AccountField::Side {
                self.words.set(*register, self.account.side.word());
            } else {
                self.nums.set(*register, field.num(&self.account));
            }
        }
    }

    /// The error of a run that has `left` units and reached a charge for more. It points at the
    /// operation where a run in source order would stop: the first, counting from `first_cost` in the
    /// program's costs, that `left` doesn't cover.
    fn out_of_fuel(&self, first_cost: u32, left: u32) -> RunError {
        let from = usize::try_from(first_cost).unwrap_or(usize::MAX);
        let mut needed = 0_u32;
        let stopped_at = self.program.costs.iter().skip(from).find(|cost| {
            needed = needed.saturating_add(cost.units);
            needed > left
        });
        self.no_fuel_at(stopped_at.map(|cost| cost.origin))
    }

    /// The error of a run that has no fuel left for the operation at `origin`.
    fn no_fuel_at(&self, origin: Option<Origin>) -> RunError {
        self.error_at(origin, RunErrorKind::OutOfFuel)
    }

    /// The error `kind` of the operation at `origin`, which should always be there.
    fn error_at(&self, origin: Option<Origin>, kind: RunErrorKind) -> RunError {
        RunError {
            span: origin.map_or(Span::new(0, 0), |found| found.span),
            calls: callers(&self.program.calls, origin.and_then(|found| found.call)).collect(),
            bar: self.closed,
            kind,
        }
    }

    /// Each number, bool, side, colour and text the script declares outside its blocks and functions, with its
    /// name, as the most recent run left it. If that run failed, a text it didn't get to is empty. `source`
    /// is the script that was compiled. For tests and debuggers: what a script draws comes from its outputs.
    pub fn values<'a>(
        &'a self,
        source: &'a str,
    ) -> impl Iterator<Item = (&'a str, Value<'a>)> + 'a {
        self.program.names.iter().map(move |name| {
            let value = match name.kind {
                NameKind::Number => Value::Number(self.nums.get(name.register)),
                NameKind::Bool => Value::Bool(self.words.get(name.register) != 0),
                NameKind::Side => Value::Side(Side::of_word(self.words.get(name.register))),
                NameKind::Color => Value::Color(ColorId::of_word(self.words.get(name.register))),
                NameKind::Text => Value::Text(self.texts.get(name.register)),
            };
            (name.at.text(source), value)
        })
    }

    /// How many colours the runs since the start made that aren't in [`Program::colors`]. It's 0, unless the
    /// compiler has a bug: such a colour draws nothing. For tests, which can't see that otherwise.
    #[must_use]
    pub const fn missed_colors(&self) -> u32 {
        self.missed_colors
    }

    /// What each of the program's [`outputs`](Program::outputs) draws, in the same order, on the bar of
    /// the last run that finished. A run that fails leaves it as it was, so a host can always show it.
    /// It's empty until the first run has finished, and after a [`restart`](Self::restart).
    pub fn drawn(&self) -> impl Iterator<Item = Drawn<'_>> + '_ {
        let outputs = self.program.outputs.iter().filter(|_| self.has_drawn);
        outputs.map(|output| output.drawn(&self.drawn))
    }

    /// Makes the bars from the row `row` on live (LANGUAGE.md §3). Give the number of rows loaded as history, a
    /// last bar that's still open included: the next bar to arrive is the first live one. Until a host calls
    /// this, no bar is live. A bar that has had a run while it wasn't live never becomes live.
    ///
    /// A [`restart`](Self::restart) forgets it. Every bar loaded after that is history, also one that arrived
    /// live before, so give the new number of rows, the open bar included. With the old row, what was fired
    /// since then would be live a second time, and the machine can't see that.
    pub fn set_live_from(&mut self, row: usize) {
        // A bar that's live already stays so.
        let first = row.max(self.untouched.min(self.live_from));
        self.live_from = first;
    }

    /// Gives the account that the next runs of a strategy read (BUILTINS.md §15). Set it before every run, ticks
    /// included, with the fills so far, and `pnl` and `equity` at that run's price. `position[1]` and
    /// `equity[1]` are what a bar's [`Pass::Close`] run was given.
    ///
    /// Before a host gives one, and after a [`restart`](Self::restart), it has no position, and its equity is
    /// the `capital:` of the header. If the header has none, that's `na`: set [`Account::flat`] with your own
    /// default before the first run, and again after a restart. An indicator reads none of it.
    pub const fn set_account(&mut self, account: Account) {
        self.account = account;
    }

    /// The alerts and orders that the most recent run fired, in the order it got to them. A run over history
    /// fires them too, for a backtest: send only those with [`Fired::is_live`].
    ///
    /// A run that failed or was refused fired none. After a failed [`Pass::Tick`], the bar's next run can still
    /// fire them. After a failed [`Pass::Close`] the script has stopped, and fires nothing more.
    ///
    /// ```
    /// use chartscript_check::check;
    /// use chartscript_syntax::parse;
    /// use chartscript_vm::{Bars, Effect, Machine, Pass, RunError, Settings, compile};
    ///
    /// let source = "\
    /// chartscript 1
    /// indicator \"x\"
    /// when close > 3 on tick { alert(\"Above 3\") }
    /// ";
    /// let tree = parse(source).expect("the script is under 1 MiB");
    /// let program = compile(&check(&tree), &Settings::new()).expect("the script compiles");
    /// let mut machine = Machine::new(program);
    ///
    /// // The messages to send after a run.
    /// let run = |machine: &mut Machine, close: &[f64], pass| -> Result<Vec<String>, RunError> {
    ///     machine.run(&Bars { close, ..Bars::default() }, pass)?;
    ///     let live = machine.fired().filter(|fired| fired.is_live);
    ///     Ok(live
    ///         .filter_map(|fired| match fired.effect {
    ///             Effect::Alert { message } => Some(message.to_owned()),
    ///             _ => None,
    ///         })
    ///         .collect())
    /// };
    /// let nothing: [&str; 0] = [];
    /// // One bar of history, and then two that arrive.
    /// assert_eq!(run(&mut machine, &[4.0], Pass::Close)?, nothing, "it's history");
    /// machine.set_live_from(1);
    /// assert_eq!(run(&mut machine, &[4.0, 2.0], Pass::Close)?, nothing);
    /// assert_eq!(run(&mut machine, &[4.0, 2.0, 5.0], Pass::Tick)?, ["Above 3"]);
    /// assert_eq!(run(&mut machine, &[4.0, 2.0, 6.0], Pass::Tick)?, nothing, "once a bar");
    ///
    /// // The exchange corrects the first bar. All three bars are history now, the open one too.
    /// machine.restart();
    /// let corrected = [3.5, 2.0, 6.0];
    /// for pass in [Pass::Close, Pass::Close, Pass::Tick] {
    ///     assert_eq!(run(&mut machine, &corrected, pass)?, nothing, "none is sent again");
    /// }
    /// machine.set_live_from(3);
    /// # Ok::<(), RunError>(())
    /// ```
    pub fn fired(&self) -> impl Iterator<Item = Fired<'_>> + '_ {
        self.firing.fired().filter_map(|(signal, message)| {
            let index = usize::try_from(signal).ok()?;
            let found = self.program.signals.get(index)?;
            Some(Fired {
                span: found.span,
                is_live: self.is_live,
                effect: found.effect(&self.effects, message),
            })
        })
    }
}

/// The registers among `fills`, the filled ones of a file, that a run fills with a value that `field_of`
/// picks, and which it is.
fn values_among<V, F>(
    fills: &[Fill<V>],
    field_of: impl Fn(&Fill<V>) -> Option<F>,
) -> impl Iterator<Item = (u32, F)> {
    let filled = (0_u32..).zip(fills);
    filled.filter_map(move |(register, fill)| Some((register, field_of(fill)?)))
}

const fn bar_field<V>(fill: &Fill<V>) -> Option<BarField> {
    match fill {
        Fill::Bar(field) => Some(*field),
        Fill::Constant(_) | Fill::Account(_) => None,
    }
}

const fn account_field<V>(fill: &Fill<V>) -> Option<AccountField> {
    match fill {
        Fill::Account(field) => Some(*field),
        Fill::Constant(_) | Fill::Bar(_) => None,
    }
}

/// The kernels of `program` before the first bar.
fn started(program: &Program) -> impl Iterator<Item = Option<Kernel>> + '_ {
    program.kernels.iter().map(|call| call.start().ok())
}

/// The account of the strategy `program` before its first order.
fn first_account(program: &Program) -> Account {
    let capital = program.strategy.and_then(|options| options.capital);
    Account::flat(capital.unwrap_or(chartscript_maths::NA))
}

impl RunError {
    /// The error as a user sees it, with its place in `source`, the script compiled, before the
    /// message: `Line 12, column 5: the script ran out of fuel on bar 4210; …`. One about the bars
    /// has no place.
    #[must_use]
    pub fn located<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        fmt::from_fn(move |f| {
            if self.kind != RunErrorKind::NoBar {
                let lines = LineIndex::new(source);
                write_position(f, (source, &lines), self.span, self.calls.iter().copied())?;
                f.write_str(": ")?;
            }
            self.write_message(f)
        })
    }

    fn write_message(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            RunErrorKind::OutOfFuel => write!(
                f,
                "the script ran out of fuel on bar {}; each run of a bar gets 1,000,000 units",
                self.bar
            ),
            RunErrorKind::TextTooLong { bytes } => write!(
                f,
                "this text would be {} bytes long; text can be at most 1,024 bytes",
                grouped(bytes.into())
            ),
            RunErrorKind::NoBar => write!(
                f,
                "the script can't run on bar {}, because the bars given end before it",
                self.bar
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeSet;
    use alloc::format;
    use alloc::string::{String, ToString as _};
    use alloc::vec::Vec;
    use core::fmt::Write as _;

    use chartscript_check::check;
    use chartscript_syntax::parse;

    use super::{Machine, Pass};
    use crate::colors::ColorTable;
    use crate::{Bars, Settings, compile};

    // A colour that the table lacks is a mistake in the compiler, which the tests see by this count.
    #[test]
    fn a_colour_that_is_not_in_the_table_is_counted() {
        let source = "chartscript 1\nindicator \"t\"\nlet c = fade(up, 40%)\n";
        let tree = parse(source).unwrap();
        let program = compile(&check(&tree), &Settings::new()).unwrap();
        let mut broken = Machine::new(program.clone());
        broken.program.colors = ColorTable::default();
        let bars = Bars {
            close: &[1.0, 2.0],
            ..Bars::default()
        };
        for (mut machine, missed) in [(Machine::new(program), 0), (broken, 1)] {
            machine.run(&bars, Pass::Close).unwrap();
            assert_eq!(machine.missed_colors(), missed);
            machine.run(&bars, Pass::Close).unwrap();
            assert_eq!(machine.missed_colors(), missed * 2);
            machine.restart();
            assert_eq!(machine.missed_colors(), 0);
        }
    }

    // ADR 0023: the time of a run is at most a fixed multiple of its units. So what a run does before
    // its first charge doesn't grow with the script, here with 5,000 constants it never reads and 100
    // inputs that are values of the bar.
    #[test]
    fn a_run_fills_only_the_values_of_the_bar() {
        let mut source = String::from("chartscript 1\nindicator \"t\"\n");
        for index in 0..100 {
            let field = ["close", "hl2"][index % 2];
            writeln!(source, "input i{index} = {field} \"I{index}\"").unwrap();
        }
        let inputs: Vec<String> = (0..100).map(|index| format!("i{index}")).collect();
        let constants: Vec<String> = (0..5_000).map(|number| number.to_string()).collect();
        write!(
            source,
            "let x = {}\nif close < 0 {{ x = min({}) }}\nlet done = is_closed\n",
            inputs.join(" + "),
            constants.join(", ")
        )
        .unwrap();
        let tree = parse(&source).unwrap();
        let program = compile(&check(&tree), &Settings::new()).unwrap();
        assert!(program.nums.len() > 5_000, "each constant has a register");
        let machine = Machine::new(program);
        assert_eq!(machine.bar_values.len(), 3, "`close`, `hl2`, `is_closed`");
    }

    // An order names a text register that means nothing, and here it's the one that the message of the alert was in.
    #[test]
    fn an_order_fires_without_a_text() {
        let source = "chartscript 1\nstrategy \"t\"\nwhen true {\n    alert(\"at {close}\")\n    enter(long, size: 1)\n}\n";
        let tree = parse(source).unwrap();
        let program = compile(&check(&tree), &Settings::new()).unwrap();
        let mut machine = Machine::new(program);
        let bars = Bars {
            close: &[5.0],
            ..Bars::default()
        };
        machine.run(&bars, Pass::Close).unwrap();
        let fired: Vec<(u32, &str)> = machine.firing.fired().collect();
        assert_eq!(fired, [(0, "at 5"), (1, "")]);
    }

    // ADR 0014, "Text": the registers hold at most the texts of one run. Each block here starts after more empty texts
    // than the one before it, so each bar puts its text in another register.
    #[test]
    fn the_registers_hold_the_texts_of_one_run() {
        const BLOCKS: usize = 20;
        let mut source = String::from("chartscript 1\nindicator \"t\"\nlet none = \"\"\n");
        for block in 0..BLOCKS {
            writeln!(source, "if bar_index mod {BLOCKS} == {block} {{").unwrap();
            for name in 0..block {
                writeln!(source, "let e{name} = none").unwrap();
            }
            source.push_str("let made = \"bar {bar_index}\"\n}\n");
        }
        let tree = parse(&source).unwrap();
        let program = compile(&check(&tree), &Settings::new()).unwrap();
        let mut machine = Machine::new(program);
        let close: Vec<f64> = (0..200).map(f64::from).collect();
        let bars = Bars {
            close: &close,
            ..Bars::default()
        };
        let mut used = BTreeSet::new();
        for bar in 0..close.len() {
            for pass in [Pass::Tick, Pass::Close] {
                machine.run(&bars, pass).unwrap();
                let held: Vec<(u32, &str)> = machine.texts.held().collect();
                let [(register, text)] = held.as_slice() else {
                    panic!("one text on bar {bar}, not {held:?}");
                };
                assert_eq!(*text, format!("bar {bar}"));
                used.insert(*register);
            }
        }
        assert_eq!(used.len(), BLOCKS, "each block has a register of its own");
        machine.restart();
        assert_eq!(machine.texts.held().count(), 0, "after a restart");
    }
}
