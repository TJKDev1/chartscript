//! The loop that runs a program, one instruction after another.

use chartscript_maths::{
    abs, add, ceil, divide, equal, floor, less, less_or_equal, max, min, multiply, negate,
    range_passes, range_value, remainder, round, sqrt, subtract, whole_index,
};

use super::memory::Reach;
use super::{Machine, Pass, RunError, UNITS_PER_RUN};
use crate::bars::Bars;
use crate::instruction::{BinaryOp, Comparison, Equality, Final, Instruction, UnaryOp};
use crate::program::Ring;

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
                state,
                from,
                last,
                range_end,
            } => {
                let passes = range_passes(self.nums.get(from.0), self.nums.get(last.0), range_end);
                self.words.set(state.0, 0);
                self.words.set(state.0.saturating_add(1), passes);
            }
            Instruction::RangeNext {
                state,
                variable,
                from,
                done,
            } => {
                let pass = self.words.get(state.0);
                if pass == self.words.get(state.0.saturating_add(1)) {
                    return Next::At(done);
                }
                let value = range_value(self.nums.get(from.0), pass);
                self.nums.set(variable.0, value);
                self.words.set(state.0, pass.saturating_add(1));
            }
            Instruction::StartNums {
                to,
                first,
                slot,
                count,
            } => {
                let is_first_bar = self.closed == 0;
                for by in 0..count {
                    let [target, from, place] =
                        [to.0, first.0, slot].map(|at| at.saturating_add(by));
                    self.nums.start(target, from, place, is_first_bar);
                }
            }
            Instruction::StartWords {
                to,
                first,
                slot,
                count,
            } => {
                let is_first_bar = self.closed == 0;
                for by in 0..count {
                    let [target, from, place] =
                        [to.0, first.0, slot].map(|at| at.saturating_add(by));
                    self.words.start(target, from, place, is_first_bar);
                }
            }
            Instruction::SaveNums { slot, from, count } => {
                for by in 0..self.if_closing(count) {
                    self.nums
                        .save(slot.saturating_add(by), from.0.saturating_add(by));
                }
            }
            Instruction::SaveWords { slot, from, count } => {
                for by in 0..self.if_closing(count) {
                    self.words
                        .save(slot.saturating_add(by), from.0.saturating_add(by));
                }
            }
            Instruction::NumHistory {
                to,
                now,
                series,
                back,
                count,
            } => {
                let bars_ago = whole_index(self.nums.get(back.0));
                for by in 0..count {
                    let value = match bars_ago {
                        Some(0) => self.nums.get(now.0.saturating_add(by)),
                        Some(bars_back) => {
                            let ring = ring_at(&self.program.num_rings, series.saturating_add(by));
                            self.nums.history(ring, self.reach(bars_back))
                        }
                        None => chartscript_maths::NA,
                    };
                    self.nums.set(to.0.saturating_add(by), value);
                }
            }
            Instruction::WordHistory {
                to,
                now,
                series,
                back,
                count,
            } => {
                let bars_ago = whole_index(self.nums.get(back.0));
                for by in 0..count {
                    let value = match bars_ago {
                        Some(0) => self.words.get(now.0.saturating_add(by)),
                        Some(bars_back) => {
                            let ring = ring_at(&self.program.word_rings, series.saturating_add(by));
                            self.words.history(ring, self.reach(bars_back))
                        }
                        None => 0,
                    };
                    self.words.set(to.0.saturating_add(by), value);
                }
            }
            Instruction::KeepNums {
                series,
                from,
                count,
            } => {
                for by in 0..self.if_closing(count) {
                    let ring = ring_at(&self.program.num_rings, series.saturating_add(by));
                    self.nums.keep(ring, from.0.saturating_add(by), self.closed);
                }
            }
            Instruction::KeepWords {
                series,
                from,
                count,
            } => {
                for by in 0..self.if_closing(count) {
                    let ring = ring_at(&self.program.word_rings, series.saturating_add(by));
                    self.words
                        .keep(ring, from.0.saturating_add(by), self.closed);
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
        }
        Next::Onward
    }

    /// `count` in a run that closes its bar, and 0 in a tick, which leaves nothing for a later run.
    const fn if_closing(&self, count: u32) -> u32 {
        match self.pass {
            Pass::Close => count,
            Pass::Tick => 0,
        }
    }

    const fn reach(&self, back: u32) -> Reach {
        Reach {
            bar: self.closed,
            back,
        }
    }

    /// The row `back` bars ago, if there's one.
    fn row_back(&self, back: Option<u32>) -> Option<usize> {
        self.closed.checked_sub(usize::try_from(back?).ok()?)
    }
}

/// The ring of `series`. One that isn't there keeps nothing.
fn ring_at(rings: &[Ring], series: u32) -> Ring {
    let found = usize::try_from(series).ok().and_then(|at| rings.get(at));
    found.copied().unwrap_or(Ring {
        start: 0,
        bars: 0,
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
