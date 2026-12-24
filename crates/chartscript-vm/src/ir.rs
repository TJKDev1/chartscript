//! A script as flat code: what [`lower`](crate::lower) makes from the checked tree, once for each
//! function, and [`expand`](crate::expand) copies for each call.
//!
//! The code is a list of steps in the order they run, and addresses registers by [`Address`]. It's
//! flat because calls go 32 deep and a tree 773, so walking trees through nested calls would need
//! more native stack than the plugin has.

use alloc::string::String;
use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Param, ValueType};
use chartscript_maths::RangeEnd;
use chartscript_syntax::Span;

use crate::colors::WrittenColor;
use crate::instruction::Instruction;
use crate::missing::Missing;
use crate::outputs::Output;
use crate::program::{BarField, NameKind};
use crate::registers::{Num, Registers, Size, Word};
use crate::settings::InputValue;

/// A script, ready to expand.
#[derive(Clone, Debug)]
pub(crate) struct Script {
    /// The script's own code first, and then each function something calls.
    pub(crate) bodies: Vec<Body>,
    /// Every input, in source order.
    pub(crate) inputs: Vec<Input>,
    /// What fills each global register of the `num` file.
    pub(crate) nums: Vec<Global<f64>>,
    /// What fills each global register of the `word` file.
    pub(crate) words: Vec<Global<u32>>,
    /// The numbers, bools and sides of the script's own names, outside its blocks.
    pub(crate) names: Vec<Named>,
    /// The inputs whose history something reads, in the script's own code or in a function.
    pub(crate) input_histories: Vec<History>,
    /// The outputs, in source order, without their colours and with 0 for a number that a setting can
    /// change.
    pub(crate) outputs: Vec<Output>,
    /// How many values of each file they draw.
    pub(crate) draws: Size,
}

/// A name of the script's own code that holds one value.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Named {
    /// The name in its declaration.
    pub(crate) at: Span,
    pub(crate) kind: NameKind,
    pub(crate) value: Registers<Address>,
}

/// The code of the script itself or of one function.
#[derive(Clone, Debug, Default)]
pub(crate) struct Body {
    /// The function's name in its declaration, or `None` for the script itself.
    pub(crate) name: Option<Span>,
    pub(crate) steps: Vec<Step>,
    /// The arguments of the calls in it, one after another.
    pub(crate) args: Vec<Registers<Address>>,
    /// How many labels it has outside unrolled loops.
    pub(crate) labels: u32,
    /// How many slots its `state`s take. Each copy has its own.
    pub(crate) state: Size,
    /// Its names whose history something reads. Each copy keeps its own.
    pub(crate) histories: Vec<History>,
    /// How many places its [`ColorStep`]s use.
    pub(crate) color_places: u32,
}

/// A name or an input whose history is read.
#[derive(Clone, Copy, Debug)]
pub(crate) struct History {
    /// Where its value of this bar is.
    pub(crate) now: Registers<Address>,
    /// Its first slot in each file, among the body's, if it's a `state`.
    pub(crate) state: Option<Size>,
}

/// A read of history: `size` values from `offset` on in a value, `back` bars ago.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HistoryRead {
    pub(crate) of: ReadOf,
    pub(crate) offset: Size,
    pub(crate) size: Size,
    pub(crate) back: Num<Address>,
    pub(crate) to: Registers<Address>,
    /// The places of the colours that the words read can have at the end of a run, if those aren't the
    /// ones they have here.
    pub(crate) end: Option<u32>,
}

/// What a read of history reads.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ReadOf {
    /// A name of the body, an index of [`Body::histories`].
    Name(usize),
    /// An input that's a constant, an index of [`Script::input_histories`].
    Input(usize),
    /// A bar field the user picked for an input, an index of [`Script::inputs`].
    Column(usize),
    /// A value of the bar.
    Bar(BarField),
    /// A value worked out just before, which each copy of the read keeps for itself.
    Computed(Registers<Address>),
}

/// What a step does with what lasts from bar to bar.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Lasting {
    /// Starts a `state` with this value on the first bar, and with what the last closed bar left on
    /// every other.
    Start(State, Registers<Address>),
    /// Leaves the value of a `state` for the next bar.
    Save(State),
    /// Reads history.
    Read(HistoryRead),
    /// Keeps this bar's value of the history at this index of [`Body::histories`].
    Keep(usize),
}

/// A `state` of a body.
#[derive(Clone, Copy, Debug)]
pub(crate) struct State {
    /// Its first slot in each file, among the body's.
    pub(crate) slot: Size,
    pub(crate) size: Size,
    pub(crate) variable: Registers<Address>,
}

/// What a step says about the colours a value can have (ADR 0027). It runs nothing.
///
/// The expander follows the code in the order it's written, and notes for each word register which
/// colours it can hold. That's enough for a value that's worked out and used, but not for a name that a
/// statement assigns again: which assignments reach a read depends on the ways through the code. So the
/// lowered code keeps the colours of such a name in *places*, a new one for each assignment and
/// wherever ways meet.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ColorStep {
    /// The registers hold what's in the places.
    Recall {
        to: Word<Address>,
        place: u32,
        count: u32,
    },
    /// The places get what the registers hold.
    Note {
        place: u32,
        from: Word<Address>,
        count: u32,
    },
    /// Empties the places.
    Clear { place: u32, count: u32 },
    /// Starts the places of the colours that a name whose history is read has at the end of a run.
    Keep { place: u32, count: u32 },
    /// Adds what the registers hold to the places.
    Add {
        place: u32,
        from: Word<Address>,
        count: u32,
    },
    /// Copies places.
    Copy { place: u32, from: u32, count: u32 },
    /// Adds what's in the places from `with` on.
    Join { place: u32, with: u32, count: u32 },
    /// Before the first pass of the loop at the step's span, whose passes can add to the places.
    Repeat { place: u32, count: u32 },
    /// At the end of a pass, or of a run for places that were kept: adds what's in the places from `end`
    /// on, also for the code before this that a later pass or a later bar runs.
    Again { place: u32, end: u32, count: u32 },
}

impl ColorStep {
    /// The first register it's about, if it's about any.
    pub(crate) const fn registers(self) -> Option<Word<Address>> {
        match self {
            Self::Recall { to, .. } => Some(to),
            Self::Note { from, .. } | Self::Add { from, .. } => Some(from),
            Self::Clear { .. }
            | Self::Keep { .. }
            | Self::Copy { .. }
            | Self::Join { .. }
            | Self::Repeat { .. }
            | Self::Again { .. } => None,
        }
    }
}

/// One step of a [`Body`]: what it costs, where it comes from, and what it does after paying.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Step {
    pub(crate) units: u32,
    pub(crate) at: Span,
    pub(crate) op: Op,
}

/// What a [`Step`] does.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Op {
    /// Nothing but cost its units, such as a `let` whose value was worked out in place.
    Pay,
    /// Runs an instruction.
    Run(Instruction<Address, Target>),
    /// Marks the start of a loop, where the jump at its end goes back to.
    LoopStart(u32),
    /// Marks where the jumps before it to this label go. If there are none, it does nothing.
    Label(u32),
    /// Runs the body of a function.
    Call(Call),
    /// Runs the steps up to the loop's [`Op::UnrolledEnd`] once for each pass, one copy each.
    Unrolled(UnrolledLoop),
    /// The end of an unrolled loop's steps.
    UnrolledEnd,
    /// Checks a constant that depends on the settings or on a function's arguments
    /// (BUILTINS.md §2).
    CheckConstant {
        value: Num<Address>,
        builtin: &'static Builtin,
        param: &'static Param,
    },
    /// Checks a constant index, `n` in `x[n]`, that depends on them.
    CheckIndex(Num<Address>),
    /// Forgets which numbers are in these registers: a name that a statement assigns again, or a
    /// value that an `if` or a call chose.
    Forget(Num<Address>, u32),
    /// Starts, reads or keeps what lasts from bar to bar.
    Lasting(Lasting),
    /// Notes which colours a value can have.
    Colors(ColorStep),
    /// An output, whose values the instructions before it have drawn.
    Output(OutputStep),
    /// The end of the body, where a `return` goes. What it keeps from bar to bar is saved after it.
    Exit,
    /// Something the compiler can't translate yet.
    Missing(Missing),
}

/// What an output's step adds to the [`Output`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct OutputStep {
    /// An index of [`Script::outputs`].
    pub(crate) index: usize,
    pub(crate) color: Word<Address>,
    /// Its price or its offset, if it has one.
    pub(crate) constant: Option<Num<Address>>,
}

/// A call of a function.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Call {
    /// The function's body, an index of [`Script::bodies`].
    pub(crate) body: usize,
    /// Its first argument, an index of [`Body::args`].
    pub(crate) first_arg: usize,
    /// How many arguments it has.
    pub(crate) args: usize,
    /// Where what it returns goes.
    pub(crate) result: Registers<Address>,
    /// The caller's registers in use, which the function's own come after.
    pub(crate) in_use: Size,
}

/// A loop that gets a copy of its body for each pass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct UnrolledLoop {
    pub(crate) variable: Num<Address>,
    pub(crate) from: Num<Address>,
    pub(crate) last: Num<Address>,
    pub(crate) range_end: RangeEnd,
    /// The step of its [`Op::UnrolledEnd`].
    pub(crate) end_step: usize,
    /// How many labels its body has, counted from 0 for the loop itself.
    pub(crate) labels: u32,
}

/// A register, as a body's own code addresses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Address {
    /// A register that holds the same value for the whole run: a constant, an input or a value of
    /// the bar.
    Global(u32),
    /// One of the body's own.
    Local(u32),
    /// A register of the argument passed for a parameter. A parameter can't be assigned, and the
    /// function can't assign the caller's name either, so it needs no copy.
    Param { index: u32, offset: u32 },
    /// A register of where the body's result goes.
    Result(u32),
}

impl Address {
    /// The register `by` places after this one.
    pub(crate) const fn after(self, by: u32) -> Self {
        match self {
            Self::Global(index) => Self::Global(index.saturating_add(by)),
            Self::Local(index) => Self::Local(index.saturating_add(by)),
            Self::Param { index, offset } => Self::Param {
                index,
                offset: offset.saturating_add(by),
            },
            Self::Result(offset) => Self::Result(offset.saturating_add(by)),
        }
    }
}

/// Where a jump goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// To a label of the same body, or of the same unrolled loop.
    Label(u32),
    /// To the end of the body, for a `return`.
    Exit,
}

/// What a global register holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Global<V> {
    Constant(V),
    /// The value of the input at this index of [`Script::inputs`].
    Input(usize),
    Bar(BarField),
    /// A colour the script writes, whose word is known once the colour table is made. Only the `word`
    /// file has these.
    Color(WrittenColor),
}

/// An input, and what its declaration says about its value.
#[derive(Clone, Debug)]
pub(crate) struct Input {
    /// Its name, and where the declaration has it.
    pub(crate) name: String,
    pub(crate) at: Span,
    pub(crate) kind: InputKind,
}

/// The type of an input, its default and the values it takes.
#[derive(Clone, Debug)]
pub(crate) enum InputKind {
    /// A number, a fraction or a multiple of the stop.
    Number {
        /// A number, a fraction or a multiple of the stop.
        ty: ValueType,
        default: f64,
        /// Its `from … to`, both ends included.
        range: Option<(f64, f64)>,
        /// The values it may have, if the declaration lists them.
        choices: Vec<f64>,
    },
    /// A bar field the user picks, for a default such as `close`.
    Column { default: BarField },
    /// Any other type that's a word: a bool, a side, a colour, a dash and so on.
    Word { default: InputValue },
    /// A type the compiler can't translate yet.
    Missing(ValueType),
}
