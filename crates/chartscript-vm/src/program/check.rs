//! The check of a finished program. The VM relies on what it proves, and never panics even so:
//!
//! - every register, slot, ring, output's value, alert, jump target, cost and call that's named exists, each
//!   filled register has a value of its file, and no instruction writes one;
//! - each of the outputs' values is drawn, and each colour they can have is in the table;
//! - one instruction makes each text, its numbers have no more decimals than can print, and an alert that takes it
//!   comes right after it, with no jump in between;
//! - each kernel takes its lengths, and one instruction runs it;
//! - each `value_when` has rings that hold its values, and one instruction runs it;
//! - one instruction declares each list that has items. A copy has items of the same size as its source, and room for
//!   as many. A change gives an item of the list's size, and a read stays inside an item. An entry that stands for one
//!   of several lists is never declared or changed, and only stands for lists with items of its size and no more rows
//!   than it says. Each list's items start where those of the one before it end;
//! - each ring starts where the one before it ends, and the memory a machine allocates is within the
//!   limits;
//! - at most one instruction keeps values in each ring;
//! - each charge is for something and is the sum of its operations' costs, and all of them add up to
//!   the program's operations that a run pays for and what they cost extra;
//! - everything an operation pays for stands after a charge in its own stretch, and every way back to
//!   the start of a loop goes through a charge, so nothing runs for free and nothing runs forever;
//! - each call is expanded from one before it, so the calls that led somewhere come to an end.
//!
//! It doesn't prove *when* an instruction runs. A `let` list could be changed before its declaration, and an entry
//! read before anything was chosen for it. The compiler writes neither. If it did, the first would change what an
//! earlier run left, and the second would read an empty list.
//!
//! It accepts an entry that chooses itself, or a ring of them. That's harmless: the machine notes the list that an
//! entry stands for when it's chosen, so finding it takes one step and never goes round.

use alloc::collections::BTreeSet;
use alloc::vec::Vec;

use chartscript_check::builtins::MAX_LENGTH;

use super::{BarField, Cost, Fill, NameKind, Program, Ring};
use crate::colors::{Color, ColorId};
use crate::effects::Signal;
use crate::instruction::{Access, File, Final, ListUse};
use crate::kernels::KernelCall;
use crate::lists::ListKind;
use crate::registers::{ListId, Size};
use crate::strategy::AccountField;
use crate::texts::Template;
use crate::value_when::ValueWhenCall;
use crate::{MAX_OPERATIONS, MAX_STORAGE};

/// The bytes of program and registers an operation takes at most (ADR 0023, "Consequences").
const BYTES_PER_OPERATION: u64 = 192;

impl Program {
    /// Whether everything in the [module's](self) list holds.
    pub(crate) fn is_sound(&self) -> bool {
        self.fills_fit()
            && self.rings_fit(File::Num)
            && self.rings_fit(File::Word)
            && self.rings_are_kept_once(File::Num)
            && self.rings_are_kept_once(File::Word)
            && self.memory_fits()
            && self.names_exist()
            && self.outputs_fit()
            && self.signals_fit()
            && self.texts_fit()
            && self.alerts_follow_their_texts()
            && self.kernels_fit()
            && self.value_whens_fit()
            && self.lists_fit()
            && self.colors_exist()
            && self.calls_end()
            && self.costs_add_up()
            && self.stretches_are_paid_for()
            && self
                .instructions
                .iter()
                .all(|instruction| self.has_all_of(*instruction))
    }

    /// Whether each filled register exists and gets a value of its file.
    fn fills_fit(&self) -> bool {
        let is_word = |field: BarField| field == BarField::IsClosed;
        let num_fits = |fill: &Fill<f64>| match fill {
            Fill::Constant(_) => true,
            Fill::Bar(field) => !is_word(*field),
            Fill::Account(field) => *field != AccountField::Side,
        };
        let word_fits = |fill: &Fill<u32>| match fill {
            Fill::Constant(_) => true,
            Fill::Bar(field) => is_word(*field),
            Fill::Account(field) => *field == AccountField::Side,
        };
        let exist =
            |fills: usize, registers: u32| u32::try_from(fills).is_ok_and(|n| n <= registers);
        exist(self.nums.len(), self.registers.nums)
            && exist(self.words.len(), self.registers.words)
            && exist(self.texts.len(), self.registers.texts)
            && self.nums.iter().all(num_fits)
            && self.words.iter().all(word_fits)
    }

    /// Whether the registers take no more than the most operations do, and the slots, rings, lists and kernels no
    /// more than a script may keep.
    fn memory_fits(&self) -> bool {
        let places = |rings: &[Ring]| {
            rings.iter().fold(0_u32, |total, ring| {
                total.saturating_add(ring.bars.saturating_mul(ring.count))
            })
        };
        let rings = Size {
            nums: places(&self.num_rings),
            words: places(&self.word_rings),
            texts: 0,
        };
        let kernels = self.kernels.iter().map(|call| call.window_bytes());
        let lists = self.lists.iter().map(|list| list.bytes());
        let kept = kernels
            .chain(lists)
            .fold(self.slots.bytes(), u64::saturating_add)
            .saturating_add(rings.bytes());
        let most = BYTES_PER_OPERATION.saturating_mul(u64::from(MAX_OPERATIONS));
        self.registers.register_bytes() <= most && kept <= MAX_STORAGE
    }

    /// Whether one instruction fires each alert and order, and their values follow each other.
    fn signals_fit(&self) -> bool {
        let fired = self.instructions.iter().filter_map(|found| found.fired());
        let own = (0..).zip(self.signals.iter().map(Signal::size));
        if !fired.eq(own) {
            return false;
        }
        let mut signals = self.signals.iter();
        let end = signals.try_fold(Size::default(), |next, signal| {
            (signal.first == next).then(|| next.plus(signal.size()))
        });
        end == Some(self.fires)
    }

    /// Whether each instruction that prints a template gives it its values, and each number in it can print.
    fn texts_fit(&self) -> bool {
        let mut printed = self.instructions.iter().filter_map(|found| found.printed());
        let size_of = |template: u32| {
            let found = self.templates.get(usize::try_from(template).ok()?);
            found.map(Template::size)
        };
        printed.all(|(template, size)| size_of(template) == Some(size))
            && self.templates.iter().all(Template::can_print)
    }

    /// Whether each alert that takes the last text a run printed comes right after it, and no jump leads in between. So
    /// it never fires with a text of another alert, or of another run.
    fn alerts_follow_their_texts(&self) -> bool {
        let targets = self.instructions.iter().filter_map(|found| found.target());
        let jumped_to: BTreeSet<u32> = targets.collect();
        let mut follows_print = false;
        for (at, instruction) in (0..).zip(&self.instructions) {
            follows_print = follows_print && !jumped_to.contains(&at);
            if let Some((index, _)) = instruction.fired() {
                let signal = usize::try_from(index)
                    .ok()
                    .and_then(|place| self.signals.get(place));
                if signal.is_some_and(|found| found.kind.takes_printed()) && !follows_print {
                    return false;
                }
            }
            follows_print = instruction.printed().is_some()
                || (follows_print
                    && matches!(instruction, Final::Charge { .. } | Final::CopyTexts { .. }));
        }
        true
    }

    /// Whether each kernel takes its lengths and its multiple, and one instruction runs it, which is of its kind.
    /// A kernel that ran twice on a bar would count it as two.
    fn kernels_fit(&self) -> bool {
        let run = self.instructions.iter().filter_map(|found| found.kernel());
        let listed = (0..).zip(self.kernels.iter().map(|call| call.kind));
        let suits = |call: &KernelCall| call.has_its_multiple() && call.start().is_ok();
        run.eq(listed) && self.kernels.iter().all(suits)
    }

    /// Whether each call of `value_when` has rings that hold its values, and one instruction runs it.
    fn value_whens_fit(&self) -> bool {
        let mut run = self
            .instructions
            .iter()
            .filter_map(|found| found.value_when());
        let all_fit = (0..).zip(&self.value_whens).all(|(index, call)| {
            let fits = |rings: &[Ring], ring: Option<u32>, count: u32| {
                let Some(named) = ring else {
                    return count == 0;
                };
                let found = usize::try_from(named).ok().and_then(|at| rings.get(at));
                let kept = ValueWhenCall::kept(call.occurrence);
                found.is_some_and(|known| {
                    (known.bars, known.count, known.state) == (kept, count, None) && count > 0
                })
            };
            run.next().is_some_and(|(named, size)| {
                named == index
                    && fits(&self.num_rings, call.nums, size.nums)
                    && fits(&self.word_rings, call.words, size.words)
            })
        });
        all_fit && run.next().is_none()
    }

    /// Whether one instruction declares each list, all that's done with one fits its items, and the items follow each
    /// other.
    fn lists_fit(&self) -> bool {
        let uses = || {
            self.instructions
                .iter()
                .filter_map(|found| found.list_use())
        };
        let declared = uses().filter_map(|found| {
            if let ListUse::Declare { list, .. } = found {
                Some(list.0)
            } else {
                None
            }
        });
        let own = (0..)
            .zip(&self.lists)
            .filter(|(_, list)| list.kind != ListKind::Chosen);
        let mut next = Some(Size::default());
        let follow = self.lists.iter().all(|list| {
            let is_next = next == Some(list.start);
            next = list.places().and_then(|taken| {
                Some(Size {
                    nums: list.start.nums.checked_add(taken.nums)?,
                    words: list.start.words.checked_add(taken.words)?,
                    texts: list.start.texts.checked_add(taken.texts)?,
                })
            });
            is_next && next.is_some() && (1..=MAX_LENGTH).contains(&list.rows)
        });
        uses().all(|used| self.list_suits(used) == Some(true))
            && follow
            && declared.eq(own.map(|(index, _)| index))
    }

    /// Whether what `used` does with a list suits it, and `None` if there's no such list.
    fn list_suits(&self, used: ListUse<u32>) -> Option<bool> {
        let list_at = |entry: ListId<u32>| self.lists.get(usize::try_from(entry.0).ok()?);
        Some(match used {
            ListUse::Declare { list, from } => {
                let own = list_at(list)?;
                let fits = match from {
                    None => true,
                    // The copy has room for every item, whichever list it's a copy of.
                    Some(copied) => {
                        let source = list_at(copied)?;
                        source.item_size == own.item_size
                            && source.rows <= own.rows
                            && copied != list
                    }
                };
                fits && own.kind != ListKind::Chosen
            }
            ListUse::Choose { list, from } => {
                let (entry, source) = (list_at(list)?, list_at(from)?);
                entry.kind == ListKind::Chosen
                    && source.item_size == entry.item_size
                    && source.rows <= entry.rows
            }
            ListUse::Change { list, item } => {
                let own = list_at(list)?;
                own.kind != ListKind::Chosen && item.is_none_or(|size| size == own.item())
            }
            ListUse::Read { list, end } => {
                let item = list_at(list)?.item();
                end.nums <= item.nums && end.words <= item.words
            }
        })
    }

    /// Whether at most one instruction keeps values in each ring of `file`. A second one would overwrite those of
    /// the first.
    fn rings_are_kept_once(&self, file: File) -> bool {
        let of_calls = self.value_whens.iter().filter_map(|call| match file {
            File::Num => call.nums,
            File::Word => call.words,
            File::Text => None,
        });
        let kept = self
            .instructions
            .iter()
            .filter_map(|found| found.kept_ring());
        let of_history = kept.filter_map(|(of, ring)| (of == file).then_some(ring));
        let mut seen = BTreeSet::new();
        of_calls.chain(of_history).all(|ring| seen.insert(ring))
    }

    /// Whether each colour that an output can have is in the table, and those of a `mix` come before it.
    fn colors_exist(&self) -> bool {
        let is_before =
            |id: ColorId, end: usize| usize::try_from(id.index()).is_ok_and(|at| at < end);
        let colors = self.colors.colors();
        let of_outputs = self.outputs.iter().flat_map(|output| &output.colors);
        of_outputs.copied().all(|id| is_before(id, colors.len()))
            && colors
                .iter()
                .enumerate()
                .all(|(place, color)| match *color {
                    Color::Written(_) => true,
                    Color::Mix { a, b, .. } => is_before(a, place) && is_before(b, place),
                })
    }

    /// Whether the outputs' values follow each other, and are all that's drawn. Each run draws all of them,
    /// so each has an instruction. Outputs are never in a block, so that instruction runs.
    fn outputs_fit(&self) -> bool {
        let mut left =
            [self.draws.nums, self.draws.words].map(|count| (0..count).collect::<BTreeSet<u32>>());
        let [nums, words] = &mut left;
        for (file, place) in self.instructions.iter().filter_map(|found| found.drawn()) {
            match file {
                File::Num => nums.remove(&place),
                File::Word => words.remove(&place),
                // No output takes one yet (#25).
                File::Text => return false,
            };
        }
        if !nums.is_empty() || !words.is_empty() {
            return false;
        }
        let end = self
            .outputs
            .iter()
            .try_fold(Size::default(), |next, output| {
                (output.first == next).then(|| next.plus(output.size()))
            });
        end == Some(self.draws)
    }

    /// Whether each of the script's own names has a register.
    fn names_exist(&self) -> bool {
        self.names.iter().all(|name| {
            let registers = match name.kind {
                NameKind::Number => self.registers.nums,
                NameKind::Bool | NameKind::Side | NameKind::Color => self.registers.words,
                NameKind::Text => self.registers.texts,
            };
            name.register < registers
        })
    }

    /// Whether each call is expanded from an earlier one, and each cost from one that exists.
    fn calls_end(&self) -> bool {
        let is_before = |call: Option<u32>, end: usize| {
            call.is_none_or(|index| usize::try_from(index).is_ok_and(|at| at < end))
        };
        self.calls
            .iter()
            .enumerate()
            .all(|(index, call)| is_before(call.origin.call, index))
            && self
                .costs
                .iter()
                .all(|cost| is_before(cost.origin.call, self.calls.len()))
    }

    /// Whether the charges take the costs in order, each the sum of its own.
    fn costs_add_up(&self) -> bool {
        let mut costs = self.costs.iter();
        let mut next = 0_u32;
        let mut total = 0_u32;
        for instruction in &self.instructions {
            let Final::Charge {
                units,
                costs: first,
            } = instruction
            else {
                continue;
            };
            if *first != next || *units == 0 {
                return false;
            }
            let mut paid = 0_u32;
            while paid < *units {
                let Some(Cost { units: cost, .. }) = costs.next().filter(|cost| cost.units > 0)
                else {
                    return false;
                };
                paid = paid.saturating_add(*cost);
                next = next.saturating_add(1);
            }
            if paid != *units {
                return false;
            }
            total = total.saturating_add(paid);
        }
        let counted = total.saturating_add(self.unpaid_operations());
        costs.next().is_none() && counted == self.operations.saturating_add(self.extra_units())
    }

    /// Whether every stretch has at most one charge, before all that's paid for, and every jump back
    /// leads to one.
    fn stretches_are_paid_for(&self) -> bool {
        let mut starts: Vec<bool> = self.instructions.iter().map(|_| false).collect();
        for target in self.instructions.iter().filter_map(|found| found.target()) {
            let index = usize::try_from(target).unwrap_or(usize::MAX);
            if let Some(start) = starts.get_mut(index) {
                *start = true;
            }
        }
        let mut charged = false;
        for (index, (instruction, starts_stretch)) in
            self.instructions.iter().zip(starts).enumerate()
        {
            charged = charged && !starts_stretch;
            let is_charge = matches!(instruction, Final::Charge { .. });
            if (is_charge && charged) || (instruction.is_paid_for() && !charged) {
                return false;
            }
            charged = charged || is_charge;
            charged = charged && !instruction.pays_as_it_runs();
            if let Some(target) = instruction.target() {
                charged = false;
                let to = usize::try_from(target).unwrap_or(usize::MAX);
                if to <= index && !self.is_charged_between(to, index) {
                    return false;
                }
            }
        }
        true
    }

    /// Whether every way from the instruction `start` to the jump back at `end` goes through a
    /// charge: there's one before anything can jump within them.
    fn is_charged_between(&self, start: usize, end: usize) -> bool {
        for instruction in self.instructions.get(start..end).unwrap_or_default() {
            if matches!(instruction, Final::Charge { .. }) {
                return true;
            }
            let leaves = |target: u32| usize::try_from(target).is_ok_and(|to| to > end);
            if !instruction.target().is_none_or(leaves) {
                return false;
            }
        }
        false
    }

    /// Whether every register, slot, ring and jump target `instruction` names exists, and it writes none that's
    /// filled before the run.
    fn has_all_of(&self, instruction: Final) -> bool {
        let registers_exist = instruction.uses().all(|used| {
            let (filled, total) = match used.file {
                File::Num => (self.nums.len(), self.registers.nums),
                File::Word => (self.words.len(), self.registers.words),
                File::Text => (self.texts.len(), self.registers.texts),
            };
            let exists = used
                .first
                .checked_add(used.count)
                .is_some_and(|end| end <= total);
            let writable = match used.access {
                Access::Read => true,
                Access::Write => usize::try_from(used.first).is_ok_and(|first| first >= filled),
            };
            exists && writable
        });
        let target_exists = instruction
            .target()
            .is_none_or(|target| self.is_jump_target(target));
        let slots_exist = instruction.slots().is_none_or(|(file, first, count)| {
            let end = first.checked_add(count);
            end.is_some_and(|past| past <= self.slots_of(file))
        });
        let ring_exists = instruction.ring().is_none_or(|(file, ring, first, count)| {
            let index = usize::try_from(ring).unwrap_or(usize::MAX);
            let found = self.rings_of(file).get(index);
            let end = first.checked_add(count);
            found
                .zip(end)
                .is_some_and(|(kept, past)| past <= kept.count)
        });
        let place_exists = instruction.drawn().is_none_or(|(file, place)| match file {
            File::Num => place < self.draws.nums,
            File::Word => place < self.draws.words,
            File::Text => place < self.draws.texts,
        });
        registers_exist && target_exists && slots_exist && ring_exists && place_exists
    }

    const fn slots_of(&self, file: File) -> u32 {
        match file {
            File::Num => self.slots.nums,
            File::Word => self.slots.words,
            File::Text => self.slots.texts,
        }
    }

    fn rings_of(&self, file: File) -> &[Ring] {
        match file {
            File::Num => &self.num_rings,
            File::Word => &self.word_rings,
            // Nothing keeps a text yet (#25).
            File::Text => &[],
        }
    }

    /// Whether each ring starts where the one before it ends, and the slots of each that's a
    /// `state`'s exist.
    fn rings_fit(&self, file: File) -> bool {
        let mut start = 0_u32;
        self.rings_of(file).iter().all(|ring| {
            let is_next = ring.start == start;
            let places = ring.bars.checked_mul(ring.count);
            let end = places.and_then(|taken| start.checked_add(taken));
            start = end.unwrap_or(u32::MAX);
            let slots_exist = ring.state.is_none_or(|slot| {
                let past = slot.checked_add(ring.count);
                past.is_some_and(|slots| slots <= self.slots_of(file))
            });
            is_next && end.is_some() && slots_exist
        })
    }

    /// Whether a jump can go to `index`. One past the last instruction ends the run.
    fn is_jump_target(&self, index: u32) -> bool {
        usize::try_from(index).is_ok_and(|at| at <= self.instructions.len())
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::slice;

    use chartscript_maths::{MAX_PLACES, RangeEnd};
    use chartscript_syntax::Span;

    use crate::colors::{Color, ColorId, ColorTable, Role, WrittenColor};
    use crate::effects::{ExitSide, Message, Signal, SignalKind, Unit};
    use crate::instruction::{Final, UnaryOp};
    use crate::kernels::{KernelCall, KernelKind};
    use crate::lists::{ItemSize, List, ListChange, ListKind};
    use crate::outputs::{Output, OutputKind, Texts};
    use crate::prices;
    use crate::program::{BarField, CallSite, Cost, Fill, Name, NameKind, Origin, Program, Ring};
    use crate::registers::{ListId, Num, PackedSize, Registers, Size, Text, Word};
    use crate::texts::{Piece, SharedText, Template};
    use crate::value_when::ValueWhenCall;

    fn origin(call: Option<u32>) -> Origin {
        Origin {
            span: Span::new(0, 0),
            call,
        }
    }

    fn cost(units: u32) -> Cost {
        Cost {
            units,
            origin: origin(None),
        }
    }

    const fn output(kind: OutputKind, first: Size) -> Output {
        Output {
            span: Span::new(0, 0),
            kind,
            colors: vec![],
            texts: Texts::None,
            first,
        }
    }

    /// A program with one filled register and three others in each file, whose operations cost
    /// `units`.
    fn program(instructions: Vec<Final>, units: &[u32]) -> Program {
        Program {
            instructions,
            costs: units.iter().map(|found| cost(*found)).collect(),
            calls: vec![],
            nums: vec![Fill::Constant(1.0)],
            words: vec![Fill::Constant(1)],
            texts: vec![SharedText::new("a")],
            registers: Size {
                nums: 4,
                words: 4,
                texts: 4,
            },
            names: vec![],
            signals: vec![],
            templates: vec![],
            fires: Size::default(),
            strategy: None,
            outputs: vec![],
            draws: Size::default(),
            colors: ColorTable::default(),
            slots: Size {
                nums: 1,
                words: 0,
                texts: 0,
            },
            num_rings: vec![],
            word_rings: vec![Ring {
                start: 0,
                bars: 1,
                count: 2,
                state: None,
            }],
            lists: vec![],
            keeping: 1,
            operations: units.iter().sum(),
            kernels: vec![],
            value_whens: vec![],
        }
    }

    /// Registers of every file, of which no instruction before the run fills the one for texts.
    const fn at(num: u32, word: u32) -> Registers<u32> {
        Registers {
            num: Num(num),
            word: Word(word),
            text: Text(1),
        }
    }

    fn packed(size: Size) -> PackedSize {
        PackedSize::of(size).unwrap()
    }

    const fn charge(units: u32, costs: u32) -> Final {
        Final::Charge { units, costs }
    }

    const fn negate(to: u32, x: u32) -> Final {
        Final::Unary {
            op: UnaryOp::Negate,
            to: Num(to),
            x: Num(x),
        }
    }

    const fn copy(to: u32, count: u32) -> Final {
        Final::CopyNums {
            to: Num(to),
            from: Num(0),
            count,
        }
    }

    const fn copy_texts(to: u32, count: u32) -> Final {
        Final::CopyTexts {
            to: Text(to),
            from: Text(0),
            count,
        }
    }

    const fn not(to: u32, x: u32) -> Final {
        Final::Not {
            to: Word(to),
            x: Word(x),
        }
    }

    const fn draw_num(place: u32) -> Final {
        Final::DrawNum {
            place,
            from: Num(0),
        }
    }

    const fn draw_word(place: u32) -> Final {
        Final::DrawWord {
            place,
            from: Word(0),
        }
    }

    #[test]
    fn a_program_names_only_registers_it_has() {
        for (instruction, sound) in [
            (negate(1, 0), true),
            (negate(3, 3), true),
            (negate(4, 0), false),
            (negate(1, 4), false),
            (negate(0, 1), false),
            (copy(1, 3), true),
            (copy(1, 4), false),
            (copy(u32::MAX, 1), false),
            (not(1, 0), true),
            (not(0, 1), false),
            (not(4, 0), false),
            (copy_texts(1, 3), true),
            (copy_texts(1, 4), false),
            (copy_texts(0, 1), false),
            (draw_num(0), false),
            (draw_word(0), false),
        ] {
            let found = program(vec![charge(1, 0), instruction], &[1]);
            assert_eq!(found.is_sound(), sound, "{instruction}");
        }
    }

    #[test]
    fn the_outputs_values_follow_each_other() {
        let first = output(OutputKind::PaintBackground, Size::default());
        let after = |nums, words| {
            output(
                OutputKind::PaintCandles,
                Size {
                    nums,
                    words,
                    texts: 0,
                },
            )
        };
        for (outputs, sound) in [
            (vec![first.clone(), after(1, 1)], true),
            (vec![first.clone(), after(1, 0)], false),
            (vec![first.clone(), after(0, 1)], false),
            (vec![first], false),
        ] {
            let found = drawing(outputs, &[draw_num(0), draw_word(0), draw_word(1)]);
            assert_eq!(found.is_sound(), sound, "{:?}", found.outputs);
        }
    }

    /// A program with a number and two words to draw.
    fn drawing(outputs: Vec<Output>, draws: &[Final]) -> Program {
        let mut instructions = vec![charge(1, 0)];
        instructions.extend(draws);
        Program {
            outputs,
            draws: Size {
                nums: 1,
                words: 2,
                texts: 0,
            },
            ..program(instructions, &[1])
        }
    }

    #[test]
    fn every_value_of_an_output_is_drawn() {
        let outputs = vec![
            output(OutputKind::PaintBackground, Size::default()),
            output(
                OutputKind::PaintCandles,
                Size {
                    nums: 1,
                    words: 1,
                    texts: 0,
                },
            ),
        ];
        for (draws, sound) in [
            (vec![draw_num(0), draw_word(0), draw_word(1)], true),
            (vec![draw_word(1), draw_word(0), draw_num(0)], true),
            (vec![draw_num(0), draw_word(0)], false),
            (vec![draw_word(0), draw_word(1)], false),
            (
                vec![draw_num(0), draw_word(0), draw_word(1), draw_word(2)],
                false,
            ),
            (
                vec![draw_num(0), draw_num(1), draw_word(0), draw_word(1)],
                false,
            ),
        ] {
            let found = drawing(outputs.clone(), &draws);
            assert_eq!(found.is_sound(), sound, "{draws:?}");
        }
    }

    #[test]
    fn each_signal_is_fired_once_with_its_values() {
        let signal = |kind, first| Signal {
            span: Span::new(0, 0),
            kind,
            first,
        };
        let exit = || SignalKind::Exit {
            side: ExitSide::All,
            size: Unit::Fraction,
        };
        let fire = |index, nums| Final::Fire {
            signal: index,
            from: at(0, 0),
            size: packed(Size {
                nums,
                words: 0,
                texts: 0,
            }),
        };
        let one = Size::NUM;
        let both = [fire(0, 1), fire(1, 0)];
        for (second_at, fires, instructions, sound) in [
            (one, one, both.to_vec(), true),
            (one, one, vec![fire(0, 1), fire(1, 1)], false),
            (one, one, vec![fire(0, 0), fire(1, 0)], false),
            (one, one, vec![fire(0, 1)], false),
            (one, one, vec![fire(1, 0), fire(0, 1)], false),
            (one, one, vec![fire(0, 1), fire(1, 0), fire(1, 0)], false),
            (Size::default(), one, both.to_vec(), false),
            (one, Size::WORD, both.to_vec(), false),
        ] {
            let mut paid = vec![charge(1, 0)];
            paid.extend(&instructions);
            let found = Program {
                signals: vec![
                    signal(exit(), Size::default()),
                    signal(SignalKind::Cancel, second_at),
                ],
                fires,
                ..program(paid, &[1])
            };
            assert_eq!(found.is_sound(), sound, "{instructions:?} of {fires:?}");
        }
    }

    fn print(template: u32, nums: u32) -> Final {
        Final::Print {
            template,
            from: at(0, 0),
            size: packed(Size {
                nums,
                words: 0,
                texts: 0,
            }),
        }
    }

    fn fire(signal: u32) -> Final {
        Final::Fire {
            signal,
            from: at(0, 0),
            size: packed(Size {
                nums: 0,
                words: 0,
                texts: 0,
            }),
        }
    }

    /// A program with two alerts, of which the first takes a text that the run makes. Each of its `texts` is one
    /// piece.
    fn with_texts(instructions: Vec<Final>, units: &[u32], texts: &[Piece]) -> Program {
        let alert = |message| Signal {
            span: Span::new(0, 0),
            kind: SignalKind::Alert { message },
            first: Size::default(),
        };
        let template = |piece: &Piece| Template {
            pieces: vec![piece.clone()],
        };
        Program {
            signals: vec![
                alert(Message::Printed),
                alert(Message::Literal(String::from("a"))),
            ],
            templates: texts.iter().map(template).collect(),
            ..program(instructions, units)
        }
    }

    // An alert with a `{…}` takes the text that the run made last, so nothing else may come between.
    #[test]
    fn a_text_is_made_right_before_its_alert() {
        let after_a_charge = |rest: [Final; 4]| [vec![charge(1, 0)], rest.to_vec()].concat();
        for (what, instructions, units, sound) in [
            (
                "as it should be",
                after_a_charge([print(0, 1), charge(1, 1), fire(0), fire(1)]),
                vec![1, 1],
                true,
            ),
            (
                "the alert isn't paid for: a print ends the stretch",
                vec![charge(1, 0), print(0, 1), fire(0), fire(1)],
                vec![1],
                false,
            ),
            (
                "no text",
                vec![charge(1, 0), fire(0), fire(1)],
                vec![1],
                false,
            ),
            (
                "another text",
                after_a_charge([print(1, 1), charge(1, 1), fire(0), fire(1)]),
                vec![1, 1],
                false,
            ),
            (
                "another value",
                after_a_charge([print(0, 2), charge(1, 1), fire(0), fire(1)]),
                vec![1, 1],
                false,
            ),
            (
                "the text after its alert",
                vec![charge(1, 0), fire(0), fire(1), print(0, 1)],
                vec![1],
                false,
            ),
            (
                "something between",
                after_a_charge([print(0, 1), charge(1, 1), negate(3, 0), fire(0)]),
                vec![1, 1],
                false,
            ),
        ] {
            let found = with_texts(instructions, &units, &[Piece::Number]);
            assert_eq!(found.is_sound(), sound, "{what}");
        }
    }

    #[test]
    fn no_jump_leads_past_a_text_to_its_alert() {
        for (target, sound) in [(2, true), (4, false), (7, true)] {
            let jump = Final::JumpIf {
                condition: Word(0),
                is: false,
                target,
            };
            let instructions = vec![
                charge(1, 0),
                jump,
                charge(1, 1),
                print(0, 1),
                charge(1, 2),
                fire(0),
                fire(1),
            ];
            let found = with_texts(instructions, &[1, 1, 1], &[Piece::Number]);
            assert_eq!(found.is_sound(), sound, "a jump to {target}");
        }
    }

    // ADR 0013, "Printing": at most 20 decimals.
    #[test]
    fn the_numbers_of_a_text_can_print() {
        for (piece, sound) in [
            (Piece::Decimals(MAX_PLACES), true),
            (Piece::Decimals(MAX_PLACES + 1), false),
        ] {
            let instructions = vec![charge(1, 0), print(0, 1), charge(1, 1), fire(0), fire(1)];
            let found = with_texts(instructions, &[1, 1], slice::from_ref(&piece));
            assert_eq!(found.is_sound(), sound, "{piece:?}");
        }
    }

    // ADR 0014, "Text": a print names the values that its template takes, and puts the text where nothing fills it.
    #[test]
    fn a_print_fits_its_template() {
        let one_of_each = [Piece::Number, Piece::Bool, Piece::Text, Piece::Text];
        let whole = Size {
            nums: 1,
            words: 1,
            texts: 2,
        };
        for (what, template, text, size, sound) in [
            ("as it should be", 0, 1, whole, true),
            ("the last registers", 0, 2, whole, true),
            ("a text past the last register", 0, 3, whole, false),
            ("over a constant", 0, 0, whole, false),
            ("another template", 1, 1, whole, false),
            ("a text less", 0, 1, Size { texts: 1, ..whole }, false),
        ] {
            let print = Final::Print {
                template,
                from: Registers {
                    text: Text(text),
                    ..at(0, 0)
                },
                size: packed(size),
            };
            let found = Program {
                templates: vec![Template {
                    pieces: one_of_each.to_vec(),
                }],
                ..program(vec![charge(1, 0), print], &[1])
            };
            assert_eq!(found.is_sound(), sound, "{what}");
        }
    }

    #[test]
    fn each_kernel_is_run_once() {
        let call = |kind, length| KernelCall {
            kind,
            lengths: [length, 0, 0, 0],
            multiple: None,
        };
        let run = |kind, kernel| Final::Kernel {
            kind,
            kernel,
            to: at(1, 1).into(),
            args: at(0, 0).into(),
        };
        let (sma, ema) = (KernelKind::Sma, KernelKind::Ema);
        let both = vec![call(sma, 3), call(ema, 3)];
        // The operation costs 1, and the `sma` its 3 bars.
        for (kernels, instructions, sound) in [
            (both.clone(), vec![run(sma, 0), run(ema, 1)], true),
            (both.clone(), vec![run(ema, 0), run(sma, 1)], false),
            (both.clone(), vec![run(sma, 0)], false),
            (
                both.clone(),
                vec![run(sma, 0), run(ema, 1), run(ema, 1)],
                false,
            ),
            (both, vec![run(ema, 1), run(sma, 0)], false),
            (vec![call(sma, 0)], vec![run(sma, 0)], false),
        ] {
            let mut paid = vec![charge(4, 0)];
            paid.extend(&instructions);
            let found = Program {
                kernels,
                operations: 1,
                ..program(paid, &[1, 3])
            };
            assert_eq!(found.is_sound(), sound, "{instructions:?}");
            // A window that nothing pays for.
            let unpaid = Program {
                kernels: vec![call(sma, 3)],
                ..program(vec![charge(1, 0), run(sma, 0)], &[1])
            };
            assert!(!unpaid.is_sound());
        }
    }

    // BUILTINS.md §8: the bands of three built-ins are a multiple away. Without it they would be `na`.
    #[test]
    fn only_a_kernel_with_bands_has_a_multiple() {
        let (sma, bbands) = (KernelKind::Sma, KernelKind::Bbands);
        for (kind, multiple, sound) in [
            (bbands, Some(2.0), true),
            (bbands, None, false),
            (bbands, Some(f64::NAN), false),
            (sma, None, true),
            (sma, Some(2.0), false),
        ] {
            let call = KernelCall {
                kind,
                lengths: [3, 0, 0, 0],
                multiple,
            };
            let run = Final::Kernel {
                kind,
                kernel: 0,
                to: at(1, 1).into(),
                args: at(0, 0).into(),
            };
            let found = Program {
                kernels: vec![call],
                operations: 1,
                ..program(vec![charge(4, 0), run], &[1, 3])
            };
            assert_eq!(found.is_sound(), sound, "{call:?}");
        }
    }

    /// A run of the `value_when` at the index `call`, for a number and a word.
    fn value_when(call: u32, args: Registers<u32>, to: Registers<u32>) -> Final {
        Final::ValueWhen {
            call,
            nums: 1,
            words: 1,
            to: to.into(),
            args: args.into(),
        }
    }

    // `value_when` reads its condition, and right after it the words of its `src`.
    #[test]
    fn value_when_reads_and_writes_registers_that_exist() {
        for (args, to, sound) in [
            ((3, 2), (3, 3), true),
            ((3, 3), (3, 3), false),
            ((4, 2), (3, 3), false),
            ((3, 2), (3, 4), false),
            ((3, 2), (4, 3), false),
        ] {
            let run = value_when(0, at(args.0, args.1), at(to.0, to.1));
            let found = program(vec![], &[]);
            assert_eq!(found.has_all_of(run), sound, "{args:?} {to:?}");
        }
    }

    /// A list whose items have two numbers and a word.
    fn list(kind: ListKind, rows: u32, start: Size) -> List {
        List {
            kind,
            rows,
            item_size: ItemSize::of(Size {
                nums: 2,
                words: 1,
                texts: 0,
            })
            .unwrap(),
            start,
        }
    }

    const fn declare(index: u32) -> Final {
        Final::DeclareList {
            list: ListId(index),
        }
    }

    /// Declares the list `index` as a copy of `from`.
    const fn copy_list(index: u32, from: u32) -> Final {
        Final::CopyList {
            list: ListId(index),
            from: ListId(from),
        }
    }

    const fn choose(index: u32, from: u32) -> Final {
        Final::ChooseList {
            list: ListId(index),
            from: ListId(from),
        }
    }

    /// Reads the values of an item of the list `index` from `first` on, `nums` numbers and `words` words.
    const fn read(index: u32, first: (u8, u8), (nums, words): (u8, u8)) -> Final {
        Final::ListAt {
            to: at(1, 1),
            list: ListId(index),
            place: Num(0),
            first,
            nums,
            words,
        }
    }

    /// Goes to the next item of the list `index`, with `nums` numbers and `words` words, or to the end.
    const fn next(index: u32, (nums, words): (u8, u8)) -> Final {
        Final::ListNext {
            counter: Word(1),
            list: ListId(index),
            to: at(1, 2),
            nums,
            words,
            done: 4,
        }
    }

    /// A change of the list `index`, with an item of `nums` numbers and `words` words.
    const fn change(change: ListChange, index: u32, (nums, words): (u8, u8)) -> Final {
        Final::ChangeList {
            change,
            list: ListId(index),
            place: Num(0),
            item: at(1, 1),
            nums,
            words,
        }
    }

    /// A program with two lists, which an instruction each declares, and then `changed`.
    fn with_lists(lists: Vec<List>, changed: &[Final]) -> Program {
        let mut instructions = vec![charge(1, 0), declare(0), declare(1)];
        instructions.extend(changed);
        Program {
            lists,
            ..program(instructions, &[1])
        }
    }

    // ADR 0014, "Lists": the machine writes an item without a look at its size, so what it gives has to fit.
    #[test]
    fn a_change_gives_a_list_an_item_of_its_size() {
        let lists = vec![
            list(ListKind::State, 3, Size::default()),
            list(
                ListKind::Let,
                2,
                Size {
                    nums: 12,
                    words: 6,
                    texts: 0,
                },
            ),
        ];
        for (changed, sound) in [
            (vec![], true),
            (vec![change(ListChange::Push, 0, (2, 1))], true),
            (vec![change(ListChange::Set, 1, (2, 1))], true),
            (vec![change(ListChange::Push, 0, (1, 1))], false),
            (vec![change(ListChange::Set, 0, (2, 0))], false),
            (vec![change(ListChange::Push, 2, (2, 1))], false),
            (vec![change(ListChange::Remove, 1, (0, 0))], true),
            (vec![change(ListChange::Clear, 0, (0, 0))], true),
            (vec![change(ListChange::Clear, 2, (0, 0))], false),
            (vec![declare(1)], false),
        ] {
            let found = with_lists(lists.clone(), &changed);
            assert_eq!(found.is_sound(), sound, "{changed:?}");
        }
    }

    /// Lists whose items have two numbers and a word, and entries that stand for one of them.
    fn lists_and_choices() -> Vec<List> {
        let end = Size {
            nums: 12,
            words: 6,
            texts: 0,
        };
        let numbers = Size {
            nums: 2,
            words: 0,
            texts: 0,
        };
        vec![
            // 0 and 1: lists of 3
            list(ListKind::Let, 3, Size::default()),
            list(
                ListKind::Let,
                3,
                Size {
                    nums: 6,
                    words: 3,
                    texts: 0,
                },
            ),
            // 2: can stand for a list of 3
            list(ListKind::Chosen, 3, end),
            // 3: only for one of 2
            list(ListKind::Chosen, 2, end),
            // 4: for one of 4
            list(ListKind::Chosen, 4, end),
            // 5: of items without a word
            List {
                item_size: ItemSize::of(numbers).unwrap(),
                ..list(ListKind::Chosen, 3, end)
            },
            // 6 isn't there
        ]
    }

    // ADR 0014, "Lists": an entry without items stands for lists with items of its size, and nothing changes a list
    // through it. What reads an item reads values that it has.
    #[test]
    fn an_instruction_suits_the_lists_it_names() {
        let lists = lists_and_choices();
        for (why, instruction, sound) in [
            ("one of the lists", choose(2, 0), true),
            ("the other", choose(2, 1), true),
            ("one chosen before", choose(4, 2), true),
            ("one with more rows", choose(3, 0), false),
            ("one of other items", choose(2, 5), false),
            ("one of larger items", choose(5, 0), false),
            ("for a list of its own", choose(0, 1), false),
            ("one that isn't there", choose(2, 6), false),
            ("for one that isn't there", choose(6, 0), false),
            ("a chosen one is declared", declare(2), false),
            ("a chosen one takes a copy", copy_list(2, 0), false),
            (
                "a chosen one is emptied",
                change(ListChange::Clear, 2, (0, 0)),
                false,
            ),
            (
                "a chosen one gets an item",
                change(ListChange::Push, 2, (2, 1)),
                false,
            ),
            ("a whole item", read(2, (0, 0), (2, 1)), true),
            ("the end of an item", read(0, (1, 0), (1, 1)), true),
            ("past its numbers", read(0, (1, 0), (2, 1)), false),
            ("past its words", read(0, (0, 1), (0, 1)), false),
            ("a word it doesn't have", read(5, (0, 0), (0, 1)), false),
            ("of a list that isn't there", read(6, (0, 0), (0, 0)), false),
            ("a loop over a chosen one", next(2, (2, 1)), true),
            ("a loop that reads past an item", next(1, (2, 2)), false),
            ("a loop over one that isn't there", next(6, (0, 0)), false),
        ] {
            let found = with_lists(lists.clone(), &[instruction]);
            assert_eq!(found.is_sound(), sound, "{why}: {instruction}");
        }
    }

    // ADR 0014, "Lists": a copy has room for the items of any list it can be a copy of.
    #[test]
    fn a_copy_suits_the_lists_it_names() {
        for (why, second, sound) in [
            ("a copy of a list", copy_list(1, 0), true),
            ("of a chosen one", copy_list(1, 2), true),
            ("of one with fewer rows", copy_list(1, 3), true),
            ("of one with more rows", copy_list(1, 4), false),
            ("of one with other items", copy_list(1, 5), false),
            ("of itself", copy_list(1, 1), false),
            ("of one that isn't there", copy_list(1, 6), false),
        ] {
            let found = Program {
                lists: lists_and_choices(),
                ..program(vec![charge(1, 0), declare(0), second], &[1])
            };
            assert_eq!(found.is_sound(), sound, "{why}: {second}");
        }
    }

    #[test]
    fn the_items_of_lists_follow_each_other() {
        let first = list(ListKind::Let, 3, Size::default());
        let after = |nums, words, rows| {
            list(
                ListKind::Let,
                rows,
                Size {
                    nums,
                    words,
                    texts: 0,
                },
            )
        };
        for (what, lists, sound) in [
            ("one after the other", vec![first, after(6, 3, 1)], true),
            ("a gap in the numbers", vec![first, after(7, 3, 1)], false),
            (
                "an overlap of the words",
                vec![first, after(6, 2, 1)],
                false,
            ),
            ("one that no instruction declares", vec![first], false),
            ("the most items", vec![first, after(6, 3, 10_000)], true),
            ("too many items", vec![first, after(6, 3, 10_001)], false),
            ("no room for an item", vec![first, after(6, 3, 0)], false),
            (
                "a `state`, which takes twice as much",
                vec![list(ListKind::State, 3, Size::default()), after(6, 3, 1)],
                false,
            ),
        ] {
            assert_eq!(with_lists(lists, &[]).is_sound(), sound, "{what}");
        }
    }

    // A change pays for the items it moves, so nothing after it is paid for by the charge before it.
    #[test]
    fn a_change_of_a_list_ends_its_stretch() {
        let lists = vec![list(ListKind::Let, 1, Size::default())];
        let clear = change(ListChange::Clear, 0, (0, 0));
        for (instructions, units, sound) in [
            (vec![charge(1, 0), declare(0), clear], vec![1], true),
            (
                vec![charge(1, 0), declare(0), clear, charge(1, 1), clear],
                vec![1, 1],
                true,
            ),
            (vec![charge(1, 0), declare(0), clear, clear], vec![1], false),
        ] {
            let found = Program {
                lists: lists.clone(),
                ..program(instructions, &units)
            };
            assert_eq!(found.is_sound(), sound, "{}", found.listing());
        }
    }

    // ADR 0014, "Limits checked before the first bar": lists count towards the 32 MiB.
    #[test]
    fn lists_that_take_too_much_do_not_fit() {
        // Six lists of 10,000 records of 64 numbers, and one that takes the rest.
        for (nums, sound) in [(35, true), (36, false)] {
            let mut lists: Vec<List> = vec![];
            let mut start = Size::default();
            for count in [64, 64, 64, 64, 64, 64, nums] {
                let item = Size {
                    nums: count,
                    ..Size::default()
                };
                let next = List {
                    item_size: ItemSize::of(item).unwrap(),
                    ..list(ListKind::Let, 10_000, start)
                };
                start = start.plus(next.places().unwrap());
                lists.push(next);
            }
            let mut instructions = vec![charge(1, 0)];
            instructions.extend((0..7).map(declare));
            let found = Program {
                lists,
                // Each declaration counts the copy of an item.
                operations: 1 + 6 * prices::copying(64) + prices::copying(nums),
                ..program(instructions, &[1])
            };
            assert_eq!(found.is_sound(), sound, "10,000 items of {nums} numbers");
        }
    }

    /// A `value_when` with the ring `nums` for its number and `words` for its word, which keeps 3 of each.
    const fn keeping_3(nums: Option<u32>, words: Option<u32>) -> ValueWhenCall {
        ValueWhenCall {
            occurrence: 2,
            nums,
            words,
        }
    }

    /// A ring from the place `start` on, as [`keeping_3`] needs it.
    const fn ring_of_3(start: u32) -> Ring {
        Ring {
            start,
            bars: 3,
            count: 1,
            state: None,
        }
    }

    // A `value_when` that ran twice on a bar would count it as two.
    #[test]
    fn one_instruction_runs_each_value_when() {
        let run = |call| value_when(call, at(3, 0), at(3, 3));
        for (what, runs, sound) in [
            ("one run", vec![run(0)], true),
            ("no run", vec![], false),
            ("two runs", vec![run(0), run(0)], false),
            ("a run of another call", vec![run(1)], false),
        ] {
            let mut instructions = vec![charge(1, 0)];
            instructions.extend(runs);
            let found = Program {
                value_whens: vec![keeping_3(Some(0), Some(0))],
                num_rings: vec![ring_of_3(0)],
                word_rings: vec![ring_of_3(0)],
                ..program(instructions, &[1])
            };
            assert_eq!(found.is_sound(), sound, "{what}");
        }
    }

    // Its rings hold `occurrence + 1` of what it keeps.
    #[test]
    fn value_when_has_rings_that_fit() {
        let right = ring_of_3(0);
        let short = Ring { bars: 2, ..right };
        let wide = Ring { count: 2, ..right };
        let of_state = Ring {
            state: Some(0),
            ..right
        };
        let both = keeping_3(Some(0), Some(0));
        let no_num_ring = keeping_3(None, Some(0));
        let missing_word_ring = keeping_3(Some(0), Some(1));
        for (what, call, of_nums, sound) in [
            ("as it should be", both, right, true),
            ("a ring too short", both, short, false),
            ("a ring too wide", both, wide, false),
            ("the ring of a `state`", both, of_state, false),
            ("no ring for its number", no_num_ring, right, false),
            (
                "a word ring that doesn't exist",
                missing_word_ring,
                right,
                false,
            ),
        ] {
            let run = value_when(0, at(3, 0), at(3, 3));
            let found = Program {
                value_whens: vec![call],
                num_rings: vec![of_nums],
                word_rings: vec![right],
                ..program(vec![charge(1, 0), run], &[1])
            };
            assert_eq!(found.is_sound(), sound, "{what}");
        }
    }

    // A `src` with nothing in a file has no ring there, not one of nothing.
    #[test]
    fn value_when_has_no_ring_of_nothing() {
        let of_nothing = Ring {
            count: 0,
            ..ring_of_3(0)
        };
        for (words, sound) in [(None, true), (Some(0), false)] {
            let run = Final::ValueWhen {
                call: 0,
                args: at(3, 0).into(),
                to: at(3, 3).into(),
                nums: 1,
                words: 0,
            };
            let found = Program {
                value_whens: vec![keeping_3(Some(0), words)],
                num_rings: vec![ring_of_3(0)],
                word_rings: vec![of_nothing],
                ..program(vec![charge(1, 0), run], &[1])
            };
            assert_eq!(found.is_sound(), sound, "{words:?}");
        }
    }

    const fn keep_num(ring: u32) -> Final {
        Final::KeepNums {
            ring,
            from: Num(0),
            count: 1,
        }
    }

    const fn keep_word(ring: u32) -> Final {
        Final::KeepWords {
            ring,
            from: Word(0),
            count: 1,
        }
    }

    /// A read of the ring 2 of numbers, which keeps this bar's value too if `keep`.
    const fn read_num(keep: bool) -> Final {
        Final::NumHistory {
            to: Num(3),
            now: Num(0),
            ring: 2,
            value: 0,
            count: 1,
            back: Num(0),
            keep,
        }
    }

    /// The same for words.
    const fn read_word(keep: bool) -> Final {
        Final::WordHistory {
            to: Word(3),
            now: Word(0),
            ring: 2,
            value: 0,
            count: 1,
            back: Num(0),
            keep,
        }
    }

    // Two that kept the same ring would overwrite each other's values.
    #[test]
    fn one_instruction_keeps_each_ring() {
        let first = keeping_3(Some(0), Some(0));
        let runs = [0, 1].map(|call| value_when(call, at(3, 0), at(3, 3)));
        let apart = keeping_3(Some(1), Some(1));
        for (what, second, others, sound) in [
            ("none shared", apart, vec![], true),
            ("one num ring", keeping_3(Some(0), Some(1)), vec![], false),
            ("one word ring", keeping_3(Some(1), Some(0)), vec![], false),
            ("a num ring kept too", apart, vec![keep_num(1)], false),
            ("a word ring kept too", apart, vec![keep_word(1)], false),
            ("nums", apart, vec![keep_num(2), read_num(false)], true),
            ("words", apart, vec![keep_word(2), read_word(false)], true),
            (
                "nums twice",
                apart,
                vec![keep_num(2), read_num(true)],
                false,
            ),
            (
                "words twice",
                apart,
                vec![keep_word(2), read_word(true)],
                false,
            ),
        ] {
            let mut instructions = vec![charge(1, 0)];
            instructions.extend(runs);
            instructions.extend(others);
            let rings = vec![ring_of_3(0), ring_of_3(3), ring_of_3(6)];
            let found = Program {
                value_whens: vec![first, second],
                num_rings: rings.clone(),
                word_rings: rings,
                ..program(instructions, &[1])
            };
            assert_eq!(found.is_sound(), sound, "{what}");
        }
    }

    // An order reads its values, and one that takes none from a file names a register there that means nothing.
    #[test]
    fn an_order_reads_registers_that_exist() {
        for (first, nums, sound) in [(2, 2, true), (3, 2, false), (4, 1, false), (9, 0, true)] {
            let fire = |size| Final::Fire {
                signal: 0,
                from: at(first, first),
                size: packed(size),
            };
            let words = Size {
                nums: 0,
                words: nums,
                texts: 0,
            };
            for (file, size) in [
                (
                    "nums",
                    Size {
                        nums,
                        words: 0,
                        texts: 0,
                    },
                ),
                ("words", words),
            ] {
                let used: Vec<u32> = fire(size).uses().map(|found| found.count).collect();
                assert_eq!(used.is_empty(), nums == 0, "{file}");
                let found = program(vec![], &[]);
                assert_eq!(
                    found.has_all_of(fire(size)),
                    sound,
                    "{file} from {first} on"
                );
            }
        }
    }

    // The same for a kernel. `sma` takes and gives a number, `crossover` takes two and gives a bool, and `atr`
    // takes nothing. `macd` gives three numbers, `supertrend` one in each file, and `bars_since` takes a bool.
    #[test]
    fn a_kernel_reads_and_writes_registers_that_exist() {
        let (sma, crossover, atr) = (KernelKind::Sma, KernelKind::Crossover, KernelKind::Atr);
        let (macd, supertrend) = (KernelKind::Macd, KernelKind::Supertrend);
        let bars_since = KernelKind::BarsSince;
        for (kind, args, to, sound) in [
            (sma, (3, 9), (1, 9), true),
            (sma, (4, 9), (1, 9), false),
            (sma, (3, 9), (4, 9), false),
            (crossover, (2, 9), (9, 1), true),
            (crossover, (3, 9), (9, 1), false),
            (crossover, (2, 9), (9, 4), false),
            (atr, (9, 9), (1, 9), true),
            (macd, (3, 9), (1, 9), true),
            (macd, (3, 9), (2, 9), false),
            (supertrend, (9, 9), (3, 3), true),
            (supertrend, (9, 9), (4, 3), false),
            (supertrend, (9, 9), (3, 4), false),
            (bars_since, (9, 3), (3, 9), true),
            (bars_since, (9, 4), (3, 9), false),
        ] {
            let run = Final::Kernel {
                kind,
                kernel: 0,
                to: at(to.0, to.1).into(),
                args: at(args.0, args.1).into(),
            };
            let name = kind.name();
            assert!(run.uses().all(|used| used.count > 0), "{name}");
            let found = program(vec![], &[]);
            assert_eq!(found.has_all_of(run), sound, "{name} {args:?} {to:?}");
        }
    }

    // A host looks up the colours of an output and those of a `mix` in the program's list.
    #[test]
    fn every_colour_is_in_the_table() {
        let written = |role| Color::Written(WrittenColor::role(role));
        let mut table = ColorTable::default();
        let up = table.place(written(Role::Up)).unwrap();
        let down = table.place(written(Role::Down)).unwrap();
        let mix = |a, b| Color::Mix {
            a,
            b,
            share: 0.5,
            opacity: None,
        };
        let mixed = table.place(mix(up, down)).unwrap();
        let with = |colors: Vec<ColorId>, known: &ColorTable| {
            let mut painted = output(OutputKind::PaintCandles, Size::default());
            painted.colors = colors;
            let instructions = vec![charge(1, 0), draw_word(0)];
            let found = Program {
                outputs: vec![painted],
                draws: Size::WORD,
                colors: known.clone(),
                ..program(instructions, &[1])
            };
            found.is_sound()
        };
        assert!(with(vec![up, mixed], &table));
        let mut smaller = ColorTable::default();
        smaller.place(written(Role::Up)).unwrap();
        assert!(with(vec![up], &smaller));
        assert!(!with(vec![up, down], &smaller), "an output's");
        smaller.place(mix(up, down)).unwrap();
        assert!(!with(vec![up], &smaller), "a `mix` of itself");
    }

    #[test]
    fn a_program_names_only_what_it_keeps() {
        let save = |slot, count| Final::SaveNums {
            slot,
            from: Num(0),
            count,
        };
        let save_word = Final::SaveWords {
            slot: 0,
            from: Word(0),
            count: 1,
        };
        let keep = |ring, count| Final::KeepWords {
            ring,
            from: Word(0),
            count,
        };
        let read = |value, count| Final::WordHistory {
            to: Word(1),
            now: Word(0),
            ring: 0,
            value,
            count,
            back: Num(0),
            keep: false,
        };
        for (instruction, sound) in [
            (read(0, 2), true),
            (read(1, 1), true),
            (read(1, 2), false),
            (save(0, 1), true),
            (save(1, 1), false),
            (save(0, 2), false),
            (save_word, false),
            (keep(0, 2), true),
            (keep(0, 3), false),
            (keep(1, 1), false),
        ] {
            assert_eq!(
                program(vec![charge(1, 0), instruction], &[1]).is_sound(),
                sound,
                "{instruction}"
            );
        }
    }

    #[test]
    fn rings_stand_side_by_side_and_their_slots_exist() {
        let ring = |start, bars, count, state| Ring {
            start,
            bars,
            count,
            state,
        };
        for (rings, sound) in [
            (vec![ring(0, 3, 2, None), ring(6, 1, 1, None)], true),
            (vec![ring(0, 3, 2, None), ring(5, 1, 1, None)], false),
            (vec![ring(1, 3, 1, None)], false),
            (vec![ring(0, u32::MAX, 2, None)], false),
            // One bar more than fits in 32 MiB with the slot and the ring of words, and as many as fit.
            (vec![ring(0, 4_194_303, 1, None)], false),
            (vec![ring(0, 4_194_302, 1, None)], true),
            (vec![ring(0, 0, 1, Some(0))], true),
            (vec![ring(0, 0, 1, Some(1))], false),
            (vec![ring(0, 0, 2, Some(0))], false),
        ] {
            let found = Program {
                num_rings: rings.clone(),
                ..program(vec![], &[])
            };
            assert_eq!(found.is_sound(), sound, "{rings:?}");
        }
    }

    #[test]
    fn the_memory_is_within_the_limits() {
        let with = |nums, words, texts| Program {
            registers: Size { nums, words, texts },
            ..program(vec![], &[])
        };
        // A register for a text takes 32 bytes.
        assert!(with(5_999_995, 2, 1).is_sound(), "48,000,000 bytes");
        assert!(!with(5_999_995, 3, 1).is_sound(), "4 more");
        assert!(!with(5_999_996, 1, 1).is_sound(), "4 more");
        assert!(with(1, 1, 1_499_999).is_sound(), "47,999,980 bytes");
        assert!(!with(1, 1, 1_500_000).is_sound(), "32 more");
        assert!(with(1, 1, 1).is_sound(), "one for each that's filled");
        assert!(!with(0, 1, 1).is_sound(), "none for the number");
        assert!(!with(1, 0, 1).is_sound(), "none for the word");
        assert!(!with(1, 1, 0).is_sound(), "none for the text");
        let words = |bars| Program {
            word_rings: vec![Ring {
                start: 0,
                bars,
                count: 1,
                state: None,
            }],
            ..program(vec![], &[])
        };
        assert!(words(8_388_606).is_sound(), "32 MiB with the slot");
        assert!(!words(8_388_607).is_sound(), "4 bytes more");
    }

    #[test]
    fn each_name_has_a_register() {
        let named = |kind, register| Program {
            names: vec![Name {
                at: Span::new(0, 0),
                kind,
                register,
            }],
            registers: Size {
                nums: 4,
                words: 3,
                texts: 2,
            },
            ..program(vec![], &[])
        };
        for (kind, register, sound) in [
            (NameKind::Number, 3, true),
            (NameKind::Number, 4, false),
            (NameKind::Bool, 2, true),
            (NameKind::Bool, 3, false),
            (NameKind::Side, 3, false),
            (NameKind::Text, 1, true),
            (NameKind::Text, 2, false),
        ] {
            let found = named(kind, register).is_sound();
            assert_eq!(found, sound, "{kind:?} in {register}");
        }
    }

    #[test]
    fn a_jump_goes_to_an_instruction_or_the_end() {
        for (target, sound) in [(1, true), (2, false)] {
            let found = program(vec![Final::Jump { target }], &[]);
            assert_eq!(found.is_sound(), sound, "a jump to {target} of 1");
        }
    }

    #[test]
    fn a_filled_register_holds_a_value_of_its_file() {
        let fills = |num, word| Program {
            nums: vec![Fill::Bar(num)],
            words: vec![Fill::Bar(word)],
            ..program(vec![], &[])
        };
        assert!(fills(BarField::Close, BarField::IsClosed).is_sound());
        assert!(!fills(BarField::IsClosed, BarField::IsClosed).is_sound());
        assert!(!fills(BarField::Close, BarField::Close).is_sound());
    }

    #[test]
    fn each_charge_is_the_sum_of_its_costs() {
        for (instructions, units, sound) in [
            (vec![charge(3, 0)], vec![1, 2], true),
            (vec![charge(3, 0)], vec![1, 1], false),
            (vec![charge(3, 0)], vec![2, 2], false),
            (vec![charge(3, 0)], vec![3, 1], false),
            (vec![charge(3, 1)], vec![3], false),
            (vec![charge(3, 0)], vec![0, 3], false),
            (vec![], vec![1], false),
            (vec![charge(0, 0)], vec![], false),
        ] {
            let found = program(instructions, &units);
            assert_eq!(found.is_sound(), sound, "{units:?}");
        }
        let wrong_total = Program {
            operations: 4,
            ..program(vec![charge(3, 0)], &[3])
        };
        assert!(!wrong_total.is_sound(), "they add up to the operations");
    }

    #[test]
    fn a_call_comes_from_an_earlier_one() {
        let calls = |from: &[Option<u32>], cost_from| Program {
            calls: from
                .iter()
                .map(|call| CallSite {
                    function: Span::new(0, 0),
                    origin: origin(*call),
                })
                .collect(),
            costs: vec![Cost {
                units: 1,
                origin: origin(cost_from),
            }],
            ..program(vec![charge(1, 0)], &[1])
        };
        assert!(calls(&[None, Some(0)], Some(1)).is_sound());
        assert!(!calls(&[Some(0)], None).is_sound(), "from itself");
        assert!(!calls(&[None], Some(1)).is_sound(), "from none there is");
    }

    #[test]
    fn what_is_paid_for_stands_after_its_charge() {
        let skip = |target| Final::JumpIf {
            condition: Word(0),
            is: false,
            target,
        };
        for (what, instructions, units, sound) in [
            ("no charge", vec![negate(1, 0)], vec![], false),
            (
                "a free copy first",
                vec![copy(1, 1), charge(1, 0), negate(1, 0)],
                vec![1],
                true,
            ),
            (
                "two in one stretch",
                vec![charge(1, 0), charge(1, 1)],
                vec![1, 1],
                false,
            ),
            (
                "the charge before the jump doesn't pay for what's after it",
                vec![charge(1, 0), skip(2), negate(1, 0)],
                vec![1],
                false,
            ),
            (
                "a jump into a stretch",
                vec![
                    charge(1, 0),
                    skip(4),
                    charge(1, 1),
                    negate(1, 0),
                    negate(2, 0),
                ],
                vec![1, 1],
                false,
            ),
        ] {
            assert_eq!(program(instructions, &units).is_sound(), sound, "{what}");
        }
    }

    #[test]
    fn a_loop_pays_on_every_pass() {
        let looped = |body: Vec<Final>, units: &[u32]| {
            let end = u32::try_from(body.len()).unwrap().strict_add(4);
            let head = [
                charge(1, 0),
                Final::RangeStart {
                    counter: Word(1),
                    from: Num(0),
                    last: Num(0),
                    range_end: RangeEnd::Included,
                },
                Final::RangeNext {
                    counter: Word(1),
                    variable: Num(1),
                    from: Num(0),
                    done: end,
                },
            ];
            let back = [Final::Jump { target: 2 }];
            program(head.into_iter().chain(body).chain(back).collect(), units)
        };
        assert!(looped(vec![charge(1, 1)], &[1, 1]).is_sound());
        assert!(!looped(vec![copy(2, 1)], &[1]).is_sound(), "a free pass");
        // The way from the head straight to the jump back passes the charge by.
        let mut around = looped(vec![charge(1, 1)], &[1, 1]);
        let Final::RangeNext { done, .. } = &mut around.instructions[2] else {
            panic!("the head of the loop");
        };
        *done = 4;
        assert!(!around.is_sound(), "a way around the charge");
    }
}
