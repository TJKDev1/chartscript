//! The lists that the code makes. Each copy of a declaration, and of an expression that gives one of several lists,
//! has an entry of its own (ADR 0014, "Lists").

use chartscript_maths::whole_index;

use super::{Expander, Frame};
use crate::instruction::Instruction;
use crate::ir::{Address, ChosenEntry, ListChoice, ListDeclaration, ListStart};
use crate::lists::ListKind;
use crate::program::Origin;
use crate::registers::{ListId, Word};

impl<'a> Expander<'a> {
    /// Expands the declaration `declared`, whose capacity has been checked. `None` if that isn't a constant, which is a
    /// bug.
    pub(super) fn declare_list(
        &mut self,
        frame: &Frame<'a>,
        declared: ListDeclaration,
        origin: Origin,
    ) -> Option<()> {
        let (rows, from) = match declared.starts {
            ListStart::Empty(capacity) => {
                let constant = self.constants.value(self.num(frame, capacity).0)?;
                (whole_index(constant)?, None)
            }
            // The compiler has seen every list that this can be, so it knows the largest.
            ListStart::CopyOf(copied) => {
                let source = self.list_id(frame, copied);
                (self.storage.list(source.0)?.rows, Some(source))
            }
        };
        let kind = if declared.is_state {
            ListKind::State
        } else {
            ListKind::Let
        };
        let made = Origin {
            span: declared.made_at,
            ..origin
        };
        let index = self.storage.add_list(kind, rows, declared.item, made)?;
        self.place_entry(frame, declared.list, index)?;
        self.colors.add_list(declared.item.words);
        let list = ListId(index);
        let instruction = match from {
            None => Instruction::DeclareList { list },
            Some(source) => Instruction::CopyList { list, from: source },
        };
        self.write(instruction, origin);
        Some(())
    }

    /// Makes the entry `made`, of `frame`'s body, for one of several lists.
    pub(super) fn add_chosen_entry(
        &mut self,
        frame: &Frame<'a>,
        made: ChosenEntry,
        origin: Origin,
    ) -> Option<()> {
        let index = self
            .storage
            .add_list(ListKind::Chosen, 0, made.item, origin)?;
        self.place_entry(frame, made.list, index)?;
        self.colors.add_list(made.item.words);
        Some(())
    }

    /// Makes an entry stand for another list, as `choice` says.
    pub(super) fn choose_list(
        &mut self,
        frame: &Frame<'a>,
        choice: ListChoice,
        origin: Origin,
    ) -> Option<()> {
        let (chosen, source) = (
            self.list_id(frame, choice.list),
            self.list_id(frame, choice.from),
        );
        self.storage.note_choice(chosen.0, source.0)?;
        let instruction = Instruction::ChooseList {
            list: chosen,
            from: source,
        };
        self.write(instruction, origin);
        Some(())
    }

    /// Notes that the list `list` of `frame`'s body is at `index` among the program's.
    fn place_entry(&mut self, frame: &Frame<'a>, list: u32, index: u32) -> Option<()> {
        let place = usize::try_from(frame.first_list.checked_add(list)?).ok()?;
        if place >= self.lists.len() {
            self.lists.resize(place.checked_add(1)?, u32::MAX);
        }
        *self.lists.get_mut(place)? = index;
        Some(())
    }

    /// The entry among the program's lists that `list` is in `frame`.
    pub(super) fn list_id(&self, frame: &Frame<'a>, list: ListId<Address>) -> ListId<u32> {
        ListId(self.word(frame, Word(list.0)).0)
    }

    /// Which of the program's lists is the list `list` of `frame`'s body. One that isn't there gives an index no
    /// program has, which the check of the program finds.
    pub(super) fn list_of(&self, frame: &Frame<'a>, list: u32) -> u32 {
        let place = usize::try_from(frame.first_list.saturating_add(list)).ok();
        let found = place.and_then(|index| self.lists.get(index));
        found.copied().unwrap_or(u32::MAX)
    }
}
