//! The loop that runs a program, one instruction after another.

use achart_indicator_maths::true_range;
use chartscript_maths::{
    abs, add, ceil, divide, equal, exp, floor, less, less_or_equal, log, max, min, multiply,
    negate, pow, range_passes, range_value, remainder, round, sqrt, subtract, whole_index,
};

use super::memory::Read;
use super::printer::Printer;
use super::{Machine, Pass, RunError, RunErrorKind, UNITS_PER_RUN};
use crate::bars::Bars;
use crate::instruction::{BinaryOp, Comparison, Equality, Final, Instruction, UnaryOp};
use crate::kernels::{Given, KernelKind};
use crate::lists::{ListChange, ListKind};
use crate::prices;
use crate::program::{Origin, Ring};
use crate::registers::{ListId, Num, Registers, Size, Text, Textless, Word};
use crate::texts::{MAX_TEXT_BYTES, SharedText};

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
            if instruction.pays_as_it_runs() {
                if let Err(error) = self.step_and_pay(instruction, next, &mut fuel) {
                    self.spent = UNITS_PER_RUN.saturating_sub(fuel);
                    return Err(error);
                }
                continue;
            }
            if let Next::At(target) = self.step(instruction, bars) {
                next = usize::try_from(target).unwrap_or(usize::MAX);
            }
        }
        self.spent = UNITS_PER_RUN.saturating_sub(fuel);
        Ok(())
    }

    /// Does what `instruction` says, and takes from `fuel` what depends on what it finds. It's one that
    /// [`pays_as_it_runs`](Instruction::pays_as_it_runs), and stands right before the instruction `next`. They're apart
    /// from the others, because a loop of ordinary instructions takes a quarter longer in WASM if one `match` runs all.
    fn step_and_pay(
        &mut self,
        instruction: Final,
        next: usize,
        fuel: &mut u32,
    ) -> Result<(), RunError> {
        if let Instruction::Print { template, from, .. } = instruction {
            return self.print(template, from, next, fuel);
        }
        if let Instruction::JoinTexts { to, a, b } = instruction {
            return self.join_texts(to, (a, b), next, fuel);
        }
        if let Instruction::CompareTexts { op, to, a, b } = instruction {
            return self.compare_texts((op, to), (a, b), next, fuel);
        }
        if let Instruction::ChangeList {
            change,
            list,
            place,
            item,
            nums,
            words,
        } = instruction
        {
            let given = (item, (nums, words));
            return self.change_list((change, list, place), given, next, fuel);
        }
        if let Instruction::CopyList { list, from } = instruction {
            return self.copy_list(list, from, next, fuel);
        }
        Ok(())
    }

    /// `to = a + b`, two texts. Pays for the bytes first.
    fn join_texts(
        &mut self,
        to: Text<u32>,
        (a, b): (Text<u32>, Text<u32>),
        next: usize,
        fuel: &mut u32,
    ) -> Result<(), RunError> {
        let (left, right) = (self.texts.shared(a.0), self.texts.shared(b.0));
        let bytes = left.bytes().saturating_add(right.bytes());
        self.take_units(prices::text_bytes(bytes), next, fuel)?;
        if bytes > MAX_TEXT_BYTES {
            let kind = RunErrorKind::TextTooLong { bytes };
            return Err(self.error_at(self.last_paid_for(next), kind));
        }
        self.texts.set(to.0, left.joined(right, &mut self.making));
        Ok(())
    }

    /// `to = a op b`, two texts. Pays first for the bytes of the shorter.
    fn compare_texts(
        &mut self,
        (op, to): (Equality, Word<u32>),
        (a, b): (Text<u32>, Text<u32>),
        next: usize,
        fuel: &mut u32,
    ) -> Result<(), RunError> {
        let (left, right) = (self.texts.shared(a.0), self.texts.shared(b.0));
        let shorter = left.bytes().min(right.bytes());
        self.take_units(prices::compared_bytes(shorter), next, fuel)?;
        let holds = (left == right) == (op == Equality::Equal);
        self.words.set(to.0, u32::from(holds));
        Ok(())
    }

    /// Makes `change` to the list `list`, at the place in `place` and with the item at `item`, which has `size` numbers
    /// and words. Pays first for the items that it moves.
    fn change_list(
        &mut self,
        (change, list, place): (ListChange, ListId<u32>, Num<u32>),
        (item, size): (Registers<u32>, (u8, u8)),
        next: usize,
        fuel: &mut u32,
    ) -> Result<(), RunError> {
        // A `push` and a `clear` have no place, and don't look at this.
        let at = (list.0, whole_index(self.nums.get(place.0)));
        let lists = &self.program.lists;
        let units = self.lists.units_of_change(lists, change, at);
        self.take_units(units, next, fuel)?;
        let values = (
            self.nums.slice(item.num.0, size.0.into()),
            self.words.slice(item.word.0, size.1.into()),
        );
        self.lists.change(lists, change, at, values);
        Ok(())
    }

    /// Declares `list` as a copy of `from`, and pays first for its items. A `state` takes the copy on the first bar only.
    fn copy_list(
        &mut self,
        list: ListId<u32>,
        from: ListId<u32>,
        next: usize,
        fuel: &mut u32,
    ) -> Result<(), RunError> {
        let units = self.lists.units_of_copy(&self.program.lists, from.0);
        self.take_units(units, next, fuel)?;
        let lists = &self.program.lists;
        let found = usize::try_from(list.0).ok().and_then(|at| lists.get(at));
        let is_state = found.is_some_and(|known| known.kind == ListKind::State);
        if self.is_first_bar() || !is_state {
            self.lists.copy(lists, list.0, from.0);
        }
        Ok(())
    }

    /// Takes `units` from `fuel` for the instruction right before `next`, which knows only now what it costs.
    fn take_units(&self, units: u32, next: usize, fuel: &mut u32) -> Result<(), RunError> {
        let Some(left) = fuel.checked_sub(units) else {
            *fuel = 0;
            return Err(self.no_fuel_at(self.last_paid_for(next)));
        };
        *fuel = left;
        Ok(())
    }

    /// The operation of the instruction right before `next`, which pays as it runs and so ends its stretch: the last
    /// that the stretch's charge pays for.
    fn last_paid_for(&self, next: usize) -> Option<Origin> {
        let before = self.program.instructions.get(..next)?;
        let (units, first) = before.iter().rev().find_map(|instruction| {
            if let Instruction::Charge { units, costs } = *instruction {
                Some((units, usize::try_from(costs).ok()?))
            } else {
                None
            }
        })?;
        let mut paid = 0_u32;
        let mut costs = self.program.costs.iter().skip(first);
        let last = costs.find(|cost| {
            paid = paid.saturating_add(cost.units);
            paid >= units
        });
        last.map(|cost| cost.origin)
    }

    /// Puts the item `at` a place of a list in the registers from `to` on, or empty values if there's none: the `size`
    /// numbers and words that come after its first `skipped`.
    fn read_item(
        &mut self,
        at: (u32, Option<u32>),
        to: Registers<u32>,
        skipped: (u8, u8),
        size: (u8, u8),
    ) {
        let found = self.lists.at(&self.program.lists, at);
        let (nums, words) = found.unwrap_or_default();
        let part = nums.iter().skip(skipped.0.into()).copied();
        self.nums.fill(to.num.0, size.0.into(), part);
        let word_part = words.iter().skip(skipped.1.into()).copied();
        self.words.fill(to.word.0, size.1.into(), word_part);
    }

    /// Does what `instruction` says, unless it's a charge or it pays as it runs.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per instruction, which is the whole of the VM's instruction set"
    )]
    fn step(&mut self, instruction: Final, bars: &Bars<'_>) -> Next {
        match instruction {
            // `execute` sees to the charge, and `step_and_pay` to the others, because they need the fuel.
            Instruction::Charge { .. }
            | Instruction::Print { .. }
            | Instruction::JoinTexts { .. }
            | Instruction::CompareTexts { .. }
            | Instruction::CopyList { .. }
            | Instruction::ChangeList { .. } => {}
            Instruction::DeclareList { list } => self.lists.declare(&self.program.lists, list.0),
            Instruction::ChooseList { list, from } => {
                self.lists.choose(&self.program.lists, list.0, from.0);
            }
            Instruction::ListAt {
                to,
                list,
                place,
                first,
                nums,
                words,
            } => {
                let about = whole_index(self.nums.get(place.0));
                self.read_item((list.0, about), to, first, (nums, words));
            }
            Instruction::ListSize { to, list } => {
                let size = self.lists.size(&self.program.lists, list.0);
                self.nums.set(to.0, f64::from(size));
            }
            Instruction::ListNext {
                counter,
                list,
                to,
                nums,
                words,
                done,
            } => {
                let pass = self.words.get(counter.0);
                if pass >= self.lists.size(&self.program.lists, list.0) {
                    return Next::At(done);
                }
                self.words.set(counter.0, pass.saturating_add(1));
                self.read_item((list.0, Some(pass)), to, (0, 0), (nums, words));
            }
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
            Instruction::CopyTexts { to, from, count } => self.texts.copy(to.0, from.0, count),
            Instruction::SetNum { to, value } => self.nums.set(to.0, value.number()),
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
                let keeps = keep && self.pass == Pass::Close;
                self.nums.read_and_keep(found, read, keeps);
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
                let keeps = keep && self.pass == Pass::Close;
                self.words.read_and_keep(found, read, keeps);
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
            Instruction::Fire { signal, from, size } => {
                let index = usize::try_from(signal).unwrap_or(usize::MAX);
                let found = self.program.signals.get(index);
                let word = self.words.get(from.word.0);
                let fires = found.is_some_and(|known| known.kind.fires_with(word));
                // Only an alert has a text. An order names a register there that means nothing.
                let message = if size.unpacked().texts > 0 {
                    self.texts.shared(from.text.0)
                } else {
                    SharedText::default()
                };
                if fires && self.firing.fire(signal, self.closed, message) {
                    let first = found.map_or(Size::default(), |fired| fired.first);
                    for by in 0..size.unpacked().nums {
                        let value = self.nums.get(from.num.0.saturating_add(by));
                        put(&mut self.effects.nums, first.nums.saturating_add(by), value);
                    }
                    for by in 0..size.unpacked().words {
                        let value = self.words.get(from.word.0.saturating_add(by));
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
        to: Textless<u32>,
        args: Textless<u32>,
        bars: &Bars<'_>,
    ) {
        let mut given = Given {
            nums: [chartscript_maths::NA; 2],
            // A kernel without a word among its arguments doesn't look at it.
            word: self.words.get(args.word.0),
            bar: bars.whole(self.closed),
        };
        let first = args.num.0;
        let places = first..first.saturating_add(kind.args().nums);
        for (number, place) in given.nums.iter_mut().zip(places) {
            *number = self.nums.get(place);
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

    /// Runs the `value_when` at the index `call`, whose `src` has `size` numbers and words, on the arguments at
    /// `args`. What it gives goes to `to`.
    fn value_when(&mut self, call: u32, size: (u8, u8), to: Textless<u32>, args: Textless<u32>) {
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
            // The rings count only the bars where the condition held.
            bar: *times_held,
            back: Some(kept.back(holds)),
        };
        let of_nums = read(to.num.0, args.num.0, size.0);
        let of_words = read(to.word.0, args.word.0.saturating_add(1), size.1);
        let keeps = holds && self.pass == Pass::Close;
        if let Some(ring) = kept.nums {
            let found = ring_at(&self.program.num_rings, ring);
            self.nums.read_and_keep(found, of_nums, keeps);
        }
        if let Some(ring) = kept.words {
            let found = ring_at(&self.program.word_rings, ring);
            self.words.read_and_keep(found, of_words, keeps);
        }
        if keeps {
            *times_held = times_held.saturating_add(1);
        }
    }

    /// Makes the text of the template at `index`, with its values from `from` on, and pays for its bytes from `fuel`.
    /// The print stands right before the instruction `next`.
    fn print(
        &mut self,
        index: u32,
        from: Registers<u32>,
        next: usize,
        fuel: &mut u32,
    ) -> Result<(), RunError> {
        let templates = &self.program.templates;
        let found = usize::try_from(index).ok().and_then(|at| templates.get(at));
        let Some(template) = found else {
            return Ok(());
        };
        let mut to = Printer::new(&mut self.making, fuel);
        let num = |place: u32| self.nums.get(from.num.0.saturating_add(place));
        let word = |place: u32| self.words.get(from.word.0.saturating_add(place));
        let text = |place: u32| self.texts.get(from.text.0.saturating_add(place));
        let kind = if template.write(&mut to, num, word, text).is_err() {
            RunErrorKind::OutOfFuel
        } else if to.bytes() > MAX_TEXT_BYTES {
            RunErrorKind::TextTooLong { bytes: to.bytes() }
        } else {
            self.texts.set(from.text.0, SharedText::new(&self.making));
            return Ok(());
        };
        Err(self.error_at(self.last_paid_for(next), kind))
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
        UnaryOp::Log => log(x),
        UnaryOp::Exp => exp(x),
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
        BinaryOp::Power => pow(a, b),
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
