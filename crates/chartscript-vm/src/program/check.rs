//! The check of a finished program: everything an instruction names exists. The VM relies on it,
//! and never panics even so.

use super::Program;
use crate::instruction::{Access, File, Final};

impl Program {
    /// Whether every register, jump target and cost an instruction names exists, and no
    /// instruction writes a register that's filled before the run.
    pub(crate) fn is_sound(&self) -> bool {
        self.origins.len() == self.instructions.len()
            && self
                .instructions
                .iter()
                .all(|instruction| self.has_all_of(*instruction))
    }

    fn has_all_of(&self, instruction: Final) -> bool {
        let mut registers_exist = true;
        instruction.each_use(|used| {
            let (filled, total) = match used.file {
                File::Num => (self.nums.len(), self.registers.nums),
                File::Word => (self.words.len(), self.registers.words),
            };
            let exists = used
                .first
                .checked_add(used.count)
                .is_some_and(|end| end <= total);
            let writable = match used.access {
                Access::Read => true,
                Access::Write => usize::try_from(used.first).is_ok_and(|first| first >= filled),
            };
            registers_exist = registers_exist && exists && writable;
        });
        let target_exists = instruction
            .target()
            .is_none_or(|target| is_within(target, self.instructions.len()));
        let cost_exists = if let Final::Charge { costs, .. } = instruction {
            is_within(costs, self.costs.len())
        } else {
            true
        };
        registers_exist && target_exists && cost_exists
    }
}

/// Whether `index` is at most `length`. A jump past the last instruction ends the run.
fn is_within(index: u32, length: usize) -> bool {
    usize::try_from(index).is_ok_and(|at| at <= length)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use chartscript_syntax::Span;

    use crate::instruction::{Final, UnaryOp};
    use crate::program::{Fill, Origin, Program};
    use crate::registers::{Num, Size, Word};

    /// A program of one instruction, with one filled register and one other in each file.
    fn program(instruction: Final) -> Program {
        let origin = Origin {
            span: Span::new(0, 0),
            call: None,
        };
        Program {
            instructions: vec![instruction],
            origins: vec![origin],
            costs: vec![],
            calls: vec![],
            nums: vec![Fill::Constant(1.0)],
            words: vec![Fill::Constant(1)],
            registers: Size { nums: 2, words: 2 },
            operations: 0,
        }
    }

    fn negate(to: u32, x: u32) -> Final {
        Final::Unary {
            op: UnaryOp::Negate,
            to: Num(to),
            x: Num(x),
        }
    }

    #[test]
    fn a_program_names_only_what_it_has() {
        for (instruction, sound) in [
            (negate(1, 0), true),
            (negate(1, 1), true),
            (negate(2, 0), false),
            (negate(1, 2), false),
            (negate(0, 1), false),
            (copy(1, 1), true),
            (copy(1, 2), false),
            (copy(u32::MAX, 1), false),
            (
                Final::Not {
                    to: Word(1),
                    x: Word(0),
                },
                true,
            ),
            (
                Final::Not {
                    to: Word(0),
                    x: Word(1),
                },
                false,
            ),
            (
                Final::Not {
                    to: Word(2),
                    x: Word(0),
                },
                false,
            ),
            (Final::Jump { to: 1 }, true),
            (Final::Jump { to: 2 }, false),
            (Final::Charge { units: 1, costs: 0 }, true),
            (Final::Charge { units: 1, costs: 1 }, false),
        ] {
            assert_eq!(program(instruction).is_sound(), sound, "{instruction}");
        }
        let mut without_origin = program(negate(1, 0));
        without_origin.origins.clear();
        assert!(!without_origin.is_sound(), "each instruction has an origin");
    }

    fn copy(to: u32, count: u32) -> Final {
        Final::CopyNums {
            to: Num(to),
            from: Num(0),
            count,
        }
    }
}
