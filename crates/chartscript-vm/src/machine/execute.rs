//! The loop that runs a program, one instruction after another.

use achart_indicator_maths::true_range;
use chartscript_maths::{
    abs, add, ceil, divide, equal, floor, less, less_or_equal, max, min, multiply, negate,
    range_passes, range_value, remainder, round, sqrt, subtract, whole_index,
};

use super::memory::Read;
use super::{Machine, Pass, RunError, UNITS_PER_RUN};
use crate::bars::Bars;
use crate::instruction::{BinaryOp, Comparison, Equality, Final, Instruction, UnaryOp};
use crate::kernels::{Given, KernelKind};
use crate::program::Ring;
use crate::registers::{Registers, Size, Word};

/// What a run does after an instruction.
enum Next {
    /// The instruction after it.
    Onward,
    /// The instruction at this index.
    At(u32),
}

impl Machine {
    /// Runs the program from its first instruction to its end, after paying for what it keeps.
    pub(super) fn execute(&mut self, bars: &Bars<'_>) -> Result<(), RunError> {
        let mut fuel = UNITS_PER_RUN.saturating_sub(self.program.keeping);
        let mut next = 0_usize;
        while let Some(instruction) = self.program.instructions.get(next).copied() {
            next = next.saturating_add(1);
            if let Instruction::Charge { units, costs } = instruction {
                let Some(left) = fuel.checked_sub(units) else {
                    self.spent = UNITS_PER_RUN;
                    return Err(self.out_of_fuel(costs, fuel));
                };
                fuel = left;
                continue;
            }
            if let Next::At(target) = self.step(instruction, bars) {
                next = usize::try_from(target).unwrap_or(usize::MAX);
            }
        }
        self.spent = UNITS_PER_RUN.saturating_sub(fuel);
        Ok(())
    }

    /// Does what `instruction`, which isn't a charge, says.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per instruction, which is the whole of the VM's instruction set"
    )]
    fn step(&mut self, instruction: Final, bars: &Bars<'_>) -> Next {
        match instruction {
            // `execute` pays these itself, because it holds the fuel.
            Instruction::Charge { .. } => {}
            Instruction::Unary { op, to, x } => {
                self.nums.set(to.0, unary(op, self.nums.get(x.0)));
            }
            Instruction::Binary { op, to, a, b } => {
                let result = binary(op, self.nums.get(a.0), self.nums.get(b.0));
                self.nums.set(to.0, result);
            }
            Instruction::Compare { op, to, a, b } => {
                let holds = compare(op, self.nums.get(a.0), self.nums.get(b.0));
                self.words.set(to.0, u32::from(holds));
            }
            Instruction::CompareWords { op, to, a, b } => {
                let same = self.words.get(a.0) == self.words.get(b.0);
                let holds = same == (op == Equality::Equal);
                self.words.set(to.0, u32::from(holds));
            }
            Instruction::IsNa { to, x } => {
                self.words.set(to.0, u32::from(self.nums.get(x.0).is_nan()));
            }
            Instruction::Not { to, x } => {
                self.words.set(to.0, u32::from(self.words.get(x.0) == 0));
            }
            Instruction::CopyNums { to, from, count } => self.nums.copy(to.0, from.0, count),
            Instruction::CopyWords { to, from, count } => self.words.copy(to.0, from.0, count),
            Instruction::SetNum { to, value } => self.nums.set(to.0, value),
            Instruction::Jump { target } => return Next::At(target),
            Instruction::JumpIf {
                condition,
                is,
                target,
            } => {
                if (self.words.get(condition.0) != 0) == is {
                    return Next::At(target);
                }
            }
            Instruction::RangeStart {
                counter,
                from,
                last,
                range_end,
            } => {
                let passes = range_passes(self.nums.get(from.0), self.nums.get(last.0), range_end);
                self.words.set(counter.0, 0);
                self.words.set(counter.0.saturating_add(1), passes);
            }
            Instruction::RangeNext {
                counter,
                variable,
                from,
                done,
            } => {
                let pass = self.words.get(counter.0);
                if pass == self.words.get(counter.0.saturating_add(1)) {
                    return Next::At(done);
                }
                let value = range_value(self.nums.get(from.0), pass);
                self.nums.set(variable.0, value);
                self.words.set(counter.0, pass.saturating_add(1));
            }
            Instruction::StartNums {
                to,
                first,
                slot,
                count,
            } => {
                let initial = self.is_first_bar().then_some(first.0);
                self.nums.start(to.0, initial, slot, count);
            }
            Instruction::StartWords {
                to,
                first,
                slot,
                count,
            } => {
                let initial = self.is_first_bar().then_some(first.0);
                self.words.start(to.0, initial, slot, count);
            }
            Instruction::SaveNums { slot, from, count } => {
                if self.pass == Pass::Close {
                    self.nums.save(slot, from.0, count);
                }
            }
            Instruction::SaveWords { slot, from, count } => {
                if self.pass == Pass::Close {
                    self.words.save(slot, from.0, count);
                }
            }
            Instruction::NumHistory {
                to,
                now,
                ring,
                value,
                count,
                back,
                keep,
            } => {
                let found = ring_at(&self.program.num_rings, ring);
                let read = Read {
                    to: to.0,
                    now: now.0,
                    column: value.into(),
                    count: count.into(),
                    bar: self.closed,
                    back: whole_index(self.nums.get(back.0)),
                };
                self.nums.read(found, read);
                if keep && self.pass == Pass::Close {
                    self.nums.keep(found, now.0, self.closed);
                }
            }
            Instruction::WordHistory {
                to,
                now,
                ring,
                value,
                count,
                back,
                keep,
            } => {
                let found = ring_at(&self.program.word_rings, ring);
                let read = Read {
                    to: to.0,
                    now: now.0,
                    column: value.into(),
                    count: count.into(),
                    bar: self.closed,
                    back: whole_index(self.nums.get(back.0)),
                };
                self.words.read(found, read);
                if keep && self.pass == Pass::Close {
                    self.words.keep(found, now.0, self.closed);
                }
            }
            Instruction::KeepNums { ring, from, .. } => {
                if self.pass == Pass::Close {
                    let found = ring_at(&self.program.num_rings, ring);
                    self.nums.keep(found, from.0, self.closed);
                }
            }
            Instruction::KeepWords { ring, from, .. } => {
                if self.pass == Pass::Close {
                    let found = ring_at(&self.program.word_rings, ring);
                    self.words.keep(found, from.0, self.closed);
                }
            }
            Instruction::BarNum { to, field, back } => {
                let row = self.row_back(whole_index(self.nums.get(back.0)));
                let value = row.map_or(chartscript_maths::NA, |found| bars.num(field, found));
                self.nums.set(to.0, value);
            }
            Instruction::IsClosed { to, back } => {
                let bars_ago = whole_index(self.nums.get(back.0));
                // Every bar before this one has closed, and before the first there's none.
                let was_closed = match bars_ago {
                    Some(0) => self.pass == Pass::Close,
                    Some(_) => self.row_back(bars_ago).is_some(),
                    None => false,
                };
                self.words.set(to.0, u32::from(was_closed));
            }
            Instruction::CompareColors { op, to, a, b } => {
                let (left, right) = (self.words.get(a.0), self.words.get(b.0));
                let same = left == right && left != 0;
                let holds = same == (op == Equality::Equal);
                self.words.set(to.0, u32::from(holds));
            }
            Instruction::CoalesceColors { to, a, b } => {
                let found = match self.words.get(a.0) {
                    0 => self.words.get(b.0),
                    color => color,
                };
                self.words.set(to.0, found);
            }
            Instruction::Fade { to, x, opacity } => {
                let table = &self.program.colors;
                let faded = table.fade(self.words.get(x.0), self.nums.get(opacity.0));
                self.set_color(to, faded);
            }
            Instruction::Mix { to, a, b, share } => {
                let (first, second) = (self.words.get(a.0), self.words.get(b.0));
                let mixed = self
                    .program
                    .colors
                    .mix(first, second, self.nums.get(share.0));
                self.set_color(to, mixed);
            }
            Instruction::DrawNum { place, from } => {
                put(&mut self.drawing.nums, place, self.nums.get(from.0));
            }
            Instruction::DrawWord { place, from } => {
                put(&mut self.drawing.words, place, self.words.get(from.0));
            }
            Instruction::Kernel {
                kind,
                kernel,
                to,
                args,
            } => self.run_kernel((kind, kernel), to, args, bars),
            Instruction::ValueWhen {
                call,
                nums,
                words,
                to,
                args,
            } => self.value_when(call, (nums, words), to, args),
            Instruction::TrueRange { to } => {
                let bar = bars.whole(self.closed);
                let previous_close = self.row_back(Some(1)).and_then(|row| bars.whole(row).close);
                let range = true_range(bar.high, bar.low, previous_close);
                self.nums.set(to.0, range.unwrap_or(chartscript_maths::NA));
            }
            Instruction::When {
                timing,
                condition,
                slot,
                done,
            } => {
                let holds = self.words.get(condition.0) != 0;
                let runs = timing.runs(self.pass, holds, self.words.slot(slot) != 0);
                if self.pass == Pass::Close {
                    self.words.save(slot, condition.0, 1);
                }
                if !runs {
                    return Next::At(done);
                }
            }
            Instruction::Fire {
                signal,
                nums,
                words,
                size,
            } => {
                let index = usize::try_from(signal).unwrap_or(usize::MAX);
                let found = self.program.signals.get(index);
                let word = self.words.get(words.0);
                let fires = found.is_some_and(|known| known.kind.fires_with(word));
                if fires && self.firing.fire(signal, self.closed) {
                    let first = found.map_or(Size::default(), |fired| fired.first);
                    for by in 0..size.nums {
                        let value = self.nums.get(nums.0.saturating_add(by));
                        put(&mut self.effects.nums, first.nums.saturating_add(by), value);
                    }
                    for by in 0..size.words {
                        let value = self.words.get(words.0.saturating_add(by));
                        put(
                            &mut self.effects.words,
                            first.words.saturating_add(by),
                            value,
                        );
                    }
                }
            }
        }
        Next::Onward
    }

    /// Runs the kernel at the index `kernel`, which is of this kind, on the arguments at `args`. What it gives
    /// goes to `to`.
    fn run_kernel(
        &mut self,
        (kind, kernel): (KernelKind, u32),
        to: Registers<u32>,
        args: Registers<u32>,
        bars: &Bars<'_>,
    ) {
        let mut given = Given {
            nums: [chartscript_maths::NA; 2],
            word: 0,
            bar: bars.whole(self.closed),
        };
        let first = args.num.0;
        let places = first..first.saturating_add(kind.args().nums);
        for (number, place) in given.nums.iter_mut().zip(places) {
            *number = self.nums.get(place);
        }
        if kind.args().words > 0 {
            given.word = self.words.get(args.word.0);
        }
        let index = usize::try_from(kernel).unwrap_or(usize::MAX);
        let found = self.kernels.get_mut(index).and_then(Option::as_mut);
        let Some(results) = found.map(|running| running.run(given, self.pass)) else {
            return;
        };
        let size = kind.results();
        let goals = to.num.0..to.num.0.saturating_add(size.nums);
        for (number, goal) in results.nums.into_iter().zip(goals) {
            self.nums.set(goal, number);
        }
        if size.words > 0 {
            self.words.set(to.word.0, results.word);
        }
    }

    /// Runs the call `call` of `value_when`, for a `src` with `size` numbers and words after its condition at `args`,
    /// and puts what it gives at `to`.
    fn value_when(&mut self, call: u32, size: (u8, u8), to: Registers<u32>, args: Registers<u32>) {
        let index = usize::try_from(call).unwrap_or(usize::MAX);
        let found_call = self.program.value_whens.get(index).copied();
        let Some((kept, times_held)) = found_call.zip(self.times_held.get_mut(index)) else {
            return;
        };
        let holds = self.words.get(args.word.0) != 0;
        let read = |put, now, count: u8| Read {
            to: put,
            now,
            column: 0,
            count: count.into(),
            // A ring counts these bars instead of all of them.
            bar: *times_held,
            back: Some(kept.back(holds)),
        };
        let of_nums = read(to.num.0, args.num.0, size.0);
        let of_words = read(to.word.0, args.word.0.saturating_add(1), size.1);
        let keeps = holds && self.pass == Pass::Close;
        if let Some(ring) = kept.nums {
            let found = ring_at(&self.program.num_rings, ring);
            self.nums.read(found, of_nums);
            if keeps {
                self.nums.keep(found, of_nums.now, *times_held);
            }
        }
        if let Some(ring) = kept.words {
            let found = ring_at(&self.program.word_rings, ring);
            self.words.read(found, of_words);
            if keeps {
                self.words.keep(found, of_words.now, *times_held);
            }
        }
        if keeps {
            *times_held = times_held.saturating_add(1);
        }
    }

    /// Puts the colour `made` in `to`. One that the table lacks draws nothing, and is counted.
    fn set_color(&mut self, to: Word<u32>, made: Option<u32>) {
        if made.is_none() {
            self.missed_colors = self.missed_colors.saturating_add(1);
        }
        self.words.set(to.0, made.unwrap_or(0));
    }

    const fn is_first_bar(&self) -> bool {
        self.closed == 0
    }

    /// The row `back` bars ago, if there's one.
    fn row_back(&self, back: Option<u32>) -> Option<usize> {
        self.closed.checked_sub(usize::try_from(back?).ok()?)
    }
}

/// Puts `value` at `place`, if it's there.
fn put<V>(values: &mut [V], place: u32, value: V) {
    let index = usize::try_from(place).unwrap_or(usize::MAX);
    if let Some(found) = values.get_mut(index) {
        *found = value;
    }
}

/// The ring at `index`. One that isn't there keeps nothing.
fn ring_at(rings: &[Ring], index: u32) -> Ring {
    let found = usize::try_from(index).ok().and_then(|at| rings.get(at));
    found.copied().unwrap_or(Ring {
        start: 0,
        bars: 0,
        count: 0,
        state: None,
    })
}

fn unary(op: UnaryOp, x: f64) -> f64 {
    match op {
        UnaryOp::Negate => negate(x),
        UnaryOp::Abs => abs(x),
        UnaryOp::Floor => floor(x),
        UnaryOp::Ceil => ceil(x),
        UnaryOp::Sqrt => sqrt(x),
    }
}

fn binary(op: BinaryOp, a: f64, b: f64) -> f64 {
    match op {
        BinaryOp::Add => add(a, b),
        BinaryOp::Subtract => subtract(a, b),
        BinaryOp::Multiply => multiply(a, b),
        BinaryOp::Divide => divide(a, b),
        BinaryOp::Remainder => remainder(a, b),
        BinaryOp::Min => min(a, b),
        BinaryOp::Max => max(a, b),
        BinaryOp::Round => round(a, b),
        BinaryOp::Coalesce => {
            if a.is_nan() {
                b
            } else {
                a
            }
        }
    }
}

fn compare(op: Comparison, a: f64, b: f64) -> bool {
    match op {
        Comparison::Less => less(a, b),
        Comparison::LessOrEqual => less_or_equal(a, b),
        Comparison::Equal => equal(a, b),
        Comparison::NotEqual => !equal(a, b),
    }
}
