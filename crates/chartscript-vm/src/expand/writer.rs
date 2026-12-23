//! The program as it's written: instructions with their charges, and labels until every jump's
//! target is known.

use alloc::vec::Vec;

use crate::instruction::{Final, Instruction};
use crate::program::{CallSite, Cost, Origin};

/// Where a label is before it's placed. No program is that long.
const UNPLACED: u32 = u32::MAX;

/// The same, once a jump goes to it.
const AWAITED: u32 = u32::MAX - 1;

#[derive(Debug, Default)]
pub(super) struct Writer {
    pub(super) instructions: Vec<Final>,
    pub(super) origins: Vec<Origin>,
    pub(super) costs: Vec<Cost>,
    pub(super) calls: Vec<CallSite>,
    /// The instruction each label is at.
    labels: Vec<u32>,
    /// The charge that pays for the stretch being written, if it has one yet. A stretch ends at a
    /// jump and at a label, so its operations all run or none does.
    charge: Option<usize>,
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
        self.push(Instruction::Charge { units, costs }, origin);
    }

    /// Adds `instruction`, whose jump target is a label.
    pub(super) fn push(&mut self, instruction: Final, origin: Origin) {
        self.instructions.push(instruction);
        self.origins.push(origin);
        if let Some(label) = instruction.target() {
            self.charge = None;
            if let Some(place) = self.label_mut(label).filter(|place| **place == UNPLACED) {
                *place = AWAITED;
            }
        }
    }

    /// Makes `count` labels and gives the first.
    pub(super) fn new_labels(&mut self, count: u32) -> u32 {
        let first = length(&self.labels);
        self.labels.extend((0..count).map(|_| UNPLACED));
        first
    }

    /// Puts `label` before the next instruction.
    pub(super) fn place_label(&mut self, label: u32) {
        let next = length(&self.instructions);
        if let Some(place) = self.label_mut(label) {
            *place = next;
        }
        self.charge = None;
    }

    /// Puts `label`, which only jumps before it go to, before the next instruction. If there are
    /// none, the code before and after it always runs together, under one charge.
    pub(super) fn place_end(&mut self, label: u32) {
        if self.label_mut(label).is_some_and(|place| *place == AWAITED) {
            self.place_label(label);
        }
    }

    fn label_mut(&mut self, label: u32) -> Option<&mut u32> {
        self.labels.get_mut(usize::try_from(label).ok()?)
    }

    /// Adds a call and gives its index.
    pub(super) fn add_call(&mut self, call: CallSite) -> u32 {
        let index = length(&self.calls);
        self.calls.push(call);
        index
    }

    /// Points every jump at its instruction. `None` if a label it uses was never placed.
    pub(super) fn finish(mut self) -> Option<Self> {
        for instruction in &mut self.instructions {
            if let Some(label) = instruction.target() {
                let target = *self.labels.get(usize::try_from(label).ok()?)?;
                if target >= AWAITED {
                    return None;
                }
                *instruction = instruction.relocated(|num| num, |word| word, |_| target);
            }
        }
        Some(self)
    }
}

/// The length of `list`, all of which are far below the end of a `u32`: an operation adds a few
/// entries at most.
fn length<T>(list: &[T]) -> u32 {
    u32::try_from(list.len()).unwrap_or(u32::MAX)
}
