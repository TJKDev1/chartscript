//! The VM's instructions (ADR 0014, "Instructions").
//!
//! An instruction reads and writes registers, addressed by `P`, and jumps to a `T`. A function's
//! own code addresses them its own way, and the program by index ([`Final`]), so
//! [`relocated`](Instruction::relocated) is all a copy of the code needs.

use core::fmt;

use chartscript_maths::{RangeEnd, Shortest};

use crate::kernels::KernelKind;
use crate::lists::ListChange;
use crate::machine::Pass;
use crate::program::BarField;
use crate::registers::{ListId, Num, PackedNum, PackedSize, Registers, Size, Text, Textless, Word};

/// An instruction of a [`Program`](crate::Program).
pub(crate) type Final = Instruction<u32, u32>;

/// One instruction of the VM.
///
/// The compiler finds every match a new variant needs. In `Constants::note`, decide whether its result
/// can be a constant. One that takes units besides those of its charge has two more places that the compiler
/// can't find: it has to be in [`pays_as_it_runs`](Self::pays_as_it_runs), and `Machine::step_and_pay` has to run it.
/// If one of them lacks it, it does nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Instruction<P, T> {
    /// Takes the price of its whole stretch from the run's fuel. A stretch goes from one jump, label or instruction
    /// that [pays as it runs](Self::pays_as_it_runs) to the next. So once it's paid for, only such an instruction at
    /// its end can stop the run. The charge stands where the first cost arises, so a copy that costs nothing by
    /// itself can come before it. The program's costs from `costs` on say which operations it pays for.
    Charge { units: u32, costs: u32 },
    /// `to = op(x)`
    Unary { op: UnaryOp, to: Num<P>, x: Num<P> },
    /// `to = op(a, b)`
    Binary {
        op: BinaryOp,
        to: Num<P>,
        a: Num<P>,
        b: Num<P>,
    },
    /// `to = op(a, b)`, a bool.
    Compare {
        op: Comparison,
        to: Word<P>,
        a: Num<P>,
        b: Num<P>,
    },
    /// Whether two words are the same, or aren't.
    CompareWords {
        op: Equality,
        to: Word<P>,
        a: Word<P>,
        b: Word<P>,
    },
    /// `x is na`
    IsNa { to: Word<P>, x: Num<P> },
    /// `not x`
    Not { to: Word<P>, x: Word<P> },
    /// Copies `count` numbers that sit side by side.
    CopyNums {
        to: Num<P>,
        from: Num<P>,
        count: u32,
    },
    /// Copies `count` words that sit side by side.
    CopyWords {
        to: Word<P>,
        from: Word<P>,
        count: u32,
    },
    /// Copies `count` texts that sit side by side.
    CopyTexts {
        to: Text<P>,
        from: Text<P>,
        count: u32,
    },
    /// Sets the variable of one pass of an unrolled loop.
    SetNum { to: Num<P>, value: PackedNum },
    /// Goes on at `target`.
    Jump { target: T },
    /// Goes on at `target` if `condition` is `is`.
    JumpIf {
        condition: Word<P>,
        is: bool,
        target: T,
    },
    /// Works out how many passes a loop over a range makes, before its first. `counter` is two
    /// words: the passes made, set to 0, and that count.
    RangeStart {
        counter: Word<P>,
        from: Num<P>,
        last: Num<P>,
        range_end: RangeEnd,
    },
    /// Sets `variable` for the next pass of the loop, or goes on at `done` when there is none.
    RangeNext {
        counter: Word<P>,
        variable: Num<P>,
        from: Num<P>,
        done: T,
    },
    /// Sets `count` registers from `to` on to a `state`'s value at the start of the bar, which is what
    /// its slots hold. On the first bar, a tick included, `first` goes into the slots before that.
    StartNums {
        to: Num<P>,
        first: Num<P>,
        slot: u32,
        count: u32,
    },
    /// The same for words.
    StartWords {
        to: Word<P>,
        first: Word<P>,
        slot: u32,
        count: u32,
    },
    /// Writes `count` numbers of `state` to its slots, if this run closes the bar. It comes after the
    /// `state`'s keep.
    SaveNums { slot: u32, from: Num<P>, count: u32 },
    /// The same for words.
    SaveWords {
        slot: u32,
        from: Word<P>,
        count: u32,
    },
    /// Reads `count` values that share the ring `ring`, from the ring's value `value` on, `back` bars
    /// ago, with `back` rounded down:
    ///
    /// - 0 gives the registers from `now` on, as they are at this point of the run.
    /// - `na`, below 0, or more than the ring keeps gives the empty value. A `state` whose ring has 0
    ///   bars still keeps 1, in its slot.
    /// - For a `state`, 1 gives its slot, and on the first bar so does any larger number it keeps.
    /// - Anything else reads the ring. For a bar before the first, that gives the initial value of a
    ///   `state`, which its first keep fills the ring with, and the empty value of anything else.
    ///
    /// With `keep`, it then keeps the values at `now`, as [`KeepNums`](Self::KeepNums) does, unless the
    /// ring has 0 bars: they were worked out for this read alone.
    NumHistory {
        to: Num<P>,
        now: Num<P>,
        ring: u32,
        value: u8,
        count: u8,
        back: Num<P>,
        keep: bool,
    },
    /// The same for words.
    WordHistory {
        to: Word<P>,
        now: Word<P>,
        ring: u32,
        value: u8,
        count: u8,
        back: Num<P>,
        keep: bool,
    },
    /// Writes this bar's values into the ring `ring`, all `count` of them, if this run closes the bar.
    /// A ring of 0 bars has none of these.
    /// On the first bar, the ring of a `state` is filled with its initial value first, from its slots.
    /// Every read of a value comes before its keep.
    KeepNums { ring: u32, from: Num<P>, count: u32 },
    /// The same for words.
    KeepWords {
        ring: u32,
        from: Word<P>,
        count: u32,
    },
    /// A number of the bar `back` bars ago, with `back` rounded down; 0 is this bar. A `back` that's
    /// `na`, below 0 or before the first bar gives the empty value. It reads the node's inputs, so
    /// nothing limits how far back it goes.
    BarNum {
        to: Num<P>,
        field: BarField,
        back: Num<P>,
    },
    /// Whether the bar `back` bars ago has closed, with `back` as for [`BarNum`](Self::BarNum).
    IsClosed { to: Word<P>, back: Num<P> },
    /// Whether two colours are the same, or aren't. `na` is the same as nothing (ADR 0005).
    CompareColors {
        op: Equality,
        to: Word<P>,
        a: Word<P>,
        b: Word<P>,
    },
    /// `a ?? b`, of colours.
    CoalesceColors { to: Word<P>, a: Word<P>, b: Word<P> },
    /// `fade(x, opacity)`, found in the colour table.
    Fade {
        to: Word<P>,
        x: Word<P>,
        opacity: Num<P>,
    },
    /// `mix(a, b, share)`, found in the colour table.
    Mix {
        to: Word<P>,
        a: Word<P>,
        b: Word<P>,
        share: Num<P>,
    },
    /// Gives an output a number, at `place` among all of theirs.
    DrawNum { place: u32, from: Num<P> },
    /// Gives an output a word.
    DrawWord { place: u32, from: Word<P> },
    /// Runs the kernel `kernel`, which is of this `kind`, and puts what it gives in the registers from `to` on.
    /// Its arguments are side by side from `args` on. It keeps something only if this run closes the bar.
    Kernel {
        kind: KernelKind,
        kernel: u32,
        to: Textless<P>,
        args: Textless<P>,
    },
    /// Runs the `value_when` at the index `call` among the program's. Its condition is the first word at `args`,
    /// and the `words` words of its `src` come right after it. The `nums` numbers of its `src` start at the first
    /// number of `args`. What it gives goes to `to`. It keeps something only if the condition holds and this run
    /// closes the bar.
    ValueWhen {
        call: u32,
        nums: u8,
        words: u8,
        to: Textless<P>,
        args: Textless<P>,
    },
    /// `tr()`, the true range of the bar (BUILTINS.md §8). It reads the node's inputs, as [`BarNum`](Self::BarNum)
    /// does.
    TrueRange { to: Num<P> },
    /// Empties `list` where it's declared, unless it's a `state`.
    DeclareList { list: ListId<P> },
    /// Declares `list` as a copy of `from`, with that list's capacity. A `state` list takes the copy on the first bar
    /// only, and keeps its own items after that. The instruction pays for the items itself before it copies any, on
    /// every run.
    CopyList { list: ListId<P>, from: ListId<P> },
    /// Makes the entry `list` stand for the list that `from` is or stands for.
    ChooseList { list: ListId<P>, from: ListId<P> },
    /// Changes `list`, at `place` for a [`ListChange::Set`] or a [`ListChange::Remove`]. A
    /// [`ListChange::Push`] or a [`ListChange::Set`] gives it an item, whose `nums` numbers and `words` words are
    /// side by side at `item`. A `place` is rounded down, and one that isn't in the list changes nothing. Its charge
    /// leaves out what depends on how many items there are: the instruction pays for that itself, before it does
    /// anything.
    ChangeList {
        change: ListChange,
        list: ListId<P>,
        place: Num<P>,
        item: Registers<P>,
        nums: u8,
        words: u8,
    },
    /// Puts part of the item at `place` of `list` in the registers from `to` on, with `place` as for
    /// [`ChangeList`](Self::ChangeList): `nums` of its numbers from `first.0` on, and `words` of its words from
    /// `first.1` on. A place that isn't in the list gives empty values.
    ListAt {
        to: Registers<P>,
        list: ListId<P>,
        place: Num<P>,
        first: (u8, u8),
        nums: u8,
        words: u8,
    },
    /// `to = list.size()`
    ListSize { to: Num<P>, list: ListId<P> },
    /// Puts the next item of a loop over `list` in the registers from `to` on, `nums` numbers and `words` words, or
    /// goes on at `done` when there is none. `counter` is how many passes there have been, which starts at 0.
    ListNext {
        counter: Word<P>,
        list: ListId<P>,
        to: Registers<P>,
        nums: u8,
        words: u8,
        done: T,
    },
    /// Goes on at `done` unless the block of a `when` runs, which `timing` decides from its condition,
    /// what that was on the last closed bar, and the pass. A run that closes the bar then writes the
    /// condition in the slot `slot`.
    When {
        timing: Timing,
        condition: Word<P>,
        slot: u32,
        done: T,
    },
    /// Makes the text of the template at `template` among the program's. It prints `size` values, side by side in
    /// each file from `from` on, and puts the text in the first text register there. Its charge doesn't include the
    /// bytes: the instruction pays for those itself, as it makes them.
    Print {
        template: u32,
        from: Registers<P>,
        size: PackedSize,
    },
    /// `to = a + b`, of texts. Its charge doesn't include the bytes: the instruction pays for those itself, before it
    /// makes the text.
    JoinTexts { to: Text<P>, a: Text<P>, b: Text<P> },
    /// Whether two texts are the same, or aren't. Its charge doesn't include the bytes: before it compares, the
    /// instruction pays for as many as the shorter text has, also when the two share their characters.
    CompareTexts {
        op: Equality,
        to: Word<P>,
        a: Text<P>,
        b: Text<P>,
    },
    /// Fires the alert or the order at `signal` among the program's, unless it has fired on this bar. It
    /// takes `size` values, side by side in each file from `from` on.
    Fire {
        signal: u32,
        from: Registers<P>,
        size: PackedSize,
    },
}

/// When the block of a `when` runs (LANGUAGE.md §8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Timing {
    /// `on close`, or nothing.
    Close,
    /// `on tick`
    Tick,
    /// `on every bar`
    EveryBar,
    /// `on every tick`
    EveryTick,
}

impl Timing {
    /// Whether the block runs on a pass where the condition is `holds`, and was `held` on the last closed
    /// bar (ADR 0014, "`when`, alerts and orders").
    pub(crate) fn runs(self, pass: Pass, holds: bool, held: bool) -> bool {
        let (is_every, is_on_tick) = match self {
            Self::Close => (false, false),
            Self::Tick => (false, true),
            Self::EveryBar => (true, false),
            Self::EveryTick => (true, true),
        };
        holds && (is_every || !held) && (is_on_tick || pass == Pass::Close)
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Close => "close",
            Self::Tick => "tick",
            Self::EveryBar => "every_bar",
            Self::EveryTick => "every_tick",
        }
    }
}

/// How many words a loop over a range keeps in its `counter`.
pub(crate) const RANGE_COUNTER_WORDS: u32 = 2;

/// An operator or a built-in on one number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnaryOp {
    Negate,
    Abs,
    Floor,
    Ceil,
    Sqrt,
    /// `log(x)`, the natural logarithm.
    Log,
    /// `exp(x)`
    Exp,
}

/// An operator or a built-in on two numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Remainder,
    Min,
    Max,
    /// `round(a, b)`
    Round,
    /// `pow(a, b)`
    Power,
    /// `a ?? b`
    Coalesce,
}

/// A comparison of two numbers. `a > b` is `b < a`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Comparison {
    Less,
    LessOrEqual,
    Equal,
    NotEqual,
}

/// `==` or `!=`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Equality {
    Equal,
    NotEqual,
}

/// Registers an instruction uses, side by side from `first`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Use<P> {
    pub(crate) file: File,
    pub(crate) first: P,
    pub(crate) count: u32,
    pub(crate) access: Access,
}

/// A register file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum File {
    Num,
    Word,
    Text,
}

/// Whether an instruction reads a register or writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Write,
}

/// What an instruction does with a list.
#[derive(Clone, Copy, Debug)]
pub(crate) enum ListUse<P> {
    /// Declares it, as a copy of `from` if that's given.
    Declare {
        list: ListId<P>,
        from: Option<ListId<P>>,
    },
    /// Makes the entry stand for `from`.
    Choose { list: ListId<P>, from: ListId<P> },
    /// Changes it, with an item of this size if the change has one.
    Change { list: ListId<P>, item: Option<Size> },
    /// Reads it. `end` is where the values it reads of an item end, in each file.
    Read { list: ListId<P>, end: Size },
}

impl<P: Copy, T: Copy> Instruction<P, T> {
    /// The same instruction with each register, list and jump target addressed anew.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per instruction, each with nothing but its own operands"
    )]
    pub(crate) fn relocated<Q, U>(
        self,
        register_at: impl Fn(File, P) -> Q,
        list_at: impl Fn(P) -> Q,
        target_at: impl Fn(T) -> U,
    ) -> Instruction<Q, U> {
        let num = |place: Num<P>| Num(register_at(File::Num, place.0));
        let word = |place: Word<P>| Word(register_at(File::Word, place.0));
        let text = |place: Text<P>| Text(register_at(File::Text, place.0));
        let entry = |place: ListId<P>| ListId(list_at(place.0));
        let registers = |place: Registers<P>| Registers {
            num: num(place.num),
            word: word(place.word),
            text: text(place.text),
        };
        let textless = |place: Textless<P>| Textless {
            num: num(place.num),
            word: word(place.word),
        };
        match self {
            Self::Charge { units, costs } => Instruction::Charge { units, costs },
            Self::Unary { op, to, x } => Instruction::Unary {
                op,
                to: num(to),
                x: num(x),
            },
            Self::Binary { op, to, a, b } => Instruction::Binary {
                op,
                to: num(to),
                a: num(a),
                b: num(b),
            },
            Self::Compare { op, to, a, b } => Instruction::Compare {
                op,
                to: word(to),
                a: num(a),
                b: num(b),
            },
            Self::CompareWords { op, to, a, b } => Instruction::CompareWords {
                op,
                to: word(to),
                a: word(a),
                b: word(b),
            },
            Self::IsNa { to, x } => Instruction::IsNa {
                to: word(to),
                x: num(x),
            },
            Self::Not { to, x } => Instruction::Not {
                to: word(to),
                x: word(x),
            },
            Self::CopyNums { to, from, count } => Instruction::CopyNums {
                to: num(to),
                from: num(from),
                count,
            },
            Self::CopyWords { to, from, count } => Instruction::CopyWords {
                to: word(to),
                from: word(from),
                count,
            },
            Self::CopyTexts { to, from, count } => Instruction::CopyTexts {
                to: text(to),
                from: text(from),
                count,
            },
            Self::SetNum { to, value } => Instruction::SetNum { to: num(to), value },
            Self::Jump { target } => Instruction::Jump {
                target: target_at(target),
            },
            Self::JumpIf {
                condition,
                is,
                target,
            } => Instruction::JumpIf {
                condition: word(condition),
                is,
                target: target_at(target),
            },
            Self::RangeStart {
                counter,
                from,
                last,
                range_end,
            } => Instruction::RangeStart {
                counter: word(counter),
                from: num(from),
                last: num(last),
                range_end,
            },
            Self::RangeNext {
                counter,
                variable,
                from,
                done,
            } => Instruction::RangeNext {
                counter: word(counter),
                variable: num(variable),
                from: num(from),
                done: target_at(done),
            },
            Self::StartNums {
                to,
                first,
                slot,
                count,
            } => Instruction::StartNums {
                to: num(to),
                first: num(first),
                slot,
                count,
            },
            Self::StartWords {
                to,
                first,
                slot,
                count,
            } => Instruction::StartWords {
                to: word(to),
                first: word(first),
                slot,
                count,
            },
            Self::SaveNums { slot, from, count } => Instruction::SaveNums {
                slot,
                from: num(from),
                count,
            },
            Self::SaveWords { slot, from, count } => Instruction::SaveWords {
                slot,
                from: word(from),
                count,
            },
            Self::NumHistory {
                to,
                now,
                ring,
                value,
                count,
                back,
                keep,
            } => Instruction::NumHistory {
                to: num(to),
                now: num(now),
                ring,
                value,
                count,
                back: num(back),
                keep,
            },
            Self::WordHistory {
                to,
                now,
                ring,
                value,
                count,
                back,
                keep,
            } => Instruction::WordHistory {
                to: word(to),
                now: word(now),
                ring,
                value,
                count,
                back: num(back),
                keep,
            },
            Self::KeepNums { ring, from, count } => Instruction::KeepNums {
                ring,
                from: num(from),
                count,
            },
            Self::KeepWords { ring, from, count } => Instruction::KeepWords {
                ring,
                from: word(from),
                count,
            },
            Self::BarNum { to, field, back } => Instruction::BarNum {
                to: num(to),
                field,
                back: num(back),
            },
            Self::IsClosed { to, back } => Instruction::IsClosed {
                to: word(to),
                back: num(back),
            },
            Self::CompareColors { op, to, a, b } => Instruction::CompareColors {
                op,
                to: word(to),
                a: word(a),
                b: word(b),
            },
            Self::CoalesceColors { to, a, b } => Instruction::CoalesceColors {
                to: word(to),
                a: word(a),
                b: word(b),
            },
            Self::Fade { to, x, opacity } => Instruction::Fade {
                to: word(to),
                x: word(x),
                opacity: num(opacity),
            },
            Self::Mix { to, a, b, share } => Instruction::Mix {
                to: word(to),
                a: word(a),
                b: word(b),
                share: num(share),
            },
            Self::DrawNum { place, from } => Instruction::DrawNum {
                place,
                from: num(from),
            },
            Self::DrawWord { place, from } => Instruction::DrawWord {
                place,
                from: word(from),
            },
            Self::TrueRange { to } => Instruction::TrueRange { to: num(to) },
            Self::ValueWhen {
                call,
                nums,
                words,
                to,
                args,
            } => Instruction::ValueWhen {
                call,
                nums,
                words,
                to: textless(to),
                args: textless(args),
            },
            Self::Kernel {
                kind,
                kernel,
                to,
                args,
            } => Instruction::Kernel {
                kind,
                kernel,
                to: textless(to),
                args: textless(args),
            },
            Self::DeclareList { list } => Instruction::DeclareList { list: entry(list) },
            Self::CopyList { list, from } => Instruction::CopyList {
                list: entry(list),
                from: entry(from),
            },
            Self::ChooseList { list, from } => Instruction::ChooseList {
                list: entry(list),
                from: entry(from),
            },
            Self::ChangeList {
                change,
                list,
                place,
                item,
                nums,
                words,
            } => Instruction::ChangeList {
                change,
                list: entry(list),
                place: num(place),
                item: registers(item),
                nums,
                words,
            },
            Self::ListAt {
                to,
                list,
                place,
                first,
                nums,
                words,
            } => Instruction::ListAt {
                to: registers(to),
                list: entry(list),
                place: num(place),
                first,
                nums,
                words,
            },
            Self::ListSize { to, list } => Instruction::ListSize {
                to: num(to),
                list: entry(list),
            },
            Self::ListNext {
                counter,
                list,
                to,
                nums,
                words,
                done,
            } => Instruction::ListNext {
                counter: word(counter),
                list: entry(list),
                to: registers(to),
                nums,
                words,
                done: target_at(done),
            },
            Self::When {
                timing,
                condition,
                slot,
                done,
            } => Instruction::When {
                timing,
                condition: word(condition),
                slot,
                done: target_at(done),
            },
            Self::Print {
                template,
                from,
                size,
            } => Instruction::Print {
                template,
                from: registers(from),
                size,
            },
            Self::JoinTexts { to, a, b } => Instruction::JoinTexts {
                to: text(to),
                a: text(a),
                b: text(b),
            },
            Self::CompareTexts { op, to, a, b } => Instruction::CompareTexts {
                op,
                to: word(to),
                a: text(a),
                b: text(b),
            },
            Self::Fire { signal, from, size } => Instruction::Fire {
                signal,
                from: registers(from),
                size,
            },
        }
    }

    /// Where the instruction may jump to.
    pub(crate) const fn target(self) -> Option<T> {
        match self {
            Self::Jump { target } | Self::JumpIf { target, .. } => Some(target),
            Self::RangeNext { done, .. }
            | Self::ListNext { done, .. }
            | Self::When { done, .. } => Some(done),
            Self::Charge { .. }
            | Self::Unary { .. }
            | Self::Binary { .. }
            | Self::Compare { .. }
            | Self::CompareWords { .. }
            | Self::IsNa { .. }
            | Self::Not { .. }
            | Self::CopyNums { .. }
            | Self::CopyWords { .. }
            | Self::CopyTexts { .. }
            | Self::SetNum { .. }
            | Self::RangeStart { .. }
            | Self::StartNums { .. }
            | Self::StartWords { .. }
            | Self::SaveNums { .. }
            | Self::SaveWords { .. }
            | Self::NumHistory { .. }
            | Self::WordHistory { .. }
            | Self::KeepNums { .. }
            | Self::KeepWords { .. }
            | Self::BarNum { .. }
            | Self::IsClosed { .. }
            | Self::CompareColors { .. }
            | Self::CoalesceColors { .. }
            | Self::Fade { .. }
            | Self::Mix { .. }
            | Self::DrawNum { .. }
            | Self::DrawWord { .. }
            | Self::Kernel { .. }
            | Self::TrueRange { .. }
            | Self::ValueWhen { .. }
            | Self::DeclareList { .. }
            | Self::CopyList { .. }
            | Self::ChooseList { .. }
            | Self::ChangeList { .. }
            | Self::ListAt { .. }
            | Self::ListSize { .. }
            | Self::Print { .. }
            | Self::JoinTexts { .. }
            | Self::CompareTexts { .. }
            | Self::Fire { .. } => None,
        }
    }

    /// The slots of `state` the instruction names, if it names any: the first and how many.
    pub(crate) const fn slots(self) -> Option<(File, u32, u32)> {
        if let Self::StartNums { slot, count, .. } | Self::SaveNums { slot, count, .. } = self {
            return Some((File::Num, slot, count));
        }
        if let Self::StartWords { slot, count, .. } | Self::SaveWords { slot, count, .. } = self {
            return Some((File::Word, slot, count));
        }
        if let Self::When { slot, .. } = self {
            return Some((File::Word, slot, 1));
        }
        None
    }

    /// The place among the outputs' values the instruction writes, if it writes one.
    pub(crate) const fn drawn(self) -> Option<(File, u32)> {
        if let Self::DrawNum { place, .. } = self {
            return Some((File::Num, place));
        }
        if let Self::DrawWord { place, .. } = self {
            return Some((File::Word, place));
        }
        None
    }

    /// The template of the text that the instruction makes, if it makes one, and how many values it prints.
    pub(crate) fn printed(self) -> Option<(u32, Size)> {
        if let Self::Print { template, size, .. } = self {
            return Some((template, size.unpacked()));
        }
        None
    }

    /// Whether running it takes units besides those of its charge.
    pub(crate) const fn pays_as_it_runs(self) -> bool {
        matches!(
            self,
            Self::Print { .. }
                | Self::JoinTexts { .. }
                | Self::CompareTexts { .. }
                | Self::CopyList { .. }
                | Self::ChangeList { .. }
        )
    }

    /// The signal the instruction fires, if it fires one, and how many values it gives it.
    pub(crate) fn fired(self) -> Option<(u32, Size)> {
        if let Self::Fire { signal, size, .. } = self {
            return Some((signal, size.unpacked()));
        }
        None
    }

    /// The call of `value_when` that the instruction runs, if it runs one, and the size of its `src`.
    pub(crate) fn value_when(self) -> Option<(u32, Size)> {
        if let Self::ValueWhen {
            call, nums, words, ..
        } = self
        {
            return Some((call, size_of(nums, words)));
        }
        None
    }

    /// What the instruction does with a list, if it's about one.
    pub(crate) fn list_use(self) -> Option<ListUse<P>> {
        if let Self::DeclareList { list } = self {
            return Some(ListUse::Declare { list, from: None });
        }
        if let Self::CopyList { list, from } = self {
            let source = Some(from);
            return Some(ListUse::Declare { list, from: source });
        }
        if let Self::ChooseList { list, from } = self {
            return Some(ListUse::Choose { list, from });
        }
        if let Self::ChangeList {
            change,
            list,
            nums,
            words,
            ..
        } = self
        {
            let item = change.has_item().then(|| size_of(nums, words));
            return Some(ListUse::Change { list, item });
        }
        if let Self::ListAt {
            list,
            first: (first_num, first_word),
            nums,
            words,
            ..
        } = self
        {
            let end = size_of(first_num, first_word).plus(size_of(nums, words));
            return Some(ListUse::Read { list, end });
        }
        if let Self::ListNext {
            list, nums, words, ..
        } = self
        {
            let end = size_of(nums, words);
            return Some(ListUse::Read { list, end });
        }
        if let Self::ListSize { list, .. } = self {
            let end = Size::default();
            return Some(ListUse::Read { list, end });
        }
        None
    }

    /// The kernel the instruction runs, if it runs one, and its kind.
    pub(crate) const fn kernel(self) -> Option<(u32, KernelKind)> {
        if let Self::Kernel { kernel, kind, .. } = self {
            return Some((kernel, kind));
        }
        None
    }

    /// The ring that the instruction keeps this bar's values in, if it's one that keeps history.
    pub(crate) fn kept_ring(self) -> Option<(File, u32)> {
        let keeps = matches!(
            self,
            Self::KeepNums { .. }
                | Self::KeepWords { .. }
                | Self::NumHistory { keep: true, .. }
                | Self::WordHistory { keep: true, .. }
        );
        let (file, ring, _, _) = self.ring().filter(|_| keeps)?;
        Some((file, ring))
    }

    /// The ring the instruction names, if it names one, and the values of it: the first and how
    /// many.
    pub(crate) fn ring(self) -> Option<(File, u32, u32, u32)> {
        if let Self::NumHistory {
            ring, value, count, ..
        } = self
        {
            return Some((File::Num, ring, value.into(), count.into()));
        }
        if let Self::WordHistory {
            ring, value, count, ..
        } = self
        {
            return Some((File::Word, ring, value.into(), count.into()));
        }
        if let Self::KeepNums { ring, count, .. } = self {
            return Some((File::Num, ring, 0, count));
        }
        if let Self::KeepWords { ring, count, .. } = self {
            return Some((File::Word, ring, 0, count));
        }
        None
    }

    /// The registers the instruction reads and writes.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per instruction, each with nothing but its own operands"
    )]
    pub(crate) fn uses(self) -> impl Iterator<Item = Use<P>> {
        use Access::{Read, Write};
        // An effect or a kernel can take nothing from a file, and then its register there means nothing.
        let some = |found: Use<P>| Some(found).filter(|used| used.count > 0);
        let nums = |access, first: Num<P>, count| some(Use::new(File::Num, first.0, count, access));
        let words =
            |access, first: Word<P>, count| some(Use::new(File::Word, first.0, count, access));
        let texts =
            |access, first: Text<P>, count| some(Use::new(File::Text, first.0, count, access));
        let uses = match self {
            Self::Charge { .. } | Self::Jump { .. } => [None, None, None, None],
            Self::Kernel { kind, to, args, .. } => {
                let (given, results) = (kind.args(), kind.results());
                [
                    nums(Read, args.num, given.nums),
                    words(Read, args.word, given.words),
                    nums(Write, to.num, results.nums),
                    words(Write, to.word, results.words),
                ]
            }
            Self::ValueWhen {
                nums: num_count,
                words: word_count,
                to,
                args,
                ..
            } => {
                let size = size_of(num_count, word_count);
                [
                    nums(Read, args.num, size.nums),
                    words(Read, args.word, size.plus(Size::WORD).words),
                    nums(Write, to.num, size.nums),
                    words(Write, to.word, size.words),
                ]
            }
            Self::DeclareList { .. } | Self::CopyList { .. } | Self::ChooseList { .. } => {
                [None, None, None, None]
            }
            Self::ChangeList {
                change,
                place,
                item,
                nums: num_count,
                words: word_count,
                ..
            } => {
                let size = size_of(num_count, word_count);
                [
                    nums(Read, place, u32::from(change.has_place())),
                    nums(Read, item.num, size.nums),
                    words(Read, item.word, size.words),
                    None,
                ]
            }
            Self::ListAt {
                to,
                place,
                nums: num_count,
                words: word_count,
                ..
            } => {
                let size = size_of(num_count, word_count);
                [
                    nums(Read, place, 1),
                    nums(Write, to.num, size.nums),
                    words(Write, to.word, size.words),
                    None,
                ]
            }
            Self::ListSize { to, .. } => [nums(Write, to, 1), None, None, None],
            Self::ListNext {
                counter,
                to,
                nums: num_count,
                words: word_count,
                ..
            } => {
                let size = size_of(num_count, word_count);
                [
                    words(Read, counter, 1),
                    words(Write, counter, 1),
                    nums(Write, to.num, size.nums),
                    words(Write, to.word, size.words),
                ]
            }
            Self::Print { from, size, .. } => {
                let taken = size.unpacked();
                [
                    nums(Read, from.num, taken.nums),
                    words(Read, from.word, taken.words),
                    texts(Read, from.text, taken.texts),
                    texts(Write, from.text, 1),
                ]
            }
            Self::JoinTexts { to, a, b } => [
                texts(Read, a, 1),
                texts(Read, b, 1),
                texts(Write, to, 1),
                None,
            ],
            Self::CompareTexts { to, a, b, .. } => [
                texts(Read, a, 1),
                texts(Read, b, 1),
                words(Write, to, 1),
                None,
            ],
            Self::Fire { from, size, .. } => {
                let taken = size.unpacked();
                [
                    nums(Read, from.num, taken.nums),
                    words(Read, from.word, taken.words),
                    texts(Read, from.text, taken.texts),
                    None,
                ]
            }
            Self::Unary { to, x, .. } => [nums(Read, x, 1), nums(Write, to, 1), None, None],
            Self::Binary { to, a, b, .. } => {
                [nums(Read, a, 1), nums(Read, b, 1), nums(Write, to, 1), None]
            }
            Self::Compare { to, a, b, .. } => [
                nums(Read, a, 1),
                nums(Read, b, 1),
                words(Write, to, 1),
                None,
            ],
            Self::CompareWords { to, a, b, .. }
            | Self::CompareColors { to, a, b, .. }
            | Self::CoalesceColors { to, a, b } => [
                words(Read, a, 1),
                words(Read, b, 1),
                words(Write, to, 1),
                None,
            ],
            Self::IsNa { to, x } => [nums(Read, x, 1), words(Write, to, 1), None, None],
            Self::Not { to, x } => [words(Read, x, 1), words(Write, to, 1), None, None],
            Self::CopyNums { to, from, count } => {
                [nums(Read, from, count), nums(Write, to, count), None, None]
            }
            Self::CopyWords { to, from, count } => [
                words(Read, from, count),
                words(Write, to, count),
                None,
                None,
            ],
            Self::CopyTexts { to, from, count } => [
                texts(Read, from, count),
                texts(Write, to, count),
                None,
                None,
            ],
            Self::SetNum { to, .. } | Self::TrueRange { to } => {
                [nums(Write, to, 1), None, None, None]
            }
            Self::JumpIf { condition, .. } | Self::When { condition, .. } => {
                [words(Read, condition, 1), None, None, None]
            }
            Self::RangeStart {
                counter,
                from,
                last,
                ..
            } => {
                let written = words(Write, counter, RANGE_COUNTER_WORDS);
                [nums(Read, from, 1), nums(Read, last, 1), written, None]
            }
            Self::RangeNext {
                counter,
                variable,
                from,
                ..
            } => [
                nums(Read, from, 1),
                words(Read, counter, RANGE_COUNTER_WORDS),
                words(Write, counter, RANGE_COUNTER_WORDS),
                nums(Write, variable, 1),
            ],
            Self::StartNums {
                to, first, count, ..
            } => [nums(Read, first, count), nums(Write, to, count), None, None],
            Self::StartWords {
                to, first, count, ..
            } => [
                words(Read, first, count),
                words(Write, to, count),
                None,
                None,
            ],
            Self::SaveNums { from, count, .. } | Self::KeepNums { from, count, .. } => {
                [nums(Read, from, count), None, None, None]
            }
            Self::SaveWords { from, count, .. } | Self::KeepWords { from, count, .. } => {
                [words(Read, from, count), None, None, None]
            }
            Self::NumHistory {
                to,
                now,
                back,
                count,
                ..
            } => [
                nums(Read, now, u32::from(count)),
                nums(Read, back, 1),
                nums(Write, to, u32::from(count)),
                None,
            ],
            Self::WordHistory {
                to,
                now,
                back,
                count,
                ..
            } => [
                words(Read, now, u32::from(count)),
                nums(Read, back, 1),
                words(Write, to, u32::from(count)),
                None,
            ],
            Self::BarNum { to, back, .. } => [nums(Read, back, 1), nums(Write, to, 1), None, None],
            Self::IsClosed { to, back, .. } => {
                [nums(Read, back, 1), words(Write, to, 1), None, None]
            }
            Self::Fade { to, x, opacity } => [
                words(Read, x, 1),
                nums(Read, opacity, 1),
                words(Write, to, 1),
                None,
            ],
            Self::Mix { to, a, b, share } => [
                words(Read, a, 1),
                words(Read, b, 1),
                nums(Read, share, 1),
                words(Write, to, 1),
            ],
            Self::DrawNum { from, .. } => [nums(Read, from, 1), None, None, None],
            Self::DrawWord { from, .. } => [words(Read, from, 1), None, None, None],
        };
        uses.into_iter().flatten()
    }
}

impl<P, T> Instruction<P, T> {
    /// Whether an operation pays for it, so that it stands after its stretch's charge. Copies, jumps
    /// and the head of a loop can come before it, and each run pays for what's kept before it starts.
    pub(crate) const fn is_paid_for(&self) -> bool {
        match self {
            Self::Charge { .. }
            | Self::CopyNums { .. }
            | Self::CopyWords { .. }
            | Self::CopyTexts { .. }
            | Self::ChooseList { .. }
            | Self::Jump { .. }
            | Self::RangeNext { .. }
            | Self::ListNext { .. }
            | Self::SaveNums { .. }
            | Self::SaveWords { .. }
            | Self::KeepNums { .. }
            | Self::KeepWords { .. } => false,
            Self::Unary { .. }
            | Self::Binary { .. }
            | Self::Compare { .. }
            | Self::CompareWords { .. }
            | Self::IsNa { .. }
            | Self::Not { .. }
            | Self::SetNum { .. }
            | Self::JumpIf { .. }
            | Self::RangeStart { .. }
            | Self::StartNums { .. }
            | Self::StartWords { .. }
            | Self::NumHistory { .. }
            | Self::WordHistory { .. }
            | Self::BarNum { .. }
            | Self::IsClosed { .. }
            | Self::CompareColors { .. }
            | Self::CoalesceColors { .. }
            | Self::Fade { .. }
            | Self::Mix { .. }
            | Self::DrawNum { .. }
            | Self::DrawWord { .. }
            | Self::When { .. }
            | Self::Kernel { .. }
            | Self::TrueRange { .. }
            | Self::ValueWhen { .. }
            | Self::DeclareList { .. }
            | Self::CopyList { .. }
            | Self::ChangeList { .. }
            | Self::ListAt { .. }
            | Self::ListSize { .. }
            | Self::Print { .. }
            | Self::JoinTexts { .. }
            | Self::CompareTexts { .. }
            | Self::Fire { .. } => true,
        }
    }
}

impl<P> Use<P> {
    const fn new(file: File, first: P, count: u32, access: Access) -> Self {
        Self {
            file,
            first,
            count,
            access,
        }
    }
}

/// Writes the instruction as a line of [`Program::listing`](crate::Program::listing): its name,
/// the register it writes, and what it reads.
impl fmt::Display for Final {
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per instruction, so the listing reads as a table"
    )]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Charge { units, .. } => write!(f, "charge {units}"),
            Self::Unary { op, to, x } => write!(f, "{} {to}, {x}", op.name()),
            Self::Binary { op, to, a, b } => write!(f, "{} {to}, {a}, {b}", op.name()),
            Self::Compare { op, to, a, b } => write!(f, "{} {to}, {a}, {b}", op.name()),
            Self::CompareWords { op, to, a, b } => write!(f, "{} {to}, {a}, {b}", op.name()),
            Self::IsNa { to, x } => write!(f, "is_na {to}, {x}"),
            Self::Not { to, x } => write!(f, "not {to}, {x}"),
            Self::CopyNums { to, from, count } => {
                write_counted(f, format_args!("copy {to}, {from}"), count)
            }
            Self::CopyWords { to, from, count } => {
                write_counted(f, format_args!("copy {to}, {from}"), count)
            }
            Self::CopyTexts { to, from, count } => {
                write_counted(f, format_args!("copy {to}, {from}"), count)
            }
            Self::SetNum { to, value } => write!(f, "set {to}, {}", Shortest::new(value.number())),
            Self::Jump { target } => write!(f, "jump {target}"),
            Self::JumpIf {
                condition,
                is,
                target,
            } => write!(f, "jump_if_{is} {condition}, {target}"),
            Self::RangeStart {
                counter,
                from,
                last,
                range_end,
            } => {
                let dots = if range_end == RangeEnd::Included {
                    "..="
                } else {
                    ".."
                };
                write!(f, "range_start {counter}, {from}{dots}{last}")
            }
            Self::RangeNext {
                counter,
                variable,
                from,
                done,
            } => write!(f, "range_next {variable}, {counter}, {from}, {done}"),
            Self::StartNums {
                to,
                first,
                slot,
                count,
            } => write_counted(f, format_args!("start {to}, {first}, sn{slot}"), count),
            Self::StartWords {
                to,
                first,
                slot,
                count,
            } => write_counted(f, format_args!("start {to}, {first}, sw{slot}"), count),
            Self::SaveNums { slot, from, count } => {
                write_counted(f, format_args!("save sn{slot}, {from}"), count)
            }
            Self::SaveWords { slot, from, count } => {
                write_counted(f, format_args!("save sw{slot}, {from}"), count)
            }
            Self::NumHistory {
                to,
                now,
                ring,
                value,
                count,
                back,
                keep,
            } => {
                let read = HistoryLine {
                    ring: ('n', ring),
                    value,
                    count,
                    keep,
                };
                read.write(f, format_args!("{to}, {now}"), back)
            }
            Self::WordHistory {
                to,
                now,
                ring,
                value,
                count,
                back,
                keep,
            } => {
                let read = HistoryLine {
                    ring: ('w', ring),
                    value,
                    count,
                    keep,
                };
                read.write(f, format_args!("{to}, {now}"), back)
            }
            Self::KeepNums { ring, from, count } => {
                write_counted(f, format_args!("keep hn{ring}, {from}"), count)
            }
            Self::KeepWords { ring, from, count } => {
                write_counted(f, format_args!("keep hw{ring}, {from}"), count)
            }
            Self::BarNum { to, field, back } => {
                write!(f, "bar_field {to}, {}, {back}", field.name())
            }
            Self::IsClosed { to, back } => write!(f, "bar_field {to}, is_closed, {back}"),
            Self::CompareColors { op, to, a, b } => {
                write!(f, "{}_colors {to}, {a}, {b}", op.name())
            }
            Self::CoalesceColors { to, a, b } => write!(f, "coalesce {to}, {a}, {b}"),
            Self::Fade { to, x, opacity } => write!(f, "fade {to}, {x}, {opacity}"),
            Self::Mix { to, a, b, share } => write!(f, "mix {to}, {a}, {b}, {share}"),
            Self::DrawNum { place, from } => write!(f, "draw dn{place}, {from}"),
            Self::DrawWord { place, from } => write!(f, "draw dw{place}, {from}"),
            Self::Kernel {
                kind,
                kernel,
                to,
                args,
            } => {
                // The kernel first, because every one has that.
                write!(f, "{} k{kernel}", kind.name())?;
                write_values(f, (to.num, to.word), kind.results())?;
                write_values(f, (args.num, args.word), kind.args())
            }
            Self::TrueRange { to } => write!(f, "true_range {to}"),
            Self::ValueWhen {
                call,
                nums,
                words,
                to,
                args,
            } => {
                let size = size_of(nums, words);
                write!(f, "value_when m{call}")?;
                write_values(f, (to.num, to.word), size)?;
                write_values(f, (args.num, args.word), size.plus(Size::WORD))
            }
            Self::DeclareList { list } => write!(f, "list {list}"),
            Self::CopyList { list, from } => write!(f, "list_copy {list}, {from}"),
            Self::ChooseList { list, from } => write!(f, "list_choose {list}, {from}"),
            Self::ChangeList {
                change,
                list,
                place,
                item,
                nums,
                words,
            } => {
                write!(f, "list_{} {list}", change.name())?;
                if change.has_place() {
                    write!(f, ", {place}")?;
                }
                write_values(f, (item.num, item.word), size_of(nums, words))
            }
            Self::ListAt {
                to,
                list,
                place,
                first: (first_num, first_word),
                nums,
                words,
            } => {
                write!(f, "list_at {list}, {place}")?;
                write_values(f, (to.num, to.word), size_of(nums, words))?;
                // Where a part starts that isn't at the start of the item.
                if nums > 0 && first_num > 0 {
                    write!(f, ", +n{first_num}")?;
                }
                if words > 0 && first_word > 0 {
                    write!(f, ", +w{first_word}")?;
                }
                Ok(())
            }
            Self::ListSize { to, list } => write!(f, "list_size {to}, {list}"),
            Self::ListNext {
                counter,
                list,
                to,
                nums,
                words,
                done,
            } => {
                write!(f, "list_next {counter}, {list}, {done}")?;
                write_values(f, (to.num, to.word), size_of(nums, words))
            }
            Self::When {
                timing,
                condition,
                slot,
                done,
            } => write!(f, "when_{} {condition}, sw{slot}, {done}", timing.name()),
            Self::Print {
                template,
                from,
                size,
            } => {
                write!(f, "print {}, p{template}", from.text)?;
                write_values(f, (from.num, from.word), size.unpacked())?;
                write_texts(f, from.text, size.unpacked().texts)
            }
            Self::JoinTexts { to, a, b } => write!(f, "join {to}, {a}, {b}"),
            Self::CompareTexts { op, to, a, b } => write!(f, "{} {to}, {a}, {b}", op.name()),
            Self::Fire { signal, from, size } => {
                write!(f, "fire e{signal}")?;
                write_values(f, (from.num, from.word), size.unpacked())?;
                write_texts(f, from.text, size.unpacked().texts)
            }
        }
    }
}

/// How the listing writes a read of history: `history n5, n3, hn0, n1`, with `+2` after the ring for
/// a value past its first, how many at the end if it's more than one, and `history_kept` for one that
/// keeps what it reads.
struct HistoryLine {
    ring: (char, u32),
    value: u8,
    count: u8,
    keep: bool,
}

impl HistoryLine {
    fn write(
        &self,
        f: &mut fmt::Formatter<'_>,
        registers: fmt::Arguments<'_>,
        back: Num<u32>,
    ) -> fmt::Result {
        let name = if self.keep { "history_kept" } else { "history" };
        let (file, ring) = self.ring;
        write!(f, "{name} {registers}, h{file}{ring}")?;
        if self.value > 0 {
            write!(f, "+{}", self.value)?;
        }
        write_counted(f, format_args!(", {back}"), self.count.into())
    }
}

/// Writes `instruction`, and `count` after it if it's about more than one value.
fn write_counted(
    f: &mut fmt::Formatter<'_>,
    instruction: fmt::Arguments<'_>,
    count: u32,
) -> fmt::Result {
    f.write_fmt(instruction)?;
    if count == 1 {
        return Ok(());
    }
    write!(f, ", {count}")
}

/// Writes the numbers and the words that an effect, a kernel or a list takes or gives.
fn write_values(
    f: &mut fmt::Formatter<'_>,
    (num, word): (Num<u32>, Word<u32>),
    size: Size,
) -> fmt::Result {
    if size.nums > 0 {
        write_counted(f, format_args!(", {num}"), size.nums)?;
    }
    if size.words > 0 {
        write_counted(f, format_args!(", {word}"), size.words)?;
    }
    Ok(())
}

/// Writes the texts that a print or an effect takes.
fn write_texts(f: &mut fmt::Formatter<'_>, first: Text<u32>, count: u32) -> fmt::Result {
    if count == 0 {
        return Ok(());
    }
    write_counted(f, format_args!(", {first}"), count)
}

impl UnaryOp {
    const fn name(self) -> &'static str {
        match self {
            Self::Negate => "negate",
            Self::Abs => "abs",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::Sqrt => "sqrt",
            Self::Log => "log",
            Self::Exp => "exp",
        }
    }
}

impl BinaryOp {
    const fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Subtract => "subtract",
            Self::Multiply => "multiply",
            Self::Divide => "divide",
            Self::Remainder => "mod",
            Self::Min => "min",
            Self::Max => "max",
            Self::Round => "round",
            Self::Power => "pow",
            Self::Coalesce => "coalesce",
        }
    }
}

impl Comparison {
    const fn name(self) -> &'static str {
        match self {
            Self::Less => "less",
            Self::LessOrEqual => "less_or_equal",
            Self::Equal => "equal",
            Self::NotEqual => "not_equal",
        }
    }
}

impl Equality {
    const fn name(self) -> &'static str {
        match self {
            Self::Equal => "equal",
            Self::NotEqual => "not_equal",
        }
    }
}

/// The size of a value with this many numbers and words, as an instruction counts them.
fn size_of(nums: u8, words: u8) -> Size {
    Size::without_texts(nums.into(), words.into())
}

#[cfg(test)]
mod tests {
    use super::Final;

    // ADR 0023 allows 192 bytes an operation, and an operation makes a few instructions.
    #[test]
    fn an_instruction_is_at_most_28_bytes() {
        assert!(
            size_of::<Final>() <= 28,
            "an instruction is {} bytes",
            size_of::<Final>()
        );
    }
}
