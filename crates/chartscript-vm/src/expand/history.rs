//! The steps that start, read and keep what lasts from bar to bar.

use super::storage::Run;
use super::{Expander, Frame};
use crate::FALLBACK_BARS;
use crate::instruction::Instruction;
use crate::ir::{Address, History, HistoryRead, Lasting, ReadOf, State, When};
use crate::program::{BarField, Origin};
use crate::registers::{Num, Registers, Size, Text, Word};
use crate::settings::InputValue;

impl<'a> Expander<'a> {
    /// Expands `lasting`. `None` if it's about something that isn't there, which is a bug.
    pub(super) fn lasting(
        &mut self,
        frame: &Frame<'a>,
        lasting: Lasting,
        origin: Origin,
    ) -> Option<()> {
        match lasting {
            Lasting::Start(state, first) => self.start_state(frame, state, first, origin),
            Lasting::Save(state) => self.save_state(frame, state, origin),
            Lasting::When(head) => self.when(frame, head, origin),
            Lasting::Read(read) => return self.read_history(frame, read, origin),
            Lasting::Keep(index) => {
                let history = frame.body.histories.get(index)?;
                let kept = frame.start.first_history.checked_add(index)?;
                return self.keep_history(frame, history, kept, origin);
            }
        }
        Some(())
    }

    /// Starts `state` with `first`, or with what the last closed bar left.
    fn start_state(
        &mut self,
        frame: &Frame<'a>,
        state: State,
        first: Registers<Address>,
        origin: Origin,
    ) {
        self.storage.note_state(state.size, origin);
        let slot = frame.start.slots.plus(state.slot);
        let to = self.registers_of(frame, state.variable);
        let from = self.registers_of(frame, first);
        if state.size.nums > 0 {
            self.write(
                Instruction::StartNums {
                    to: to.num,
                    first: from.num,
                    slot: slot.nums,
                    count: state.size.nums,
                },
                origin,
            );
        }
        if state.size.words > 0 {
            self.write(
                Instruction::StartWords {
                    to: to.word,
                    first: from.word,
                    slot: slot.words,
                    count: state.size.words,
                },
                origin,
            );
        }
    }

    /// Leaves the value of `state` for the next bar.
    fn save_state(&mut self, frame: &Frame<'a>, state: State, origin: Origin) {
        let slot = frame.start.slots.plus(state.slot);
        let from = self.registers_of(frame, state.variable);
        if state.size.nums > 0 {
            self.write(
                Instruction::SaveNums {
                    slot: slot.nums,
                    from: from.num,
                    count: state.size.nums,
                },
                origin,
            );
        }
        if state.size.words > 0 {
            self.write(
                Instruction::SaveWords {
                    slot: slot.words,
                    from: from.word,
                    count: state.size.words,
                },
                origin,
            );
        }
    }

    /// Decides whether the block of a `when` runs, and leaves its condition for the next bar.
    fn when(&mut self, frame: &Frame<'a>, head: When, origin: Origin) {
        self.storage.note_state(Size::WORD, origin);
        self.write(
            Instruction::When {
                timing: head.timing,
                condition: self.word(frame, head.condition),
                slot: frame.start.slots.words.saturating_add(head.slot),
                done: frame.first_label.saturating_add(head.done),
            },
            origin,
        );
    }

    /// Reads history: a bar's from the node's inputs, and any other from a ring.
    fn read_history(&mut self, frame: &Frame<'a>, read: HistoryRead, origin: Origin) -> Option<()> {
        let field = match read.of {
            ReadOf::Bar(field) => field,
            ReadOf::Column(input) => match self.inputs.get(input)? {
                Some(InputValue::Column(field)) => *field,
                _ => return None,
            },
            ReadOf::Computed(value) => {
                let history = History {
                    now: value,
                    state: None,
                };
                let kept = self.storage.add(&history, Size::default());
                self.read_kept(frame, read, (kept, value), origin)?;
                // Nothing else reads it.
                self.storage.close(kept)?;
                return Some(());
            }
            ReadOf::Name(index) => {
                let history = frame.body.histories.get(index)?;
                let kept = frame.start.first_history.checked_add(index)?;
                let now = moved(history.now, read.offset);
                return self.read_kept(frame, read, (kept, now), origin);
            }
            ReadOf::Input(index) => {
                let history = self.script.input_histories.get(index)?;
                let now = moved(history.now, read.offset);
                return self.read_kept(frame, read, (index, now), origin);
            }
        };
        let to = self.registers_of(frame, read.to);
        let back = self.num(frame, read.back);
        self.read_bar(to, field, back, origin);
        Some(())
    }

    /// Reads the history `of.0`, whose values of this bar are at `of.1`.
    fn read_kept(
        &mut self,
        frame: &Frame<'a>,
        read: HistoryRead,
        of: (usize, Registers<Address>),
        origin: Origin,
    ) -> Option<()> {
        let (history, value) = of;
        let to = self.registers_of(frame, read.to);
        let now = self.registers_of(frame, value);
        let back = self.num(frame, read.back);
        let keep = matches!(read.of, ReadOf::Computed(_));
        let bars = self.constants.reach(back.0).unwrap_or(FALLBACK_BARS);
        self.storage
            .note_read(history, (read.offset, read.size), bars, origin);
        let ring = u32::try_from(history).ok()?;
        if read.size.nums > 0 {
            self.write(
                Instruction::NumHistory {
                    to: to.num,
                    now: now.num,
                    ring,
                    value: u8::try_from(read.offset.nums).ok()?,
                    count: u8::try_from(read.size.nums).ok()?,
                    back,
                    keep,
                },
                origin,
            );
        }
        if read.size.words > 0 {
            self.write(
                Instruction::WordHistory {
                    to: to.word,
                    now: now.word,
                    ring,
                    value: u8::try_from(read.offset.words).ok()?,
                    count: u8::try_from(read.size.words).ok()?,
                    back,
                    keep,
                },
                origin,
            );
        }
        Some(())
    }

    fn read_bar(&mut self, to: Registers<u32>, field: BarField, back: Num<u32>, origin: Origin) {
        self.write(
            if field == BarField::IsClosed {
                Instruction::IsClosed { to: to.word, back }
            } else {
                Instruction::BarNum {
                    to: to.num,
                    field,
                    back,
                }
            },
            origin,
        );
    }

    /// Keeps this bar's value of `history`, the one at `kept` among all of them, at the end of the
    /// copy it's in.
    pub(super) fn keep_history(
        &mut self,
        frame: &Frame<'a>,
        history: &History,
        kept: usize,
        origin: Origin,
    ) -> Option<()> {
        let (nums, words) = self.storage.close(kept)?;
        let now = self.registers_of(frame, history.now);
        for Run { ring, first, count } in nums {
            self.write(
                Instruction::KeepNums {
                    ring,
                    from: Num(now.num.0.saturating_add(first)),
                    count,
                },
                origin,
            );
        }
        for Run { ring, first, count } in words {
            self.write(
                Instruction::KeepWords {
                    ring,
                    from: Word(now.word.0.saturating_add(first)),
                    count,
                },
                origin,
            );
        }
        Some(())
    }
}

/// `value`, from the registers `by` further in each file on.
fn moved(value: Registers<Address>, by: Size) -> Registers<Address> {
    Registers {
        num: Num(value.num.0.after(by.nums)),
        word: Word(value.word.0.after(by.words)),
        text: Text(value.text.0.after(by.texts)),
    }
}
