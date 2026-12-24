//! Lists: their declarations, their methods, and `for item in xs` (LANGUAGE.md §5, BUILTINS.md §12).
//!
//! A list never goes through registers. A word says which list it is, and its name has that word. What only reads a
//! list takes it from the word. A change always works on a name that `let` or `state` declares, so it names the
//! list itself.

use alloc::vec::Vec;

use chartscript_check::builtins::Builtin;
use chartscript_check::{DeclarationId, Resolution, Type, TypeKind};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{
    AstNode as _, Block, CallSuffix, Expr, ForStmt, PostfixExpr, Suffix,
};

use super::calls::count;
use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop, all_at};
use crate::instruction::{Instruction, LIST_COUNTER_WORDS};
use crate::ir::{Address, ListStep, Op, Target};
use crate::lists::ListChange;
use crate::missing::Missing;
use crate::prices;
use crate::registers::{Registers, Size, Word};

/// A list that a name holds.
#[derive(Clone, Copy, Debug)]
pub(super) struct NamedList {
    /// Its number among the body's lists.
    pub(super) number: u32,
    /// The word that says which list it is.
    pub(super) handle: Word<Address>,
    /// The type of its items.
    pub(super) item: Type,
}

/// A call of a list's method.
#[derive(Clone, Copy)]
pub(super) struct MethodCall<'a> {
    pub(super) list: NamedList,
    pub(super) method: Method,
    pub(super) arguments: CallSuffix<'a>,
    /// From the list to the end of the call.
    pub(super) at: Span,
}

/// What a method does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Method {
    Change(ListChange),
    At,
    Size,
}

impl Method {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "push" => Self::Change(ListChange::Push),
            "set" => Self::Change(ListChange::Set),
            "remove" => Self::Change(ListChange::Remove),
            "clear" => Self::Change(ListChange::Clear),
            "at" => Self::At,
            "size" => Self::Size,
            _ => return None,
        })
    }
}

impl<'a> Lowerer<'a> {
    /// The type of the items of a list of type `ty`, or `None` for any other type.
    pub(super) fn item_type(&self, ty: Type) -> Option<Type> {
        match self.checked.types().kind(ty) {
            TypeKind::List(item) => Some(item),
            TypeKind::Value(_)
            | TypeKind::Record(_)
            | TypeKind::Nothing
            | TypeKind::Unknown
            | _ => None,
        }
    }

    /// `let id = value` or `state id = value`, for a list of items of type `item`, declared at `at`.
    pub(super) fn list_declaration(
        &mut self,
        id: DeclarationId,
        item: Type,
        value: Expr<'a>,
        (is_state, at): (bool, Span),
    ) -> Lowered<()> {
        let written = value.syntax().span();
        let Some((builtin, made)) = self.new_list(value) else {
            return self.missing(Missing::Lists, written);
        };
        let size = self.size_of(item, written)?;
        let handle = self.fresh(Size::WORD).word;
        let mark = self.mark();
        let args = self.arguments(made)?;
        let bug = Stop::Bug(written);
        let [capacity] = builtin.signature.ok_or(bug)?.params else {
            return Err(bug);
        };
        let place = self.argument_of(capacity, made, &args).ok_or(bug)?;
        self.pay(prices::call(count(&args)), written);
        self.release(mark);
        let number = self.body.current.lists;
        self.body.current.lists = number.saturating_add(1);
        let step = ListStep {
            list: number,
            to: handle,
            capacity: place.num,
            item: size,
            is_state,
        };
        // The new list is empty, so giving it to the name copies nothing.
        self.step(prices::OPERATION, at, Op::DeclareList(step));
        let named = NamedList {
            number,
            handle,
            item,
        };
        self.body.lists.insert(id, named);
        if is_state {
            self.note_keeper(at)?;
        }
        Ok(())
    }

    /// The call of `list` that `value` is, if it's one, and the built-in.
    fn new_list(&self, value: Expr<'a>) -> Option<(&'static Builtin, CallSuffix<'a>)> {
        let Some(Expr::Postfix(postfix)) = without_brackets(value) else {
            return None;
        };
        let mut suffixes = postfix.suffixes();
        let (Some(Suffix::Call(arguments)), None) = (suffixes.next(), suffixes.next()) else {
            return None;
        };
        let Some(Expr::Name(called)) = without_brackets(postfix.base()?) else {
            return None;
        };
        match self.checked.meaning(called.syntax().id())? {
            Resolution::Builtin(builtin) if builtin.name == "list" => Some((builtin, arguments)),
            Resolution::Builtin(_) | Resolution::Declared(_) | Resolution::Unresolved | _ => None,
        }
    }

    /// The list that `value` names, if it's a name that holds one.
    fn named_list(&self, value: Expr<'a>) -> Option<NamedList> {
        let Some(Expr::Name(name)) = without_brackets(value) else {
            return None;
        };
        match self.checked.meaning(name.syntax().id())? {
            Resolution::Declared(id) => self.body.lists.get(&id).copied(),
            Resolution::Builtin(_) | Resolution::Unresolved | _ => None,
        }
    }

    /// The call of a list's method that `postfix` starts with, if it does.
    pub(super) fn method_call(&self, postfix: PostfixExpr<'a>) -> Option<MethodCall<'a>> {
        let mut suffixes = postfix.suffixes();
        let (Some(Suffix::Field(name)), Some(Suffix::Call(arguments))) =
            (suffixes.next(), suffixes.next())
        else {
            return None;
        };
        let start = postfix.syntax().span().start;
        Some(MethodCall {
            list: self.named_list(postfix.base()?)?,
            method: Method::named(name.name()?.text())?,
            arguments,
            at: Span::new(start, arguments.syntax().span().end),
        })
    }

    /// Runs a call that changes a list. It gives no value, so nothing reads one there.
    pub(super) fn change_list(
        &mut self,
        call: MethodCall<'a>,
        change: ListChange,
    ) -> Lowered<Registers<Address>> {
        let nothing = all_at(Address::Local(0));
        let size = if change.has_item() {
            self.size_of(call.list.item, call.at)?
        } else {
            Size::default()
        };
        let mark = self.mark();
        let args = self.arguments(call.arguments)?;
        self.release(mark);
        let (place, item) = match (change, args.as_slice()) {
            (ListChange::Push, [item]) => (nothing, *item),
            (ListChange::Set, [place, item]) => (*place, *item),
            (ListChange::Remove, [place]) => (*place, nothing),
            (ListChange::Clear, []) => (nothing, nothing),
            (ListChange::Push | ListChange::Set | ListChange::Remove | ListChange::Clear, _) => {
                return Err(Stop::Bug(call.at));
            }
        };
        let units = prices::call(count(&args)).saturating_add(prices::copying(size.values()));
        let instruction = Instruction::ChangeList {
            change,
            list: call.list.number,
            place: place.num,
            item,
            nums: self.narrow(size.nums, call.at)?,
            words: self.narrow(size.words, call.at)?,
        };
        self.emit(units, call.at, instruction);
        Ok(nothing)
    }

    /// `xs.size()`
    pub(super) fn list_size(
        &mut self,
        call: MethodCall<'a>,
        hint: Option<Registers<Address>>,
    ) -> Registers<Address> {
        let result = self.hint_or_fresh(hint, Size::NUM);
        let size = Instruction::ListSize {
            to: result.num,
            list: call.list.handle,
        };
        self.emit(prices::call(0), call.at, size);
        result
    }

    /// `xs.at(i)`, or the part of that item that has this `size` and comes after the values `skipped`. Only that part
    /// is copied, and paid for (ADR 0023).
    pub(super) fn list_at(
        &mut self,
        call: MethodCall<'a>,
        (skipped, size): (Size, Size),
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let result = self.hint_or_fresh(hint, size);
        let mark = self.mark();
        let args: Vec<Registers<Address>> = self.arguments(call.arguments)?;
        self.release(mark);
        let place = args.first().ok_or(Stop::Bug(call.at))?.num;
        let units = prices::call(count(&args)).saturating_add(prices::copying(size.values()));
        let at = Instruction::ListAt {
            to: result,
            list: call.list.handle,
            place,
            first: (
                self.narrow(skipped.nums, call.at)?,
                self.narrow(skipped.words, call.at)?,
            ),
            nums: self.narrow(size.nums, call.at)?,
            words: self.narrow(size.words, call.at)?,
        };
        self.emit(units, call.at, at);
        Ok(result)
    }

    /// `for item in xs`, newest first. The list can't change in the loop, so it's read where it is.
    pub(super) fn list_loop(&mut self, repeated: ForStmt<'a>, block: Block<'a>) -> Lowered<()> {
        let node = repeated.syntax();
        let span = node.span();
        let bug = Stop::Bug(span);
        let written = repeated.list().ok_or(bug)?;
        let Some(list) = self.named_list(written) else {
            return self.missing(Missing::Lists, written.syntax().span());
        };
        let id = self.checked.names().declared_by(node.id()).ok_or(bug)?;
        let size = self.size_of(list.item, span)?;
        let mark = self.mark();
        let item = self.fresh(size);
        self.body.names.insert(id, item);
        let counter = self
            .fresh(Size {
                nums: 0,
                words: LIST_COUNTER_WORDS,
            })
            .word;
        self.pay(prices::OPERATION, span);
        let none = self.constant_word(0);
        for (to, from) in [(counter.0, none.word), (counter.0.after(1), list.handle)] {
            let copy = Instruction::CopyWords {
                to: Word(to),
                from,
                count: 1,
            };
            self.emit(0, span, copy);
        }
        let (next, done) = (self.new_label(), self.new_label());
        self.step(0, span, Op::LoopStart(next));
        let pass = Instruction::ListNext {
            counter,
            to: item,
            nums: self.narrow(size.nums, span)?,
            words: self.narrow(size.words, span)?,
            done: Target::Label(done),
        };
        self.emit(0, span, pass);
        self.pay(prices::giving(size.values()), span);
        self.block(block)?;
        let target = Target::Label(next);
        self.emit(0, span, Instruction::Jump { target });
        self.step(0, span, Op::Label(done));
        self.release(mark);
        Ok(())
    }

    /// `count`, of the values of a record. That's at most 64 (LANGUAGE.md §7), so it fits.
    fn narrow(&self, values: u32, at: Span) -> Lowered<u8> {
        u8::try_from(values).map_err(|_| Stop::Bug(at))
    }
}
