//! The program as it's written: instructions with their charges, and labels until every jump's
//! target is known.

use alloc::vec::Vec;

use crate::instruction::{File, Final, Instruction};
use crate::program::{CallSite, Cost, Origin};
use crate::registers::Size;

#[derive(Debug, Default)]
pub(super) struct Writer {
    pub(super) instructions: Vec<Final>,
    pub(super) costs: Vec<Cost>,
    pub(super) calls: Vec<CallSite>,
    /// The registers the instructions so far use, up to the last in each file.
    pub(super) registers: Size,
    labels: Vec<Label>,
    /// The charge of the stretch being written, if it has one yet ([`Instruction::Charge`]).
    charge: Option<usize>,
}

/// Where a label is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Label {
    /// Nowhere yet, and nothing jumps to it.
    Unplaced,
    /// Nowhere yet, and a jump goes to it.
    Awaited,
    /// Before the instruction at this index.
    At(u32),
}

impl Writer {
    /// Adds `units` for the operation at `origin` to the stretch's charge.
    pub(super) fn charge(&mut self, units: u32, origin: Origin) {
        let costs = length(&self.costs);
        self.costs.push(Cost { units, origin });
        let open = self
            .charge
            .and_then(|index| self.instructions.get_mut(index));
        if let Some(Instruction::Charge { units: total, .. }) = open {
            *total = total.saturating_add(units);
            return;
        }
        self.charge = Some(self.instructions.len());
        self.push(Instruction::Charge { units, costs });
    }

    /// Adds `instruction`, whose jump target is a label.
    pub(super) fn push(&mut self, instruction: Final) {
        for used in instruction.uses() {
            let end = used.first.saturating_add(used.count);
            let registers = match used.file {
                File::Num => &mut self.registers.nums,
                File::Word => &mut self.registers.words,
                File::Text => &mut self.registers.texts,
            };
            *registers = end.max(*registers);
        }
        self.instructions.push(instruction);
        if instruction.pays_as_it_runs() {
            // What comes after it is paid for after it, so that a run stops where one in source order would.
            self.charge = None;
        }
        if let Some(target) = instruction.target() {
            self.charge = None;
            if let Some(label) = self
                .label_mut(target)
                .filter(|label| **label == Label::Unplaced)
            {
                *label = Label::Awaited;
            }
        }
    }

    /// Makes `count` labels and gives the first.
    pub(super) fn new_labels(&mut self, count: u32) -> u32 {
        let first = length(&self.labels);
        self.labels.extend((0..count).map(|_| Label::Unplaced));
        first
    }

    /// Puts `label`, the start of a loop, before the next instruction. A stretch starts there.
    pub(super) fn place_start(&mut self, label: u32) {
        let next = length(&self.instructions);
        if let Some(place) = self.label_mut(label) {
            *place = Label::At(next);
        }
        self.charge = None;
    }

    /// Puts `label`, which only jumps before it go to, before the next instruction. If there are
    /// none, the stretch goes on: a call without an early `return` shares its caller's charge, and
    /// so does what follows an `if` whose branches all return but the last.
    pub(super) fn place_label(&mut self, label: u32) {
        if self
            .label_mut(label)
            .is_some_and(|place| *place == Label::Awaited)
        {
            self.place_start(label);
        }
    }

    fn label_mut(&mut self, label: u32) -> Option<&mut Label> {
        self.labels.get_mut(usize::try_from(label).ok()?)
    }

    /// Adds a call and gives its index.
    pub(super) fn add_call(&mut self, call: CallSite) -> u32 {
        let index = length(&self.calls);
        self.calls.push(call);
        index
    }

    /// Points every jump at its instruction, every read of history at its ring, which `ring_of` finds,
    /// and every register at where it ends up, which `register_at` says. `None` if a label or
    /// a ring it uses isn't there.
    pub(super) fn finish(
        &mut self,
        ring_of: impl Fn(File, u32, u8) -> Option<(u32, u8)>,
        register_at: impl Fn(File, u32) -> u32,
    ) -> Option<()> {
        let labels = &self.labels;
        for instruction in &mut self.instructions {
            if let Instruction::NumHistory { ring, value, .. } = instruction {
                (*ring, *value) = ring_of(File::Num, *ring, *value)?;
            }
            if let Instruction::WordHistory { ring, value, .. } = instruction {
                (*ring, *value) = ring_of(File::Word, *ring, *value)?;
            }
            let target = match instruction.target() {
                Some(label) => match *labels.get(usize::try_from(label).ok()?)? {
                    Label::At(target) => target,
                    Label::Unplaced | Label::Awaited => return None,
                },
                // An instruction without a target doesn't use it.
                None => 0,
            };
            *instruction = instruction.relocated(&register_at, |list| list, |_| target);
        }
        Some(())
    }
}

/// The length of `list`, all of which are far below the end of a `u32`: an operation adds a few
/// entries at most.
fn length<T>(list: &[T]) -> u32 {
    u32::try_from(list.len()).unwrap_or(u32::MAX)
}
