//! Lists: their declarations, their methods, and `for item in xs` (LANGUAGE.md §5, BUILTINS.md §12).
//!
//! An item goes through registers, and a list never does. Where an expression gives a list, its value is only the
//! list's entry (`crate::lists`), in every file of its [`Registers`]: one that a declaration made, a parameter's, or
//! one of its own for an `if` expression or a call, which can give one of several lists.

use chartscript_check::builtins::Builtin;
use chartscript_check::{DeclarationId, DeclarationKind, Resolution, Type, TypeKind};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode as _, Block, CallSuffix, Expr, ForStmt, Suffix};

use super::calls::{Called, Shape, count};
use super::chain::{Chain, Link};
use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop, all_at};
use crate::instruction::Instruction;
use crate::ir::{Address, ChosenEntry, ListChoice, ListDeclaration, ListStart, Op, Target};
use crate::lists::ListChange;
use crate::prices;
use crate::registers::{ListId, Registers, Size};

/// A call that changes a list, which is a statement of its own.
#[derive(Clone, Copy)]
pub(super) struct ChangeCall<'a> {
    change: ListChange,
    list: ListId<Address>,
    /// The type of the list's items.
    item: Type,
    arguments: CallSuffix<'a>,
    /// From the list to the end of the call.
    at: Span,
}

/// A call of `at` or `size`, with the fields right after it.
#[derive(Clone, Copy)]
pub(super) struct ListRead<'a> {
    arguments: CallSuffix<'a>,
    /// From the list to the end of the call.
    at: Span,
    /// Which part of an item it gives, for `at`: what comes after the values `skipped`.
    part: Option<Size>,
    size: Size,
    pub(super) shape: Shape<'a>,
}

/// A new list that a statement declares.
struct Declared {
    item: Type,
    is_state: bool,
    /// Where the script writes what the list starts as.
    written: Span,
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
        let found = self.checked.names().declaration(id);
        let declared = Declared {
            item,
            is_state: found.is_some_and(|known| known.kind == DeclarationKind::State),
            written: value.syntax().span(),
        };
        let mark = self.mark();
        let list = if let Some((builtin, arguments)) = self.as_list_call(value) {
            // Giving the new list to the name copies nothing, because it's empty.
            let list = self.make_list(builtin, arguments, &declared)?;
            self.pay(prices::OPERATION, at);
            list
        } else {
            let from = self.value(Some(value), at)?;
            self.pay(prices::OPERATION, at);
            self.copy_of(from, &declared, at)?
        };
        self.release(mark);
        self.body.names.insert(id, list);
        if declared.is_state {
            self.note_keeper(at)?;
        }
        Ok(())
    }

    /// The call of `list` that `value` is, if it's one, and the built-in.
    fn as_list_call(&self, value: Expr<'a>) -> Option<(&'static Builtin, CallSuffix<'a>)> {
        let Some(Expr::Postfix(postfix)) = without_brackets(value) else {
            return None;
        };
        let mut suffixes = postfix.suffixes();
        let (Some(Suffix::Call(arguments)), None) = (suffixes.next(), suffixes.next()) else {
            return None;
        };
        match self.called(postfix.base()?)? {
            Resolution::Builtin(builtin) if builtin.name == "list" => Some((builtin, arguments)),
            Resolution::Builtin(_) | Resolution::Declared(_) | Resolution::Unresolved | _ => None,
        }
    }

    /// What the name called as `base` means.
    fn called(&self, base: Expr<'a>) -> Option<Resolution> {
        let Some(Expr::Name(name)) = without_brackets(base) else {
            return None;
        };
        self.checked.meaning(name.syntax().id())
    }

    /// `list(capacity: n)` that no `let` or `state` declares by itself, as in `f(list(capacity: 5))`. It stays empty,
    /// because only a declared list can change.
    pub(super) fn unnamed_list(
        &mut self,
        builtin: &'static Builtin,
        call: &Called<'a>,
    ) -> Lowered<Registers<Address>> {
        let declared = Declared {
            item: self.item_type_of_call(call.arguments, call.at)?,
            is_state: false,
            written: call.at,
        };
        let mark = self.mark();
        let list = self.make_list(builtin, call.arguments, &declared)?;
        self.release(mark);
        Ok(list)
    }

    /// The type of the items of the list that the call of `arguments`, which ends at the end of `at`, gives.
    fn item_type_of_call(&self, arguments: CallSuffix<'a>, at: Span) -> Lowered<Type> {
        let given = self.checked.types().of_expression(arguments.syntax().id());
        let item = given.and_then(|ty| self.item_type(ty));
        item.ok_or(Stop::Bug(at))
    }

    /// The new, empty list that a call of `builtin`, which is `list`, with `arguments` makes.
    fn make_list(
        &mut self,
        builtin: &'static Builtin,
        arguments: CallSuffix<'a>,
        declared: &Declared,
    ) -> Lowered<Registers<Address>> {
        let bug = Stop::Bug(declared.written);
        let places = self.arguments(arguments)?;
        let [capacity] = builtin.signature.ok_or(bug)?.params else {
            return Err(bug);
        };
        let given = self.argument_of(capacity, arguments, &places).ok_or(bug)?;
        self.pay(prices::call(count(&places)), declared.written);
        self.declare_list(ListStart::Empty(given.num), declared, declared.written)
    }

    /// A new list that starts as a copy of `from`. The caller pays for the operation at `at`, and the instruction for
    /// the items.
    fn copy_of(
        &mut self,
        from: Registers<Address>,
        declared: &Declared,
        at: Span,
    ) -> Lowered<Registers<Address>> {
        self.declare_list(ListStart::CopyOf(list_id(from)), declared, at)
    }

    fn declare_list(
        &mut self,
        starts: ListStart,
        declared: &Declared,
        at: Span,
    ) -> Lowered<Registers<Address>> {
        let item = self.kept_size_of(declared.item, declared.written)?;
        let list = self.next_list();
        let step = ListDeclaration {
            list,
            starts,
            item,
            is_state: declared.is_state,
            made_at: declared.written,
        };
        self.step(0, at, Op::DeclareList(step));
        Ok(all_at(Address::List(list)))
    }

    /// The number of a new list among the body's.
    const fn next_list(&mut self) -> u32 {
        let list = self.body.current.lists;
        self.body.current.lists = list.saturating_add(1);
        list
    }

    /// Where a value of type `ty` and this `size`, given at `at`, goes: `hint`, or else fresh registers. A list takes no
    /// registers, so without a hint it gets a new entry that `choose_list` can point at a list.
    pub(super) fn place_for(
        &mut self,
        ty: Type,
        size: Size,
        hint: Option<Registers<Address>>,
        at: Span,
    ) -> Lowered<Registers<Address>> {
        if let Some(place) = hint {
            return Ok(place);
        }
        let Some(item_type) = self.item_type(ty) else {
            return Ok(self.fresh(size));
        };
        let item = self.kept_size_of(item_type, at)?;
        let list = self.next_list();
        self.step(0, at, Op::AddChosenEntry(ChosenEntry { list, item }));
        Ok(all_at(Address::List(list)))
    }

    /// Makes the entry `to` stand for the list `from`, whose items have type `item`, unless it's that entry already.
    pub(super) fn choose_list(
        &mut self,
        to: Registers<Address>,
        from: Registers<Address>,
        item: Type,
        at: Span,
    ) -> Lowered<()> {
        if to != from {
            let choice = ListChoice {
                list: list_id(to),
                from: list_id(from),
                item: self.kept_size_of(item, at)?,
            };
            self.step(0, at, Op::ChooseList(choice));
        }
        Ok(())
    }

    /// The call that `chain` is, if it changes a list, as `xs.push(1)` does.
    pub(super) fn change_call(&self, chain: &Chain<'a>) -> Lowered<Option<ChangeCall<'a>>> {
        let called = chain.links.split_first();
        let method = called.and_then(|(name, links)| method_called(&name.suffix, links));
        let Some((method_call, _)) = method else {
            return Ok(None);
        };
        let MethodCall {
            name,
            arguments,
            at,
        } = method_call;
        let ty = self.checked.types().of_expression(chain.base.syntax().id());
        let item = ty.and_then(|found| self.item_type(found));
        let Some((change, item_type)) = ListChange::named(name).zip(item) else {
            return Ok(None);
        };
        // The checker lets only a list that `let` or `state` declares change, by its name.
        let bug = Stop::Bug(at);
        let Expr::Name(written) = chain.base else {
            return Err(bug);
        };
        let Some(Resolution::Declared(id)) = self.checked.meaning(written.syntax().id()) else {
            return Err(bug);
        };
        let list = self.body.names.get(&id).copied().ok_or(bug)?;
        Ok(Some(ChangeCall {
            change,
            list: list_id(list),
            item: item_type,
            arguments,
            at,
        }))
    }

    /// Runs `call`, which gives no value.
    pub(super) fn change_list(&mut self, call: &ChangeCall<'a>) -> Lowered<()> {
        let mark = self.mark();
        let args = self.arguments(call.arguments)?;
        self.release(mark);
        let bug = Stop::Bug(call.at);
        let nothing = all_at(Address::Local(0));
        let size = if call.change.has_item() {
            self.kept_size_of(call.item, call.at)?
        } else {
            Size::default()
        };
        let (place, item) = match (call.change, args.as_slice()) {
            (ListChange::Push, [item]) => (nothing, *item),
            (ListChange::Set, [place, item]) => (*place, *item),
            (ListChange::Remove, [place]) => (*place, nothing),
            (ListChange::Clear, []) => (nothing, nothing),
            (ListChange::Push | ListChange::Set | ListChange::Remove | ListChange::Clear, _) => {
                return Err(bug);
            }
        };
        let instruction = Instruction::ChangeList {
            change: call.change,
            list: call.list,
            place: place.num,
            item,
            nums: narrow(size.nums, call.at)?,
            words: narrow(size.words, call.at)?,
        };
        let units = prices::call(count(&args)).saturating_add(prices::copying(size.values()));
        self.emit(units, call.at, instruction);
        Ok(())
    }

    /// The call of `at` or `size` after a list of items of type `item`, which starts with the suffix `name` at `at`
    /// and goes on in `links`, and the links after it. Fields right after it belong to it, because `xs.at(i).price`
    /// copies only that field (ADR 0023).
    pub(super) fn parse_list_read<'l>(
        &mut self,
        (name, links): (&Suffix<'a>, &'l [Link<'a>]),
        item: Type,
        at: Span,
    ) -> Lowered<(ListRead<'a>, &'l [Link<'a>])> {
        let bug = Stop::Bug(at);
        let (method, after) = method_called(name, links).ok_or(bug)?;
        let (part, shape, left) = match method.name {
            "at" => {
                let (skipped, shape, left) = self.fields(Shape::Type(item), after)?;
                (Some(skipped), shape, left)
            }
            "size" => (None, Shape::Scalar(Size::NUM), after),
            _ => return Err(bug),
        };
        let read = ListRead {
            arguments: method.arguments,
            at: method.at,
            part,
            size: self.size_of_shape(shape, at)?,
            shape,
        };
        Ok((read, left))
    }

    /// Reads `list` as `read` says.
    ///
    /// A place can have such a call in it, as deep as calls nest, so what comes after the arguments is in a function
    /// of its own.
    pub(super) fn read_list(
        &mut self,
        list: Registers<Address>,
        read: &ListRead<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let result = self.hint_or_fresh(hint, read.size);
        let mark = self.mark();
        let args = self.arguments(read.arguments)?;
        self.release(mark);
        self.emit_list_read(list_id(list), read, &args, result)?;
        Ok(result)
    }

    /// Runs `read`, whose arguments are at `args`, on `list`, and puts what it gives in `to`.
    fn emit_list_read(
        &mut self,
        list: ListId<Address>,
        read: &ListRead<'a>,
        args: &[Registers<Address>],
        to: Registers<Address>,
    ) -> Lowered<()> {
        let at = read.at;
        let call = prices::call(count(args));
        let Some(skipped) = read.part else {
            self.emit(call, at, Instruction::ListSize { to: to.num, list });
            return Ok(());
        };
        let instruction = Instruction::ListAt {
            to,
            list,
            place: args.first().ok_or(Stop::Bug(at))?.num,
            first: (narrow(skipped.nums, at)?, narrow(skipped.words, at)?),
            nums: narrow(read.size.nums, at)?,
            words: narrow(read.size.words, at)?,
        };
        let units = call.saturating_add(prices::copying(read.size.values()));
        self.emit(units, at, instruction);
        Ok(())
    }

    /// `for item in xs`, newest first.
    pub(super) fn list_loop(&mut self, repeated: ForStmt<'a>, block: Block<'a>) -> Lowered<()> {
        let node = repeated.syntax();
        let span = node.span();
        let bug = Stop::Bug(span);
        let written = repeated.list().and_then(without_brackets).ok_or(bug)?;
        let ty = self.checked.types().of_expression(written.syntax().id());
        let item = ty.and_then(|found| self.item_type(found)).ok_or(bug)?;
        let id = self.checked.names().declared_by(node.id()).ok_or(bug)?;
        let mark = self.mark();
        let given = self.value(Some(written), span)?;
        let size = self.kept_size_of(item, span)?;
        self.pay(prices::OPERATION, span);
        let list = if self.can_change_in_loop(written) {
            let copied = Declared {
                item,
                is_state: false,
                written: written.syntax().span(),
            };
            self.copy_of(given, &copied, span)?
        } else {
            given
        };
        let variable = self.fresh(size);
        self.body.names.insert(id, variable);
        let counter = self.fresh(Size::WORD).word;
        let no_passes = Instruction::CopyWords {
            to: counter,
            from: self.constant_word(0).word,
            count: 1,
        };
        self.emit(0, span, no_passes);
        let (next, done) = (self.new_label(), self.new_label());
        self.step(0, span, Op::LoopStart(next));
        let pass = Instruction::ListNext {
            counter,
            list: list_id(list),
            to: variable,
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

    /// Whether the body of a `for` over `written` could change the list it goes over, so that the loop needs a copy
    /// (ADR 0023). The checker lets it change neither a list that `written` names nor one passed to the function. But
    /// it doesn't look into an `if` expression or a call of the script's own function, which can give one that the
    /// body names.
    fn can_change_in_loop(&self, written: Expr<'a>) -> bool {
        match written {
            Expr::If(_) => true,
            Expr::Postfix(postfix) => {
                let called = postfix.base().and_then(|base| self.called(base));
                matches!(called, Some(Resolution::Declared(_)))
            }
            Expr::Name(_)
            | Expr::Binary(_)
            | Expr::Unary(_)
            | Expr::IsNa(_)
            | Expr::Literal(_)
            | Expr::Text(_)
            | Expr::Paren(_)
            | _ => false,
        }
    }
}

/// A call of a list's method.
struct MethodCall<'a> {
    name: &'a str,
    arguments: CallSuffix<'a>,
    /// From the list to the end of the call.
    at: Span,
}

/// The call of a method after a list, if there's one: the suffix `name`, and the arguments that `links` start with.
/// Gives the links after it too.
fn method_called<'a, 'l>(
    name: &Suffix<'a>,
    links: &'l [Link<'a>],
) -> Option<(MethodCall<'a>, &'l [Link<'a>])> {
    let Suffix::Field(field) = name else {
        return None;
    };
    let (call, after) = links.split_first()?;
    let Suffix::Call(arguments) = call.suffix else {
        return None;
    };
    let method = MethodCall {
        name: field.name()?.text(),
        arguments,
        at: call.span,
    };
    Some((method, after))
}

/// The entry of the list that's the value at `value`.
const fn list_id(value: Registers<Address>) -> ListId<Address> {
    ListId(value.word.0)
}

/// How many values of a file a record has. That's at most 64 (LANGUAGE.md §7), so it fits.
fn narrow(values: u32, at: Span) -> Lowered<u8> {
    u8::try_from(values).ok().ok_or(Stop::Bug(at))
}
