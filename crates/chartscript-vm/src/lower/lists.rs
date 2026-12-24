//! Lists: their declarations, their methods, and `for item in xs` (LANGUAGE.md §5, BUILTINS.md §12).
//!
//! An item goes through registers, and a whole list never does. What only reads a list takes the list's handle
//! (`crate::lists`), which a name that holds a list keeps in a word. A change always works on a name that `let` or
//! `state` declares, so it names the list itself.

use chartscript_check::builtins::Builtin;
use chartscript_check::{DeclarationId, DeclarationKind, Resolution, Type, TypeKind};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode as _, Block, CallSuffix, Expr, ForStmt, Suffix};

use super::calls::{Shape, count};
use super::chain::{Chain, Link};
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
    pub(super) handle: Word<Address>,
    /// The type of its items.
    pub(super) item: Type,
}

/// A call of a list's method.
#[derive(Clone, Copy)]
pub(super) struct MethodCall<'a> {
    list: NamedList,
    method: Method,
    arguments: CallSuffix<'a>,
    /// From the list to the end of the call.
    at: Span,
}

/// The call of a list's method, with the fields right after it.
#[derive(Clone, Copy)]
pub(super) struct MethodRead<'a> {
    call: MethodCall<'a>,
    /// Which part of an item it gives, for `at`: what comes after the values `skipped`.
    skipped: Size,
    size: Size,
    pub(super) shape: Shape<'a>,
    /// How many suffixes it takes.
    pub(super) links: usize,
}

/// What a method does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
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
        at: Span,
    ) -> Lowered<()> {
        let declared = self.checked.names().declaration(id);
        let is_state = declared.is_some_and(|found| found.kind == DeclarationKind::State);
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
            made_at: written,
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

    /// The call of a list's method that `chain` starts with, if it does.
    pub(super) fn method_call(&self, chain: &Chain<'a>) -> Option<MethodCall<'a>> {
        let [
            Link {
                suffix: Suffix::Field(name),
                ..
            },
            Link {
                suffix: Suffix::Call(arguments),
                span,
            },
            ..,
        ] = chain.links.as_slice()
        else {
            return None;
        };
        Some(MethodCall {
            list: self.named_list(chain.base)?,
            method: Method::named(name.name()?.text())?,
            arguments: *arguments,
            at: *span,
        })
    }

    /// What `call`, which `chain` starts with, gives with the fields after it.
    pub(super) fn method_read(
        &mut self,
        call: MethodCall<'a>,
        chain: &Chain<'a>,
    ) -> Lowered<MethodRead<'a>> {
        // The method's name and its arguments.
        let mut links = 2_usize;
        let mut skipped = Size::default();
        let mut shape = match call.method {
            Method::At => Shape::Type(call.list.item),
            Method::Size => Shape::Scalar(Size::NUM),
            Method::Change(_) => Shape::Scalar(Size::default()),
        };
        // `xs.at(i).price` copies only that field (ADR 0023).
        for link in chain.links.iter().skip(links) {
            let Suffix::Field(field) = link.suffix else {
                break;
            };
            let (by, field_shape) = self.field(shape, field)?;
            skipped = skipped.plus(by);
            shape = field_shape;
            links = links.saturating_add(1);
        }
        Ok(MethodRead {
            call,
            skipped,
            size: self.size_of_shape(shape, call.at)?,
            shape,
            links,
        })
    }

    /// Calls the method that `read` says. A call that changes a list gives no value, so nothing reads one there.
    ///
    /// A place can have such a call in it, as deep as calls nest, so what comes after the arguments is in a function
    /// of its own.
    pub(super) fn method(
        &mut self,
        read: &MethodRead<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let result = self.hint_or_fresh(hint, read.size);
        let mark = self.mark();
        let args = self.arguments(read.call.arguments)?;
        self.release(mark);
        self.run_method(read, &args, result)?;
        Ok(result)
    }

    /// Runs the call of `read`, whose arguments are at `args`, and puts what it gives in `result`.
    fn run_method(
        &mut self,
        read: &MethodRead<'a>,
        args: &[Registers<Address>],
        result: Registers<Address>,
    ) -> Lowered<()> {
        let (instruction, copied) = match read.call.method {
            Method::Change(change) => self.change_of(read.call, change, args)?,
            Method::Size => {
                let size = Instruction::ListSize {
                    to: result.num,
                    list: read.call.list.handle,
                };
                (size, Size::default())
            }
            Method::At => (read.item_at(args, result)?, read.size),
        };
        let units = prices::call(count(args)).saturating_add(prices::copying(copied.values()));
        self.emit(units, read.call.at, instruction);
        Ok(())
    }

    /// The instruction of `call`, which makes `change` with its arguments at `args`, and the size of the item it
    /// copies.
    fn change_of(
        &mut self,
        call: MethodCall<'a>,
        change: ListChange,
        args: &[Registers<Address>],
    ) -> Lowered<(Instruction<Address, Target>, Size)> {
        let nothing = all_at(Address::Local(0));
        let size = if change.has_item() {
            self.size_of(call.list.item, call.at)?
        } else {
            Size::default()
        };
        let (place, item) = match (change, args) {
            (ListChange::Push, [item]) => (nothing, *item),
            (ListChange::Set, [place, item]) => (*place, *item),
            (ListChange::Remove, [place]) => (*place, nothing),
            (ListChange::Clear, []) => (nothing, nothing),
            (ListChange::Push | ListChange::Set | ListChange::Remove | ListChange::Clear, _) => {
                return Err(Stop::Bug(call.at));
            }
        };
        let instruction = Instruction::ChangeList {
            change,
            list: call.list.number,
            place: place.num,
            item,
            nums: narrow(size.nums, call.at)?,
            words: narrow(size.words, call.at)?,
        };
        Ok((instruction, size))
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
        let no_passes = self.constant_word(0);
        for (to, from) in [
            (counter.0, no_passes.word),
            (counter.0.after(1), list.handle),
        ] {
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
            nums: narrow(size.nums, span)?,
            words: narrow(size.words, span)?,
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
}

impl MethodRead<'_> {
    /// The instruction of an `at` whose arguments are at `args`, which puts the part of the item in `to`.
    fn item_at(
        &self,
        args: &[Registers<Address>],
        to: Registers<Address>,
    ) -> Lowered<Instruction<Address, Target>> {
        let at = self.call.at;
        Ok(Instruction::ListAt {
            to,
            list: self.call.list.handle,
            place: args.first().ok_or(Stop::Bug(at))?.num,
            first: (
                narrow(self.skipped.nums, at)?,
                narrow(self.skipped.words, at)?,
            ),
            nums: narrow(self.size.nums, at)?,
            words: narrow(self.size.words, at)?,
        })
    }
}

/// How many values of a file a record has. That's at most 64 (LANGUAGE.md §7), so it fits.
fn narrow(values: u32, at: Span) -> Lowered<u8> {
    u8::try_from(values).ok().ok_or(Stop::Bug(at))
}
