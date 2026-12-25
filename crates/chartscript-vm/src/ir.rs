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
use crate::effects::Signal;
use crate::instruction::{Instruction, Timing};
use crate::kernels::{KernelKind, MOST_LENGTHS};
use crate::missing::Missing;
use crate::outputs::Output;
use crate::program::{BarField, NameKind};
use crate::registers::{ListId, Num, Registers, Size, Text, Word};
use crate::settings::InputValue;
use crate::strategy::{AccountField, StrategyOptions};
use crate::texts::{SharedText, Template};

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
    /// What fills each global register of the `text` file.
    pub(crate) texts: Vec<Global<SharedText>>,
    /// The script's own names that hold one value, outside its blocks.
    pub(crate) names: Vec<Named>,
    /// The inputs that are constants, and the values of the account, whose history something reads, in the
    /// script's own code or in a function.
    pub(crate) input_histories: Vec<History>,
    /// The outputs, in source order, without their colours and with 0 for a number that a setting can
    /// change.
    pub(crate) outputs: Vec<Output>,
    /// The calls of built-ins that a kernel works out. They're kept apart to keep an [`Op`] small, because the
    /// walk through nested calls passes them along and has little stack.
    pub(crate) kernel_steps: Vec<KernelStep>,
    /// The calls of `value_when`, kept apart for the same reason.
    pub(crate) value_when_steps: Vec<ValueWhenStep>,
    /// How many values of each file they draw.
    pub(crate) draws: Size,
    /// The alerts and orders, in source order. Each is only in the script's own code, outside every loop that's
    /// unrolled, so the program has it once.
    pub(crate) signals: Vec<Signal>,
    /// How many values of each file they fire with.
    pub(crate) fires: Size,
    /// The texts with a `{…}`, in the order they're lowered. Every copy of the code that makes one shares it.
    pub(crate) templates: Vec<Template>,
    /// The options of the header, for a strategy.
    pub(crate) strategy: Option<StrategyOptions>,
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
    /// How many lists it declares. Its instructions number them from 0, and each copy has its own.
    pub(crate) lists: u32,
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
}

/// What a read of history reads.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ReadOf {
    /// A name of the body, an index of [`Body::histories`].
    Name(usize),
    /// An input that's a constant, or a value of the account: an index of [`Script::input_histories`].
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
    /// Decides whether the block of a `when` runs, and leaves its condition for the next bar.
    When(When),
}

/// The head of a `when`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct When {
    pub(crate) timing: Timing,
    pub(crate) condition: Word<Address>,
    /// The slot of the condition, among the body's words.
    pub(crate) slot: u32,
    /// The label after the block.
    pub(crate) done: u32,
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
/// The expander notes for each word register which colours it can hold, from the instructions that write
/// it. These steps say what the instructions don't: which registers are a name that a statement assigns
/// again, and what an `if` expression or a call can give. They keep that in *places* of the body.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ColorStep {
    /// The registers from `name` on are a new name, which has the colours of the value in them and of
    /// each [`Assign`](Self::Assign).
    Name {
        place: u32,
        name: Word<Address>,
        count: u32,
    },
    /// An assignment has just put a value in the registers of the name at the places.
    Assign {
        place: u32,
        name: Word<Address>,
        count: u32,
    },
    /// Empties the places.
    Clear { place: u32, count: u32 },
    /// Adds what the registers hold to the places.
    Add {
        place: u32,
        from: Word<Address>,
        count: u32,
    },
    /// The registers hold what's in the places.
    Recall {
        to: Word<Address>,
        place: u32,
        count: u32,
    },
}

impl ColorStep {
    /// The first register it's about, if it's about any.
    pub(crate) const fn registers(self) -> Option<Word<Address>> {
        match self {
            Self::Name { name, .. } | Self::Assign { name, .. } => Some(name),
            Self::Add { from, .. } => Some(from),
            Self::Recall { to, .. } => Some(to),
            Self::Clear { .. } => None,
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
    /// Runs the kernel of the call at this index in [`Script::kernel_steps`]. Each copy of the call has a kernel
    /// of its own.
    Kernel(usize),
    /// Runs a call of `value_when`, the one at this index in [`Script::value_when_steps`]. Each copy of the call
    /// keeps its own values.
    ValueWhen(usize),
    /// Adds the entry of a new list, and empties it or fills it with a copy.
    DeclareList(ListDeclaration),
    /// Adds an entry without items, for an `if` expression or a call that gives one of several lists.
    AddChosenEntry(ChosenEntry),
    /// Makes such an entry stand for one of the lists.
    ChooseList(ListChoice),
    /// Notes which colours a value can have.
    Colors(ColorStep),
    /// An output, whose values the instructions before it have drawn.
    Output(OutputStep),
    /// The end of the body, where a `return` goes. What it keeps from bar to bar is saved after it.
    Exit,
    /// Something the compiler can't translate yet.
    Missing(Missing),
}

/// A call of a built-in that a kernel works out.
#[derive(Clone, Copy, Debug)]
pub(crate) struct KernelStep {
    pub(crate) kind: KernelKind,
    /// Its lengths, which are constants in each copy.
    pub(crate) lengths: [Option<Num<Address>>; MOST_LENGTHS],
    /// Its `mult` or `factor`, a constant too.
    pub(crate) multiple: Option<Num<Address>>,
    /// Where its other arguments are, side by side.
    pub(crate) args: Registers<Address>,
    pub(crate) to: Registers<Address>,
}

/// A call of `value_when`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ValueWhenStep {
    /// The size of its `src`, and of what it gives.
    pub(crate) size: Size,
    /// Its `occurrence:`, a constant in each copy.
    pub(crate) occurrence: Num<Address>,
    /// Where its arguments are: the numbers of its `src`, and its `cond` followed by the words of its `src`.
    pub(crate) args: Registers<Address>,
    pub(crate) to: Registers<Address>,
}

impl Op {
    /// The size of an item of the list that the step gives, or nothing if it gives none.
    pub(crate) const fn given_item(&self) -> Size {
        if let Self::DeclareList(ListDeclaration { item, .. })
        | Self::ChooseList(ListChoice { item, .. }) = self
        {
            return *item;
        }
        Size::without_texts(0, 0)
    }
}

/// The declaration of a list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ListDeclaration {
    /// Its number among the body's lists.
    pub(crate) list: u32,
    pub(crate) starts: ListStart,
    /// The size of an item.
    pub(crate) item: Size,
    pub(crate) is_state: bool,
    /// The expression that gives it.
    pub(crate) made_at: Span,
}

/// An entry for one of several lists.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChosenEntry {
    /// Its number among the body's lists.
    pub(crate) list: u32,
    /// The size of an item of any of them.
    pub(crate) item: Size,
}

/// Makes the entry `list`, which an [`Op::AddChosenEntry`] made, stand for the list that `from` is or stands for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ListChoice {
    pub(crate) list: ListId<Address>,
    pub(crate) from: ListId<Address>,
    /// The size of an item of either.
    pub(crate) item: Size,
}

/// How a list starts where it's declared.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ListStart {
    /// Empty, with this `capacity:`, a constant in each copy of the code.
    Empty(Num<Address>),
    /// As a copy of this one.
    CopyOf(ListId<Address>),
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
///
/// The walk through nested expressions passes a value's three addresses along at every level, and has little native
/// stack. So an address takes no more than 8 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Address {
    /// A register that holds the same value for the whole run: a constant, an input or a value of
    /// the bar.
    Global(u32),
    /// One of the body's own.
    Local(u32),
    /// A register of the argument passed for a parameter. A parameter can't be assigned, and the
    /// function can't assign the caller's name either, so it needs no copy.
    Param { index: u32, place: ArgumentPlace },
    /// A register of where the body's result goes.
    Result(u32),
    /// The list with this number among the body's own. It's no register. A [`Param`](Self::Param) or a
    /// [`Result`](Self::Result) that's a list leads to an entry too.
    List(u32),
}

/// The place of a register in an argument, in a byte. An argument has at most 64 values (LANGUAGE.md §7). A place that
/// doesn't fit is kept as none, and is never cut off to one that does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArgumentPlace(u8);

impl ArgumentPlace {
    pub(crate) const FIRST: Self = Self(0);
    /// Stands for every place that doesn't fit.
    const NONE: Self = Self(u8::MAX);

    /// The place `by` registers after this one.
    fn after(self, by: u32) -> Self {
        u8::try_from(by).map_or(Self::NONE, |more| Self(self.0.saturating_add(more)))
    }

    /// How many registers of its file come before it, or `None` for a place that didn't fit.
    pub(crate) fn get(self) -> Option<u32> {
        (self != Self::NONE).then(|| self.0.into())
    }
}

impl Registers<Address> {
    /// The registers `by` places after these in each file.
    pub(crate) fn after(self, by: Size) -> Self {
        Self {
            num: Num(self.num.0.after(by.nums)),
            word: Word(self.word.0.after(by.words)),
            text: Text(self.text.0.after(by.texts)),
        }
    }
}

impl Address {
    /// The register `by` places after this one.
    pub(crate) fn after(self, by: u32) -> Self {
        match self {
            Self::Global(index) => Self::Global(index.saturating_add(by)),
            Self::Local(index) => Self::Local(index.saturating_add(by)),
            Self::Param { index, place } => Self::Param {
                index,
                place: place.after(by),
            },
            Self::Result(offset) => Self::Result(offset.saturating_add(by)),
            // A list has no parts.
            Self::List(_) => self,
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
    /// A value of a strategy's account.
    Account(AccountField),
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

#[cfg(test)]
mod tests {
    use super::{Address, ArgumentPlace};

    // The nesting test of the compiler runs out of stack soon if this grows.
    #[test]
    fn an_address_takes_8_bytes() {
        assert_eq!(size_of::<Address>(), 8);
    }

    // A place that doesn't fit is never cut off to one that does.
    #[test]
    fn a_place_in_an_argument_is_whole_or_none() {
        let first = Address::Param {
            index: 70_000,
            place: ArgumentPlace::FIRST,
        };
        for (by, more, expected) in [
            (60, 3, Some(63)),
            (254, 0, Some(254)),
            (200, 54, Some(254)),
            (255, 0, None),
            (200, 55, None),
            (256, 0, None),
            (u32::MAX, u32::MAX, None),
        ] {
            let Address::Param { index, place } = first.after(by).after(more) else {
                panic!("a parameter's");
            };
            assert_eq!(index, 70_000, "the same argument");
            assert_eq!(place.get(), expected, "{by} and {more}");
        }
    }
}
