//! The VM's instructions (ADR 0014, "Instructions").
//!
//! An instruction reads and writes registers, addressed by `P`, and jumps to a `T`. A function's
//! own code addresses them its own way, and the program by index ([`Final`]), so
//! [`relocated`](Instruction::relocated) is all a copy of the code needs.

use core::fmt;

use chartscript_maths::{RangeEnd, Shortest};

use crate::program::BarField;
use crate::registers::{Num, Word};

/// An instruction of a [`Program`](crate::Program).
pub(crate) type Final = Instruction<u32, u32>;

/// One instruction of the VM.
///
/// The compiler finds every match a new variant needs. In `Constants::note`, decide whether its result
/// can be a constant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Instruction<P, T> {
    /// Takes the price of its whole stretch from the run's fuel. A stretch is the instructions from
    /// one jump or label to the next, so all of them run or none does. The charge stands where the
    /// first cost arises, so a copy that costs nothing by itself can come before it. The program's
    /// costs from `costs` on say which operations it pays for.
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
    /// Sets the variable of one pass of an unrolled loop.
    SetNum { to: Num<P>, value: f64 },
    /// Goes on at `to`.
    Jump { target: T },
    /// Goes on at `to` if `condition` is `is`.
    JumpIf {
        condition: Word<P>,
        is: bool,
        target: T,
    },
    /// Works out how many passes a loop over a range makes, before its first. `state` is two
    /// words: the passes made, set to 0, and that count.
    RangeStart {
        state: Word<P>,
        from: Num<P>,
        last: Num<P>,
        range_end: RangeEnd,
    },
    /// Sets `variable` for the next pass of the loop, or goes on at `done` when there is none.
    RangeNext {
        state: Word<P>,
        variable: Num<P>,
        from: Num<P>,
        done: T,
    },
    /// Gives `count` numbers of `state`: `first` on the first bar, which also becomes what the bar
    /// before left, and what the last closed bar left on every other.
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
    /// Leaves `count` numbers of `state` for the next bar, if this run closes the bar.
    SaveNums { slot: u32, from: Num<P>, count: u32 },
    /// The same for words.
    SaveWords {
        slot: u32,
        from: Word<P>,
        count: u32,
    },
    /// Reads `count` series that sit side by side, from `series` on, `back` bars ago. 0 bars ago
    /// they're at `now`. A `back` that's `na`, below 0 or past what a series keeps gives the empty
    /// value.
    NumHistory {
        to: Num<P>,
        now: Num<P>,
        series: u32,
        back: Num<P>,
        count: u32,
    },
    /// The same for words.
    WordHistory {
        to: Word<P>,
        now: Word<P>,
        series: u32,
        back: Num<P>,
        count: u32,
    },
    /// Adds this bar's value to each of `count` series, if this run closes the bar.
    KeepNums {
        series: u32,
        from: Num<P>,
        count: u32,
    },
    /// The same for words.
    KeepWords {
        series: u32,
        from: Word<P>,
        count: u32,
    },
    /// A number of the bar `back` bars ago.
    BarNum {
        to: Num<P>,
        field: BarField,
        back: Num<P>,
    },
    /// A bool of the bar `back` bars ago.
    BarWord {
        to: Word<P>,
        field: BarField,
        back: Num<P>,
    },
}

/// The slots of `state` or the series an instruction names, side by side from `first`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) kind: StoredKind,
    pub(crate) file: File,
    pub(crate) first: u32,
    pub(crate) count: u32,
}

/// What a script keeps from bar to bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoredKind {
    State,
    Series,
}

/// How many words a loop over a range keeps in its `state`.
pub(crate) const RANGE_STATE_WORDS: u32 = 2;

/// An operator or a built-in on one number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnaryOp {
    Negate,
    Abs,
    Floor,
    Ceil,
    Sqrt,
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
}

/// Whether an instruction reads a register or writes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Write,
}

impl<P: Copy, T: Copy> Instruction<P, T> {
    /// The same instruction with each register and jump target addressed anew.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per instruction, each with nothing but its own operands"
    )]
    pub(crate) fn relocated<Q, U>(
        self,
        num_at: impl Fn(P) -> Q,
        word_at: impl Fn(P) -> Q,
        target_at: impl Fn(T) -> U,
    ) -> Instruction<Q, U> {
        let num = |place: Num<P>| Num(num_at(place.0));
        let word = |place: Word<P>| Word(word_at(place.0));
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
                state,
                from,
                last,
                range_end,
            } => Instruction::RangeStart {
                state: word(state),
                from: num(from),
                last: num(last),
                range_end,
            },
            Self::RangeNext {
                state,
                variable,
                from,
                done,
            } => Instruction::RangeNext {
                state: word(state),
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
                series,
                back,
                count,
            } => Instruction::NumHistory {
                to: num(to),
                now: num(now),
                series,
                back: num(back),
                count,
            },
            Self::WordHistory {
                to,
                now,
                series,
                back,
                count,
            } => Instruction::WordHistory {
                to: word(to),
                now: word(now),
                series,
                back: num(back),
                count,
            },
            Self::KeepNums {
                series,
                from,
                count,
            } => Instruction::KeepNums {
                series,
                from: num(from),
                count,
            },
            Self::KeepWords {
                series,
                from,
                count,
            } => Instruction::KeepWords {
                series,
                from: word(from),
                count,
            },
            Self::BarNum { to, field, back } => Instruction::BarNum {
                to: num(to),
                field,
                back: num(back),
            },
            Self::BarWord { to, field, back } => Instruction::BarWord {
                to: word(to),
                field,
                back: num(back),
            },
        }
    }

    /// Where the instruction may jump to.
    pub(crate) const fn target(self) -> Option<T> {
        match self {
            Self::Jump { target } | Self::JumpIf { target, .. } => Some(target),
            Self::RangeNext { done, .. } => Some(done),
            Self::Charge { .. }
            | Self::Unary { .. }
            | Self::Binary { .. }
            | Self::Compare { .. }
            | Self::CompareWords { .. }
            | Self::IsNa { .. }
            | Self::Not { .. }
            | Self::CopyNums { .. }
            | Self::CopyWords { .. }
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
            | Self::BarWord { .. } => None,
        }
    }

    /// The `state` slots or the series the instruction names, if it names any.
    pub(crate) const fn stored(self) -> Option<Stored> {
        let (kind, file, first, count) = match self {
            Self::StartNums { slot, count, .. } | Self::SaveNums { slot, count, .. } => {
                (StoredKind::State, File::Num, slot, count)
            }
            Self::StartWords { slot, count, .. } | Self::SaveWords { slot, count, .. } => {
                (StoredKind::State, File::Word, slot, count)
            }
            Self::NumHistory { series, count, .. } | Self::KeepNums { series, count, .. } => {
                (StoredKind::Series, File::Num, series, count)
            }
            Self::WordHistory { series, count, .. } | Self::KeepWords { series, count, .. } => {
                (StoredKind::Series, File::Word, series, count)
            }
            Self::Charge { .. }
            | Self::Unary { .. }
            | Self::Binary { .. }
            | Self::Compare { .. }
            | Self::CompareWords { .. }
            | Self::IsNa { .. }
            | Self::Not { .. }
            | Self::CopyNums { .. }
            | Self::CopyWords { .. }
            | Self::SetNum { .. }
            | Self::Jump { .. }
            | Self::JumpIf { .. }
            | Self::RangeStart { .. }
            | Self::RangeNext { .. }
            | Self::BarNum { .. }
            | Self::BarWord { .. } => return None,
        };
        Some(Stored {
            kind,
            file,
            first,
            count,
        })
    }

    /// The registers the instruction reads and writes.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per instruction, each with nothing but its own operands"
    )]
    pub(crate) fn uses(self) -> impl Iterator<Item = Use<P>> {
        use Access::{Read, Write};
        let nums = |access, first: Num<P>, count| Some(Use::new(File::Num, first.0, count, access));
        let words =
            |access, first: Word<P>, count| Some(Use::new(File::Word, first.0, count, access));
        let uses = match self {
            Self::Charge { .. } | Self::Jump { .. } => [None, None, None, None],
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
            Self::CompareWords { to, a, b, .. } => [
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
            Self::SetNum { to, .. } => [nums(Write, to, 1), None, None, None],
            Self::JumpIf { condition, .. } => [words(Read, condition, 1), None, None, None],
            Self::RangeStart {
                state, from, last, ..
            } => {
                let written = words(Write, state, RANGE_STATE_WORDS);
                [nums(Read, from, 1), nums(Read, last, 1), written, None]
            }
            Self::RangeNext {
                state,
                variable,
                from,
                ..
            } => [
                nums(Read, from, 1),
                words(Read, state, RANGE_STATE_WORDS),
                words(Write, state, RANGE_STATE_WORDS),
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
                nums(Read, now, count),
                nums(Read, back, 1),
                nums(Write, to, count),
                None,
            ],
            Self::WordHistory {
                to,
                now,
                back,
                count,
                ..
            } => [
                words(Read, now, count),
                nums(Read, back, 1),
                words(Write, to, count),
                None,
            ],
            Self::BarNum { to, back, .. } => [nums(Read, back, 1), nums(Write, to, 1), None, None],
            Self::BarWord { to, back, .. } => {
                [nums(Read, back, 1), words(Write, to, 1), None, None]
            }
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
            | Self::Jump { .. }
            | Self::RangeNext { .. }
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
            | Self::BarWord { .. } => true,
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
            Self::SetNum { to, value } => write!(f, "set {to}, {}", Shortest::new(value)),
            Self::Jump { target } => write!(f, "jump {target}"),
            Self::JumpIf {
                condition,
                is,
                target,
            } => write!(f, "jump_if_{is} {condition}, {target}"),
            Self::RangeStart {
                state,
                from,
                last,
                range_end,
            } => {
                let dots = if range_end == RangeEnd::Included {
                    "..="
                } else {
                    ".."
                };
                write!(f, "range_start {state}, {from}{dots}{last}")
            }
            Self::RangeNext {
                state,
                variable,
                from,
                done,
            } => write!(f, "range_next {variable}, {state}, {from}, {done}"),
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
                series,
                back,
                count,
            } => write_counted(
                f,
                format_args!("history {to}, {now}, hn{series}, {back}"),
                count,
            ),
            Self::WordHistory {
                to,
                now,
                series,
                back,
                count,
            } => write_counted(
                f,
                format_args!("history {to}, {now}, hw{series}, {back}"),
                count,
            ),
            Self::KeepNums {
                series,
                from,
                count,
            } => write_counted(f, format_args!("keep hn{series}, {from}"), count),
            Self::KeepWords {
                series,
                from,
                count,
            } => write_counted(f, format_args!("keep hw{series}, {from}"), count),
            Self::BarNum { to, field, back } => {
                write!(f, "bar_field {to}, {}, {back}", field.name())
            }
            Self::BarWord { to, field, back } => {
                write!(f, "bar_field {to}, {}, {back}", field.name())
            }
        }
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

impl UnaryOp {
    const fn name(self) -> &'static str {
        match self {
            Self::Negate => "negate",
            Self::Abs => "abs",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::Sqrt => "sqrt",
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

#[cfg(test)]
mod tests {
    use super::Final;

    // ADR 0023 allows 192 bytes an operation, and an operation makes a few instructions.
    #[test]
    fn an_instruction_is_at_most_32_bytes() {
        assert!(
            size_of::<Final>() <= 32,
            "an instruction is {} bytes",
            size_of::<Final>()
        );
    }
}
