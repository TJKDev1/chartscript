//! The steps that start, read and keep what lasts from bar to bar.

use super::{Expander, Frame};
use crate::FALLBACK_BARS;
use crate::instruction::{Final, Instruction};
use crate::ir::{Address, HistoryRead, Lasting, ReadOf, Series, State};
use crate::program::{BarField, Origin};
use crate::registers::{Num, Registers, Size, Word};
use crate::settings::InputValue;

impl<'a> Expander<'a> {
    /// Writes `instruction` and notes what it leaves in its registers.
    fn write(&mut self, instruction: Final, origin: Origin) {
        self.constants.note(instruction);
        self.writer.push(instruction, origin);
    }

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
            Lasting::Read(read) => return self.read_history(frame, read, origin),
            Lasting::Keep(index) => {
                let series = frame.body.series.get(index)?;
                let kept = frame.kept.series.checked_add(index)?;
                return self.keep_series(frame, series, kept, origin);
            }
        }
        Some(())
    }

    /// Starts `state` with `first`, or with what the bar before left.
    fn start_state(
        &mut self,
        frame: &Frame<'a>,
        state: State,
        first: Registers<Address>,
        origin: Origin,
    ) {
        self.storage.note_state(state.size, origin);
        let slot = frame.kept.slots.plus(state.slot);
        let to = self.registers_of(frame, state.variable);
        let from = self.registers_of(frame, first);
        if state.size.nums > 0 {
            let start = Instruction::StartNums {
                to: to.num,
                first: from.num,
                slot: slot.nums,
                count: state.size.nums,
            };
            self.write(start, origin);
        }
        if state.size.words > 0 {
            let start = Instruction::StartWords {
                to: to.word,
                first: from.word,
                slot: slot.words,
                count: state.size.words,
            };
            self.write(start, origin);
        }
    }

    /// Leaves the value of `state` for the next bar.
    fn save_state(&mut self, frame: &Frame<'a>, state: State, origin: Origin) {
        let slot = frame.kept.slots.plus(state.slot);
        let from = self.registers_of(frame, state.variable);
        if state.size.nums > 0 {
            let save = Instruction::SaveNums {
                slot: slot.nums,
                from: from.num,
                count: state.size.nums,
            };
            self.write(save, origin);
        }
        if state.size.words > 0 {
            let save = Instruction::SaveWords {
                slot: slot.words,
                from: from.word,
                count: state.size.words,
            };
            self.write(save, origin);
        }
    }

    /// Reads history.
    fn read_history(&mut self, frame: &Frame<'a>, read: HistoryRead, origin: Origin) -> Option<()> {
        let to = self.registers_of(frame, read.to);
        let back = self.num(frame, read.back);
        let script = self.script;
        let (kept, series) = match read.of {
            ReadOf::Bar(field) => {
                self.read_bar(to, field, back, origin);
                return Some(());
            }
            ReadOf::Column(input) => {
                let Some(InputValue::Column(field)) = self.inputs.get(input).copied()? else {
                    return None;
                };
                self.read_bar(to, field, back, origin);
                return Some(());
            }
            ReadOf::Computed(value) => {
                let kept = self.storage.add_computed(read.size);
                let now = self.registers_of(frame, value);
                let first = self.storage.first_of(kept)?;
                let found = SeriesRead {
                    kept,
                    to,
                    now,
                    series: first,
                    size: read.size,
                    back,
                };
                self.read_series(found, origin);
                self.keep_nums(first.nums, now.num, read.size.nums, origin);
                self.keep_words(first.words, now.word, read.size.words, origin);
                return Some(());
            }
            ReadOf::Name(index) => (
                frame.kept.series.checked_add(index)?,
                frame.body.series.get(index)?,
            ),
            ReadOf::Input(index) => (index, script.series.get(index)?),
        };
        let place = |registers: &[u32], offset| {
            let found = registers.binary_search(&offset).unwrap_or(0);
            u32::try_from(found).ok()
        };
        let first = self.storage.first_of(kept)?.plus(Size {
            nums: place(&series.nums, read.offset.nums)?,
            words: place(&series.words, read.offset.words)?,
        });
        let now = self.registers_of(frame, moved(series.now, read.offset));
        let found = SeriesRead {
            kept,
            to,
            now,
            series: first,
            size: read.size,
            back,
        };
        self.read_series(found, origin);
        Some(())
    }

    fn read_series(&mut self, read: SeriesRead, origin: Origin) {
        let SeriesRead {
            kept,
            to,
            now,
            series,
            size,
            back,
        } = read;
        let bars = self.constants.reach(back.0).unwrap_or(FALLBACK_BARS);
        self.storage.note_read(kept, bars, origin);
        if size.nums > 0 {
            let history = Instruction::NumHistory {
                to: to.num,
                now: now.num,
                series: series.nums,
                back,
                count: size.nums,
            };
            self.write(history, origin);
        }
        if size.words > 0 {
            let history = Instruction::WordHistory {
                to: to.word,
                now: now.word,
                series: series.words,
                back,
                count: size.words,
            };
            self.write(history, origin);
        }
    }

    fn read_bar(&mut self, to: Registers<u32>, field: BarField, back: Num<u32>, origin: Origin) {
        let read = if field == BarField::IsClosed {
            Instruction::BarWord {
                to: to.word,
                field,
                back,
            }
        } else {
            Instruction::BarNum {
                to: to.num,
                field,
                back,
            }
        };
        self.write(read, origin);
    }

    /// Keeps this bar's values of `series`, the value `kept`: one instruction for each run of
    /// registers side by side.
    pub(super) fn keep_series(
        &mut self,
        frame: &Frame<'a>,
        series: &Series,
        kept: usize,
        origin: Origin,
    ) -> Option<()> {
        let now = self.registers_of(frame, series.now);
        let mut first = self.storage.first_of(kept)?;
        for run in series.nums.chunk_by(|a, b| a.checked_add(1) == Some(*b)) {
            let from = Num(now.num.0.saturating_add(*run.first()?));
            let count = u32::try_from(run.len()).ok()?;
            self.keep_nums(first.nums, from, count, origin);
            first.nums = first.nums.saturating_add(count);
        }
        for run in series.words.chunk_by(|a, b| a.checked_add(1) == Some(*b)) {
            let from = Word(now.word.0.saturating_add(*run.first()?));
            let count = u32::try_from(run.len()).ok()?;
            self.keep_words(first.words, from, count, origin);
            first.words = first.words.saturating_add(count);
        }
        Some(())
    }

    fn keep_nums(&mut self, series: u32, from: Num<u32>, count: u32, origin: Origin) {
        if count > 0 {
            let keep = Instruction::KeepNums {
                series,
                from,
                count,
            };
            self.write(keep, origin);
        }
    }

    fn keep_words(&mut self, series: u32, from: Word<u32>, count: u32, origin: Origin) {
        if count > 0 {
            let keep = Instruction::KeepWords {
                series,
                from,
                count,
            };
            self.write(keep, origin);
        }
    }
}

/// A read of the series of one value.
#[derive(Clone, Copy, Debug)]
struct SeriesRead {
    /// The value, among all those kept.
    kept: usize,
    to: Registers<u32>,
    /// Where what's read is on this bar.
    now: Registers<u32>,
    /// The first series read in each file.
    series: Size,
    size: Size,
    back: Num<u32>,
}

/// `value`, from the registers `by` further in each file on.
const fn moved(value: Registers<Address>, by: Size) -> Registers<Address> {
    Registers {
        num: Num(value.num.0.after(by.nums)),
        word: Word(value.word.0.after(by.words)),
    }
}
