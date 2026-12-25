//! The compiled script: instructions, and what the VM needs to run them (ADR 0014).

mod check;

use alloc::string::String;
use alloc::vec::Vec;
use core::{fmt, iter};

use chartscript_maths::Shortest;
use chartscript_syntax::{LineIndex, Span};

use crate::colors::{Color, ColorTable};
use crate::effects::Signal;
use crate::error::{Caller, write_position};
use crate::instruction::{Final, ListUse};
use crate::kernels::{Kernel, KernelCall};
use crate::lists::List;
use crate::outputs::Output;
use crate::prices;
use crate::registers::Size;
use crate::strategy::{AccountField, StrategyOptions};
use crate::texts::{SharedText, Template};
use crate::value_when::ValueWhenCall;

/// A script compiled for one set of settings. It doesn't change once it's made.
///
/// A run pays for what the script keeps, fills the first registers of each file, and goes from the
/// first instruction to past the last. It meets each `state`'s start and save, and each ring's keep,
/// once. The keeps and then the saves stand at the end of the body that declares the names, because
/// later code uses its registers again.
#[derive(Clone, Debug)]
pub struct Program {
    pub(crate) instructions: Vec<Final>,
    /// The operations each charge pays for, in the order they run.
    pub(crate) costs: Vec<Cost>,
    /// Every call expanded, which the costs point into.
    pub(crate) calls: Vec<CallSite>,
    /// What fills the first registers of the `num` file. No instruction writes them.
    pub(crate) nums: Vec<Fill<f64>>,
    /// What fills the first registers of the `word` file. No instruction writes them.
    pub(crate) words: Vec<Fill<u32>>,
    /// The texts that the script writes out, which are in the first registers of the `text` file. No instruction
    /// writes them.
    pub(crate) texts: Vec<SharedText>,
    /// The script's own names that hold one value, in source order.
    pub(crate) names: Vec<Name>,
    /// The outputs, in source order.
    pub(crate) outputs: Vec<Output>,
    /// How many values of each file a run gives the outputs.
    pub(crate) draws: Size,
    /// The alerts and orders, in source order.
    pub(crate) signals: Vec<Signal>,
    /// How many values of each file they fire with.
    pub(crate) fires: Size,
    /// The texts that runs print.
    pub(crate) templates: Vec<Template>,
    /// The options of the header, for a strategy.
    pub(crate) strategy: Option<StrategyOptions>,
    /// Every colour the script can make.
    pub(crate) colors: ColorTable,
    /// The registers of each file, those filled included.
    pub(crate) registers: Size,
    /// The slots of each file, which hold what the last closed bar left of each `state`. A run works
    /// on its `state` in registers, and only one that closes the bar writes the slots, apart from the
    /// first bar's runs, which put the initial values there. So a tick leaves nothing to undo.
    pub(crate) slots: Size,
    /// The rings of numbers.
    pub(crate) num_rings: Vec<Ring>,
    /// The rings of words.
    pub(crate) word_rings: Vec<Ring>,
    /// The lists.
    pub(crate) lists: Vec<List>,
    /// What each run pays first, for what the script keeps from bar to bar.
    pub(crate) keeping: u32,
    pub(crate) operations: u32,
    /// The kernels, one for each copy of a call.
    pub(crate) kernels: Vec<KernelCall>,
    /// What the calls of `value_when` keep, one for each copy.
    pub(crate) value_whens: Vec<ValueWhenCall>,
}

/// What fills a register before the first instruction of a run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Fill<V> {
    Constant(V),
    Bar(BarField),
    Account(AccountField),
}

/// A `let` or a `state` of the script's own code that holds one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Name {
    /// The name in its declaration.
    pub(crate) at: Span,
    pub(crate) kind: NameKind,
    /// Its register, in the `num` file for a number, the `text` file for a text and the `word` file for the rest.
    pub(crate) register: u32,
}

/// What a [`Name`] holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameKind {
    Number,
    Bool,
    Side,
    Color,
    Text,
}

/// Where values that are read and kept together have those of earlier bars. All the rings of a file
/// share one array, one after another. In it, the ring's value `v` of the bar `t` is at
/// `start + v * bars + t mod bars`. The ring of a `value_when` counts only the closed bars where its condition
/// held, so `t` and `bars` are in those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ring {
    /// Its first place in that array.
    pub(crate) start: u32,
    /// How many bars it holds. 0 if nothing reads an earlier bar, or if it's a `state` read at most
    /// one bar back, whose slot has that value.
    pub(crate) bars: u32,
    /// How many values it holds of each.
    pub(crate) count: u32,
    /// The slot of its first value, if this is the history of a `state`.
    pub(crate) state: Option<u32>,
}

/// Where a cost or a call comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    pub(crate) span: Span,
    /// The call it was expanded from, an index of [`Program::calls`], or `None` in the script's
    /// own code.
    pub(crate) call: Option<u32>,
}

/// What an operation costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cost {
    pub(crate) units: u32,
    pub(crate) origin: Origin,
}

/// A call that was expanded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CallSite {
    /// The function's name in its declaration.
    pub(crate) function: Span,
    /// Where it's called.
    pub(crate) origin: Origin,
}

/// The calls something was expanded from, the innermost first, for one expanded from `call`.
pub(crate) fn callers(calls: &[CallSite], call: Option<u32>) -> impl Iterator<Item = Caller> + '_ {
    let site = |index: Option<u32>| calls.get(usize::try_from(index?).ok()?).copied();
    iter::successors(site(call), move |found| site(found.origin.call)).map(|found| Caller {
        function: found.function,
        at: found.origin.span,
    })
}

/// A value of the bar (BUILTINS.md §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum BarField {
    /// `open`
    Open,
    /// `high`
    High,
    /// `low`
    Low,
    /// `close`
    Close,
    /// `volume`
    Volume,
    /// `hl2`
    Hl2,
    /// `hlc3`
    Hlc3,
    /// `ohlc4`
    Ohlc4,
    /// `time`
    Time,
    /// `bar_index`
    BarIndex,
    /// `is_closed`, the one that's a bool.
    IsClosed,
}

/// Each field and its name.
const BAR_FIELDS: [(BarField, &str); 11] = [
    (BarField::Open, "open"),
    (BarField::High, "high"),
    (BarField::Low, "low"),
    (BarField::Close, "close"),
    (BarField::Volume, "volume"),
    (BarField::Hl2, "hl2"),
    (BarField::Hlc3, "hlc3"),
    (BarField::Ohlc4, "ohlc4"),
    (BarField::Time, "time"),
    (BarField::BarIndex, "bar_index"),
    (BarField::IsClosed, "is_closed"),
];

impl BarField {
    /// Whether an input can be this field: a price or the volume (LANGUAGE.md §6).
    #[must_use]
    pub const fn is_column(self) -> bool {
        match self {
            Self::Open
            | Self::High
            | Self::Low
            | Self::Close
            | Self::Volume
            | Self::Hl2
            | Self::Hlc3
            | Self::Ohlc4 => true,
            Self::Time | Self::BarIndex | Self::IsClosed => false,
        }
    }

    /// The field a script calls `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        BAR_FIELDS
            .iter()
            .find(|(_, field_name)| *field_name == name)
            .map(|(field, _)| *field)
    }

    /// The field's name.
    #[must_use]
    pub fn name(self) -> &'static str {
        BAR_FIELDS
            .iter()
            .find(|(field, _)| *field == self)
            .map_or("", |(_, name)| *name)
    }
}

impl Program {
    /// How many operations the script has with its calls expanded and its loops that keep state
    /// unrolled, at most [`MAX_OPERATIONS`](crate::MAX_OPERATIONS).
    #[must_use]
    pub const fn operations(&self) -> u32 {
        self.operations
    }

    /// What the script draws, in source order (BUILTINS.md §13).
    #[must_use]
    pub fn outputs(&self) -> &[Output] {
        &self.outputs
    }

    /// The units that the operations cost and that don't count as operations: the lengths of the windows
    /// (ADR 0023).
    pub(crate) fn extra_units(&self) -> u32 {
        let kernels = self.kernels.iter().map(|call| call.extra_units());
        kernels.fold(0, u32::saturating_add)
    }

    /// The operations that no run pays for: the copy of one item for each instruction that gives a list (ADR 0023).
    pub(crate) fn unpaid_operations(&self) -> u32 {
        let given = self.instructions.iter().filter_map(|instruction| {
            let (ListUse::Declare { list, .. } | ListUse::Choose { list, .. }) =
                instruction.list_use()?
            else {
                return None;
            };
            let index = usize::try_from(list.0).ok()?;
            Some(prices::copying(self.lists.get(index)?.item().values()))
        });
        given.fold(0, u32::saturating_add)
    }

    /// The options of the script's header if it's a strategy, and `None` for an indicator.
    #[must_use]
    pub const fn strategy(&self) -> Option<StrategyOptions> {
        self.strategy
    }

    /// Every colour the script can make, each once (ADR 0027). A [`ColorId`](crate::ColorId) is a place
    /// in this list. The two colours of a `mix` come before it, so a host can work out the list from the
    /// front.
    #[must_use]
    pub fn colors(&self) -> &[Color] {
        self.colors.colors()
    }

    /// The units each run pays before its first instruction, for the `state` and the history the
    /// script keeps from bar to bar (LANGUAGE.md §8).
    #[must_use]
    pub const fn units_for_keeping(&self) -> u32 {
        self.keeping
    }

    /// The bytes the program, its registers and the values its outputs draw take, at most 192 for each
    /// operation (ADR 0023). The characters of texts and the outputs' colours aren't counted: the source's
    /// length, a run's fuel and [`MAX_OUTPUT_COLORS`](crate::MAX_OUTPUT_COLORS) bound them.
    #[must_use]
    pub fn size_in_bytes(&self) -> usize {
        // A machine keeps what the outputs draw in the run in progress and in the last one.
        let files = [
            (self.draws.nums, size_of::<[f64; 2]>()),
            (self.draws.words, size_of::<[u32; 2]>()),
            (self.fires.nums, size_of::<f64>()),
            (self.fires.words, size_of::<u32>()),
        ];
        let values = files.map(|(count, size)| {
            usize::try_from(count)
                .unwrap_or(usize::MAX)
                .saturating_mul(size)
        });
        [
            usize::try_from(self.registers.register_bytes()).unwrap_or(usize::MAX),
            size_of_val(self.instructions.as_slice()),
            size_of_val(self.costs.as_slice()),
            size_of_val(self.calls.as_slice()),
            size_of_val(self.nums.as_slice()),
            size_of_val(self.words.as_slice()),
            size_of_val(self.texts.as_slice()),
            size_of_val(self.names.as_slice()),
            size_of_val(self.outputs.as_slice()),
            size_of_val(self.signals.as_slice()),
            size_of_val(self.kernels.as_slice()),
            size_of_val(self.value_whens.as_slice()),
            // How many bars each has had where its condition held.
            self.value_whens.len().saturating_mul(size_of::<usize>()),
            self.kernels
                .len()
                .saturating_mul(size_of::<Option<Kernel>>()),
            // The bar it last fired on, and its place in the list of what a run fired, without the characters.
            self.signals
                .len()
                .saturating_mul(size_of::<(Option<usize>, u32, String)>()),
            size_of_val(self.templates.as_slice()),
            self.templates.iter().fold(0, |total, template| {
                total.saturating_add(size_of_val(template.pieces.as_slice()))
            }),
            size_of_val(self.lists.as_slice()),
            // What the machine holds of each: two numbers for the items it has now, two for those saved, its capacity, its
            // flag, the list it stands for and the run that chose it, and its place among those changed.
            self.lists.len().saturating_mul(size_of::<[u32; 9]>()),
            size_of_val(self.num_rings.as_slice()),
            size_of_val(self.word_rings.as_slice()),
        ]
        .into_iter()
        .chain(values)
        .fold(0, usize::saturating_add)
    }

    /// The program as text, for tests and for reading: a line for each register that's filled
    /// before a run, one for each ring with the bars it keeps, one for each kernel with its lengths and its `mult`
    /// or `factor` (`k0: bbands 20 x2`), one for each `value_when` with its `occurrence` and its rings
    /// (`m0: value_when 3 hn0 hw0`), one for each entry among its lists, with how many items it has room for and how many
    /// numbers and words an item has (`l0: state 50 of 2n 1w`), one for each text that a run prints, with what it prints
    /// in it (`p0: "C {num:2} {bool}"`), and then one for each instruction, with its index. An entry that stands for one
    /// of several lists says how many items the largest has room for (`l1: chosen 50 of 2n 1w`). `n0` is a register of the
    /// `num` file, `sn0` a slot of `state` in it and `hn0` a ring, and `w0`, `sw0` and `hw0` are those of the
    /// `word` file. `t0` is a register of the `text` file.
    #[must_use]
    pub fn listing(&self) -> impl fmt::Display + '_ {
        fmt::from_fn(move |f| {
            for (index, fill) in self.nums.iter().enumerate() {
                match fill {
                    Fill::Constant(value) => writeln!(f, "n{index} = {}", Shortest::new(*value))?,
                    Fill::Bar(field) => writeln!(f, "n{index} = {}", field.name())?,
                    Fill::Account(field) => writeln!(f, "n{index} = {}", field.name())?,
                }
            }
            for (index, fill) in self.words.iter().enumerate() {
                match fill {
                    Fill::Constant(value) => writeln!(f, "w{index} = {value}")?,
                    Fill::Bar(field) => writeln!(f, "w{index} = {}", field.name())?,
                    Fill::Account(field) => writeln!(f, "w{index} = {}", field.name())?,
                }
            }
            for (index, text) in self.texts.iter().enumerate() {
                writeln!(f, "t{index} = \"{}\"", text.as_str().escape_debug())?;
            }
            write_rings(f, 'n', &self.num_rings)?;
            write_rings(f, 'w', &self.word_rings)?;
            for (index, kernel) in self.kernels.iter().enumerate() {
                write!(f, "k{index}: {}", kernel.kind.name())?;
                for length in kernel.own_lengths() {
                    write!(f, " {length}")?;
                }
                if let Some(multiple) = kernel.multiple {
                    write!(f, " x{}", Shortest::new(multiple))?;
                }
                writeln!(f)?;
            }
            for (index, call) in self.value_whens.iter().enumerate() {
                write!(f, "m{index}: value_when {}", call.occurrence)?;
                if let Some(ring) = call.nums {
                    write!(f, " hn{ring}")?;
                }
                if let Some(ring) = call.words {
                    write!(f, " hw{ring}")?;
                }
                writeln!(f)?;
            }
            for (index, list) in self.lists.iter().enumerate() {
                writeln!(f, "l{index}: {list}")?;
            }
            for (index, template) in self.templates.iter().enumerate() {
                writeln!(f, "p{index}: {template}")?;
            }
            for (index, instruction) in self.instructions.iter().enumerate() {
                writeln!(f, "{index}: {instruction}")?;
            }
            Ok(())
        })
    }

    /// What each operation costs, in the order they stand in the program: a line for each, with
    /// its place in `source`, the script compiled, and its units (LANGUAGE.md §8).
    #[must_use]
    pub fn costs<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        let lines = LineIndex::new(source);
        fmt::from_fn(move |f| {
            for cost in &self.costs {
                let calls = callers(&self.calls, cost.origin.call);
                write_position(f, (source, &lines), cost.origin.span, calls)?;
                writeln!(f, ": {}", cost.units)?;
            }
            Ok(())
        })
    }
}

/// Writes a line of the listing for each ring of the file `file`: `hn0: 3 bars`, with how many values
/// it holds of each if it's more than one, and its slot if it's a `state`'s.
fn write_rings(f: &mut fmt::Formatter<'_>, file: char, rings: &[Ring]) -> fmt::Result {
    for (index, ring) in rings.iter().enumerate() {
        write!(f, "h{file}{index}: {} bars", ring.bars)?;
        if ring.count > 1 {
            write!(f, ", {} values", ring.count)?;
        }
        if let Some(slot) = ring.state {
            write!(f, " of s{file}{slot}")?;
        }
        writeln!(f)?;
    }
    Ok(())
}
