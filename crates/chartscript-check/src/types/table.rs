//! The types of a script and how two are made one: a union-find over type variables.
//!
//! A type the checker doesn't know yet is a variable: the items of `list(capacity: 5)` until
//! something is pushed, a `state` that starts as `na`, a parameter before the body uses it.
//! [`TypeTable::unify`] makes two types one, binding variables as it goes, and fails when they
//! can't be. A failed unification puts back every slot it changed, so an error names the types
//! as they were and leaves no half-bound type behind to cause a second error.
//!
//! Every walk over a type is bounded. A record holds at most 64 fields, counting those of the
//! records inside it (ADR 0014), so a type the script can have is at most 65 levels deep and
//! [`UNIFY_STEPS`] steps across. Past either the walk stops with [`Mismatch::TooLarge`], so a
//! crafted script can't make one walk deep or long.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_syntax::Span;

use super::{Field, Type};
use crate::builtins::{TYPE_KEYWORDS, ValueType};
use crate::errors::TypeName;

/// The most fields a record may have, counting those of the records inside it (ADR 0014).
pub(super) const MAX_FIELDS: usize = 64;

/// How deep a walk over a type goes before it gives up: a record inside a record, 64 deep, with a
/// list around it.
const MAX_DEPTH: usize = MAX_FIELDS.saturating_add(2);

/// How deep [`TypeTable::describe`] looks into a type: the types of a record's fields, and the
/// names of the fields of a record in one of them.
const DESCRIBED_DEPTH: usize = 2;

/// How many pairs of types one unification may visit. Two types of at most 64 fields each take
/// far fewer, so only a crafted script reaches it.
const UNIFY_STEPS: usize = 4_096;

/// The slot of `Nothing`, after the 13 value types, which start the table in the order of
/// [`TYPE_KEYWORDS`].
const NOTHING: Type = Type(13);
/// The slot of `Unknown`.
const UNKNOWN: Type = Type(14);

/// Why two types can't be made one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mismatch {
    /// They're different types.
    Different,
    /// A record would get more than 64 fields, or hold itself.
    TooLarge,
}

/// A field read from a value whose type isn't known yet, checked once it is.
#[derive(Clone, Debug)]
pub(super) struct PendingField {
    pub(super) name: String,
    pub(super) result: Type,
    pub(super) span: Span,
}

/// What a slot of the table holds.
#[derive(Clone, Debug)]
pub(super) enum Slot {
    Value(ValueType),
    /// Fields sorted by name, all different.
    Record(Vec<Field>),
    List(Type),
    /// What an output, an effect or `push` gives.
    Nothing,
    /// A type that couldn't be worked out because of an error found already. It goes with any
    /// other, so one mistake gives one error.
    Unknown,
    /// A type not known yet. `na` says it came from `na`, so it can only be a number or a colour.
    /// `size` counts the variables merged into it, so merging links the smaller into the larger
    /// and every chain of links stays short: at most `log2` of the variables.
    Var {
        na: bool,
        fields: Vec<PendingField>,
        size: u32,
    },
    /// The same type as another slot.
    Link(Type),
}

/// Every type in a script.
#[derive(Clone, Debug)]
pub(super) struct TypeTable {
    slots: Vec<Slot>,
    /// Steps left in the unification under way.
    steps: usize,
    /// Each slot the unification under way changed, with what it held before, so a failed one
    /// can put them back.
    trail: Vec<(Type, Slot)>,
    /// Fields read from a variable that turned out to be a type without them, as the field's
    /// span and the type.
    pub(super) missing_fields: Vec<(Span, String, Type)>,
}

impl TypeTable {
    pub(super) fn new() -> Self {
        let mut slots: Vec<Slot> = TYPE_KEYWORDS
            .iter()
            .map(|(_, ty)| Slot::Value(*ty))
            .collect();
        slots.push(Slot::Nothing);
        slots.push(Slot::Unknown);
        Self {
            slots,
            steps: 0,
            trail: Vec::new(),
            missing_fields: Vec::new(),
        }
    }

    pub(super) fn value(ty: ValueType) -> Type {
        let index = TYPE_KEYWORDS
            .iter()
            .position(|(_, known)| *known == ty)
            .and_then(|index| u32::try_from(index).ok());
        index.map_or(UNKNOWN, Type)
    }

    pub(super) const fn nothing() -> Type {
        NOTHING
    }

    pub(super) const fn unknown() -> Type {
        UNKNOWN
    }

    /// A new variable, which `na` limits to a number or a colour.
    pub(super) fn var(&mut self, na: bool) -> Type {
        self.push(Slot::Var {
            na,
            fields: Vec::new(),
            size: 1,
        })
    }

    pub(super) fn list(&mut self, item: Type) -> Type {
        self.push(Slot::List(item))
    }

    /// A record of `fields`, whose names are all different.
    pub(super) fn record(&mut self, mut fields: Vec<Field>) -> Type {
        fields.sort_by(|a, b| a.name.cmp(&b.name));
        self.push(Slot::Record(fields))
    }

    fn push(&mut self, slot: Slot) -> Type {
        // A script of 1 MiB has far fewer than u32::MAX types.
        let id = Type(u32::try_from(self.slots.len()).unwrap_or(u32::MAX));
        self.slots.push(slot);
        id
    }

    /// The slot `ty` stands for, after its links.
    pub(super) fn slot(&self, ty: Type) -> &Slot {
        self.slots
            .get(self.find(ty).index())
            .unwrap_or(&Slot::Unknown)
    }

    /// The type `ty` stands for, following links.
    pub(super) fn find(&self, ty: Type) -> Type {
        let mut found = ty;
        // Each link points at a slot made later or bound later, so this ends; the bound keeps a
        // bug from looping.
        for _ in 0..self.slots.len() {
            match self.slots.get(found.index()) {
                Some(Slot::Link(next)) => found = *next,
                _ => break,
            }
        }
        found
    }

    /// Whether `ty` is the value type `value`.
    pub(super) fn is(&self, ty: Type, value: ValueType) -> bool {
        matches!(self.slot(ty), Slot::Value(found) if *found == value)
    }

    pub(super) fn is_unknown(&self, ty: Type) -> bool {
        matches!(self.slot(ty), Slot::Unknown)
    }

    /// Whether `ty` isn't known yet.
    pub(super) fn is_var(&self, ty: Type) -> bool {
        matches!(self.slot(ty), Slot::Var { .. })
    }

    /// The field `name` of the record `ty`, if it is one with that field.
    pub(super) fn field(&self, ty: Type, name: &str) -> Option<Type> {
        let Slot::Record(fields) = self.slot(ty) else {
            return None;
        };
        fields
            .binary_search_by(|field| field.name.as_str().cmp(name))
            .ok()
            .and_then(|index| fields.get(index))
            .map(|field| field.ty)
    }

    /// Records that the variable `var` has a field `name` of type `result`, read at `span`, to
    /// check once `var` is known.
    pub(super) fn expect_field(&mut self, var: Type, field: PendingField) {
        let found = self.find(var);
        if let Some(Slot::Var { fields, .. }) = self.slots.get_mut(found.index()) {
            fields.push(field);
        }
    }

    /// Makes `a` and `b` one type, binding the variables in them. If they can't be, every slot is
    /// put back as it was.
    pub(super) fn unify(&mut self, a: Type, b: Type) -> Result<(), Mismatch> {
        self.steps = UNIFY_STEPS;
        self.trail.clear();
        let missing = self.missing_fields.len();
        let unified = self.unify_at(a, b, 0);
        if unified.is_err() {
            while let Some((ty, slot)) = self.trail.pop() {
                if let Some(changed) = self.slots.get_mut(ty.index()) {
                    *changed = slot;
                }
            }
            self.missing_fields.truncate(missing);
        }
        self.trail.clear();
        unified
    }

    fn unify_at(&mut self, first: Type, second: Type, depth: usize) -> Result<(), Mismatch> {
        let (a, b) = (self.find(first), self.find(second));
        if a == b {
            return Ok(());
        }
        self.steps = self.steps.checked_sub(1).ok_or(Mismatch::TooLarge)?;
        if depth > MAX_DEPTH {
            return Err(Mismatch::TooLarge);
        }
        match (self.slot(a), self.slot(b)) {
            (Slot::Var { .. }, _) => self.bind(a, b, depth),
            (_, Slot::Var { .. }) => self.bind(b, a, depth),
            // Each value type has one slot, so two of the same are the same slot, found above.
            (Slot::Unknown, _) | (_, Slot::Unknown) | (Slot::Nothing, Slot::Nothing) => Ok(()),
            (Slot::List(x), Slot::List(y)) => {
                let (x_item, y_item) = (*x, *y);
                self.unify_at(x_item, y_item, depth.saturating_add(1))
            }
            (Slot::Record(x), Slot::Record(y)) => {
                let pairs = same_fields(x, y).ok_or(Mismatch::Different)?;
                pairs.into_iter().try_for_each(|(x_field, y_field)| {
                    self.unify_at(x_field, y_field, depth.saturating_add(1))
                })
            }
            _ => Err(Mismatch::Different),
        }
    }

    /// Binds the variable `var` to `to`, which isn't the same slot.
    fn bind(&mut self, var: Type, to: Type, depth: usize) -> Result<(), Mismatch> {
        match self.slot(to) {
            Slot::Var { .. } => return self.merge(var, to),
            Slot::Unknown => {
                self.unlink(var, to);
                return Ok(());
            }
            Slot::Value(_) | Slot::Record(_) | Slot::List(_) | Slot::Nothing | Slot::Link(_) => {}
        }
        let na = matches!(self.slot(var), Slot::Var { na: true, .. });
        if na && !(self.is(to, ValueType::Number) || self.is(to, ValueType::Color)) {
            return Err(Mismatch::Different);
        }
        if self.holds(to, var, 0)? {
            return Err(Mismatch::TooLarge);
        }
        for field in self.unlink(var, to) {
            self.check_pending(to, field, depth)?;
        }
        Ok(())
    }

    /// Merges two variables, linking the one with fewer merged into it to the other.
    fn merge(&mut self, a: Type, b: Type) -> Result<(), Mismatch> {
        let merged = |slot: &Slot| match slot {
            Slot::Var { size, .. } => *size,
            Slot::Value(_)
            | Slot::Record(_)
            | Slot::List(_)
            | Slot::Nothing
            | Slot::Unknown
            | Slot::Link(_) => 0,
        };
        let (from, into) = if merged(self.slot(a)) > merged(self.slot(b)) {
            (b, a)
        } else {
            (a, b)
        };
        let Some(Slot::Var { na, fields, size }) = self.take(from, into) else {
            return Err(Mismatch::Different);
        };
        self.save(into);
        if let Some(Slot::Var {
            na: into_na,
            fields: into_fields,
            size: into_size,
        }) = self.slots.get_mut(into.index())
        {
            *into_na |= na;
            into_fields.extend(fields);
            *into_size = into_size.saturating_add(size);
            // `na` is a number or a colour, and neither has fields.
            if *into_na && !into_fields.is_empty() {
                return Err(Mismatch::Different);
            }
        }
        Ok(())
    }

    /// Links the variable `var` to `to`, giving back the fields read from it.
    fn unlink(&mut self, var: Type, to: Type) -> Vec<PendingField> {
        if let Some(Slot::Var { fields, .. }) = self.take(var, to) {
            fields
        } else {
            Vec::new()
        }
    }

    /// Replaces the slot of `ty` with a link to `to`, giving back what it held.
    fn take(&mut self, ty: Type, to: Type) -> Option<Slot> {
        self.save(ty);
        let slot = self.slots.get_mut(ty.index())?;
        Some(core::mem::replace(slot, Slot::Link(to)))
    }

    /// Keeps what the slot of `ty` holds, to put back if the unification fails.
    fn save(&mut self, ty: Type) {
        if let Some(slot) = self.slots.get(ty.index()) {
            self.trail.push((ty, slot.clone()));
        }
    }

    /// Checks a field read from a variable now bound to `ty`.
    fn check_pending(
        &mut self,
        ty: Type,
        field: PendingField,
        depth: usize,
    ) -> Result<(), Mismatch> {
        if self.is_unknown(ty) {
            return Ok(());
        }
        if let Some(found) = self.field(ty, &field.name) {
            return self.unify_at(found, field.result, depth.saturating_add(1));
        }
        self.missing_fields.push((field.span, field.name, ty));
        self.unify_at(field.result, UNKNOWN, depth.saturating_add(1))
    }

    /// Whether `ty` holds the variable `var`, which would make a type that holds itself.
    fn holds(&mut self, ty: Type, var: Type, depth: usize) -> Result<bool, Mismatch> {
        self.steps = self.steps.checked_sub(1).ok_or(Mismatch::TooLarge)?;
        if depth > MAX_DEPTH {
            return Err(Mismatch::TooLarge);
        }
        let found = self.find(ty);
        if found == var {
            return Ok(true);
        }
        let inner: Vec<Type> = match self.slot(found) {
            Slot::List(item) => Vec::from([*item]),
            Slot::Record(fields) => fields.iter().map(|field| field.ty).collect(),
            Slot::Value(_) | Slot::Nothing | Slot::Unknown | Slot::Var { .. } | Slot::Link(_) => {
                Vec::new()
            }
        };
        for part in inner {
            if self.holds(part, var, depth.saturating_add(1))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// How many fields `ty` has, counting those of the records inside it, or `None` past
    /// [`MAX_FIELDS`].
    pub(super) fn field_count(&self, ty: Type) -> Option<usize> {
        let mut count = 0_usize;
        let mut stack = Vec::from([ty]);
        while let Some(next) = stack.pop() {
            if let Slot::Record(fields) = self.slot(next) {
                count = count.saturating_add(fields.len());
                if count > MAX_FIELDS {
                    return None;
                }
                stack.extend(fields.iter().map(|field| field.ty));
            }
        }
        Some(count)
    }

    /// The name of `ty` for an error.
    pub(super) fn describe(&self, ty: Type) -> TypeName {
        self.describe_at(ty, 0)
    }

    /// The name of a record with `fields`.
    pub(super) fn describe_fields(&self, fields: &[Field]) -> TypeName {
        TypeName::Record(
            fields
                .iter()
                .map(|field| (field.name.clone(), self.describe_at(field.ty, 1)))
                .collect(),
        )
    }

    /// The name of `ty` at `depth` levels inside the type an error names. A message shows the
    /// types of a record's fields, and the names of the fields of a record inside it, so the walk
    /// stops two levels down, after at most 65 × 65 fields.
    fn describe_at(&self, ty: Type, depth: usize) -> TypeName {
        if depth > DESCRIBED_DEPTH {
            return TypeName::Unknown;
        }
        let inner = depth.saturating_add(1);
        match self.slot(ty) {
            Slot::Value(value) => TypeName::Value(*value),
            Slot::Record(fields) => TypeName::Record(
                fields
                    .iter()
                    .take(MAX_FIELDS.saturating_add(1))
                    .map(|field| (field.name.clone(), self.describe_at(field.ty, inner)))
                    .collect(),
            ),
            Slot::List(item) => {
                let unknown = match self.slot(*item) {
                    Slot::Var { na, fields, .. } => !na && fields.is_empty(),
                    Slot::Unknown => true,
                    Slot::Value(_)
                    | Slot::Record(_)
                    | Slot::List(_)
                    | Slot::Nothing
                    | Slot::Link(_) => false,
                };
                let named = (!unknown).then(|| Box::new(self.describe_at(*item, inner)));
                TypeName::List(named)
            }
            Slot::Nothing => TypeName::Nothing,
            Slot::Var { na: true, .. } => TypeName::Na,
            // Fields read from it say it's a record with at least those.
            Slot::Var {
                na: false, fields, ..
            } if !fields.is_empty() => {
                let mut read: Vec<(String, TypeName)> = Vec::new();
                for field in fields.iter().take(MAX_FIELDS) {
                    if !read.iter().any(|(name, _)| *name == field.name) {
                        read.push((field.name.clone(), self.describe_at(field.result, inner)));
                    }
                }
                read.sort_by(|a, b| a.0.cmp(&b.0));
                TypeName::Record(read)
            }
            Slot::Var { na: false, .. } | Slot::Unknown | Slot::Link(_) => TypeName::Unknown,
        }
    }

    /// Settles every type left unknown: one from `na` is a number (ADR 0005), and any other, such
    /// as a parameter of a function never called, stays unknown.
    pub(super) fn settle(&mut self) {
        for index in 0..self.slots.len() {
            if let Some(slot) = self.slots.get_mut(index)
                && let Slot::Var { na, .. } = slot
            {
                let to = if *na {
                    Self::value(ValueType::Number)
                } else {
                    UNKNOWN
                };
                *slot = Slot::Link(to);
            }
        }
    }
}

impl Type {
    fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// The types of the fields `a` and `b` share, side by side, if they have the same names.
fn same_fields(a: &[Field], b: &[Field]) -> Option<Vec<(Type, Type)>> {
    if a.len() != b.len() {
        return None;
    }
    a.iter()
        .zip(b)
        .map(|(x, y)| (x.name == y.name).then_some((x.ty, y.ty)))
        .collect()
}

#[cfg(test)]
mod tests {
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    use chartscript_syntax::Span;

    use super::{MAX_DEPTH, MAX_FIELDS, Mismatch, PendingField, Slot, TypeTable};
    use crate::builtins::ValueType;
    use crate::types::{Field, Type};

    const NUMBER: ValueType = ValueType::Number;

    fn number() -> Type {
        TypeTable::value(NUMBER)
    }

    fn text() -> Type {
        TypeTable::value(ValueType::Text)
    }

    fn record(table: &mut TypeTable, written: &[(&str, Type)]) -> Type {
        let fields = written
            .iter()
            .map(|(name, ty)| Field {
                name: String::from(*name),
                ty: *ty,
            })
            .collect();
        table.record(fields)
    }

    /// How many links `ty` follows to its slot.
    fn links(table: &TypeTable, ty: Type) -> usize {
        let mut count = 0_usize;
        let mut found = ty;
        while let Some(Slot::Link(next)) = table.slots.get(found.index()) {
            found = *next;
            count = count.saturating_add(1);
        }
        count
    }

    #[test]
    fn value_types_are_fixed_slots() {
        let table = TypeTable::new();
        assert!(table.is(number(), NUMBER), "a number");
        assert!(!table.is(text(), NUMBER), "text isn't a number");
        assert!(table.is_unknown(TypeTable::unknown()), "unknown");
        assert!(!table.is_unknown(number()), "a number is known");
        assert!(
            matches!(table.slot(TypeTable::nothing()), Slot::Nothing),
            "nothing"
        );
        assert_eq!(
            TypeTable::value(ValueType::Symbol),
            Type(12),
            "the last value type"
        );
    }

    #[test]
    fn values_unify_only_with_themselves() {
        let mut table = TypeTable::new();
        assert_eq!(table.unify(number(), number()), Ok(()), "the same");
        assert_eq!(
            table.unify(number(), text()),
            Err(Mismatch::Different),
            "different"
        );
        assert_eq!(
            table.unify(number(), TypeTable::unknown()),
            Ok(()),
            "unknown fits"
        );
        assert_eq!(
            table.unify(TypeTable::unknown(), text()),
            Ok(()),
            "either way round"
        );
        let nothing = TypeTable::nothing();
        assert_eq!(table.unify(nothing, nothing), Ok(()), "nothing is nothing");
        assert_eq!(
            table.unify(nothing, number()),
            Err(Mismatch::Different),
            "a value isn't"
        );
    }

    #[test]
    fn a_variable_takes_the_type_it_meets() {
        let mut table = TypeTable::new();
        let var = table.var(false);
        assert!(table.is_var(var), "not known yet");
        assert!(!table.is_var(text()), "text is known");
        assert_eq!(table.unify(var, text()), Ok(()), "binds");
        assert!(table.is(var, ValueType::Text), "now text");
        assert_eq!(
            table.unify(number(), var),
            Err(Mismatch::Different),
            "and stays text"
        );
        let unknown = table.var(false);
        assert_eq!(
            table.unify(unknown, TypeTable::unknown()),
            Ok(()),
            "binds to unknown"
        );
        assert!(table.is_unknown(unknown), "now unknown");
    }

    // ADR 0005: `na` is a number or a colour.
    #[test]
    fn na_is_a_number_or_a_colour() {
        let mut table = TypeTable::new();
        let na = table.var(true);
        assert_eq!(
            table.unify(na, text()),
            Err(Mismatch::Different),
            "not text"
        );
        assert_eq!(
            table.unify(na, TypeTable::value(ValueType::Color)),
            Ok(()),
            "a colour"
        );
        let merged = table.var(true);
        let plain = table.var(false);
        assert_eq!(table.unify(plain, merged), Ok(()), "merges");
        assert_eq!(
            table.unify(plain, text()),
            Err(Mismatch::Different),
            "keeps `na`"
        );
        assert_eq!(table.unify(plain, number()), Ok(()), "a number");
    }

    #[test]
    fn lists_and_records_unify_part_by_part() {
        let mut table = TypeTable::new();
        let item = table.var(false);
        let list = table.list(item);
        let numbers = table.list(number());
        assert_eq!(table.unify(list, numbers), Ok(()), "lists");
        assert!(table.is(item, NUMBER), "the item is a number");
        assert_eq!(
            table.unify(list, number()),
            Err(Mismatch::Different),
            "a list isn't one"
        );
        let field = table.var(false);
        let a = record(&mut table, &[("price", field), ("bar", number())]);
        let b = record(&mut table, &[("bar", number()), ("price", text())]);
        assert_eq!(table.unify(a, b), Ok(()), "in any order");
        assert!(table.is(field, ValueType::Text), "the field is text");
        let other = record(&mut table, &[("bar", number()), ("cost", text())]);
        assert_eq!(
            table.unify(a, other),
            Err(Mismatch::Different),
            "other names"
        );
        let fewer = record(&mut table, &[("bar", number())]);
        assert_eq!(
            table.unify(a, fewer),
            Err(Mismatch::Different),
            "fewer fields"
        );
        let price = table.field(a, "price").unwrap();
        assert!(table.is(price, ValueType::Text), "a field");
        assert_eq!(table.field(a, "cost"), None, "no such field");
        assert_eq!(table.field(number(), "price"), None, "not a record");
    }

    // A type can't hold itself: a list of itself would be infinitely deep.
    #[test]
    fn a_type_that_holds_itself() {
        let mut table = TypeTable::new();
        let var = table.var(false);
        let list = table.list(var);
        assert_eq!(
            table.unify(var, list),
            Err(Mismatch::TooLarge),
            "a list of itself"
        );
    }

    // A walk over a type stops past `MAX_DEPTH` levels, so a crafted type can't make it deep.
    #[test]
    fn walks_stop_past_the_depth() {
        let mut table = TypeTable::new();
        let mut nested =
            |levels: usize, inside: Type| (0..levels).fold(inside, |inner, _| table.list(inner));
        let numbers = nested(MAX_DEPTH, number());
        let texts = nested(MAX_DEPTH, text());
        let deeper_numbers = nested(MAX_DEPTH + 1, number());
        let deeper_texts = nested(MAX_DEPTH + 1, text());
        assert_eq!(
            table.unify(numbers, texts),
            Err(Mismatch::Different),
            "at the depth"
        );
        assert_eq!(
            table.unify(deeper_numbers, deeper_texts),
            Err(Mismatch::TooLarge),
            "past it"
        );
        let var = table.var(false);
        assert_eq!(table.unify(var, numbers), Ok(()), "looks through it");
        let other = table.var(false);
        assert_eq!(
            table.unify(other, deeper_numbers),
            Err(Mismatch::TooLarge),
            "but not past it"
        );
    }

    // A chain of variables merged one after the other stays a few links long.
    #[test]
    fn merged_variables_stay_close_to_their_slot() {
        let mut table = TypeTable::new();
        let vars: Vec<Type> = (0..1_024).map(|_| table.var(false)).collect();
        for pair in vars.windows(2) {
            assert_eq!(table.unify(pair[0], pair[1]), Ok(()), "merges");
        }
        let longest = vars.iter().map(|var| links(&table, *var)).max().unwrap();
        assert!(longest <= 10, "at most log2 links, found {longest}");
        assert_eq!(table.unify(vars[0], number()), Ok(()), "binds them all");
        assert!(vars.iter().all(|var| table.is(*var, NUMBER)), "all numbers");
    }

    // A field read from a variable is checked when the variable is bound.
    #[test]
    fn fields_read_before_the_type_is_known() {
        let mut table = TypeTable::new();
        let var = table.var(false);
        let result = table.var(false);
        let span = Span::new(3, 6);
        let pending = PendingField {
            name: String::from("bar"),
            result,
            span,
        };
        table.expect_field(var, pending.clone());
        table.expect_field(var, pending.clone());
        assert_eq!(
            table.describe(var).to_string(),
            "a record with `bar`",
            "what it read, once"
        );
        let other = table.var(false);
        assert_eq!(table.unify(other, var), Ok(()), "merged, the field moves");
        let found = record(&mut table, &[("bar", number())]);
        assert_eq!(table.unify(found, other), Ok(()), "bound");
        assert!(table.is(result, NUMBER), "the field's type");
        let missing = table.var(false);
        let missing_result = table.var(false);
        table.expect_field(
            missing,
            PendingField {
                result: missing_result,
                ..pending
            },
        );
        let without = record(&mut table, &[("top", number())]);
        assert_eq!(table.unify(missing, without), Ok(()), "bound");
        assert_eq!(table.missing_fields.len(), 1, "one field missing");
        assert_eq!(table.missing_fields[0].0, span, "where it was read");
        assert!(table.is_unknown(missing_result), "an unknown field");
    }

    // A failed unification puts back every slot it bound and every field it found missing, so
    // the types an error names are the ones the script wrote, and no half-bound type gives a
    // second error.
    #[test]
    fn a_failed_unification_changes_nothing() {
        let mut table = TypeTable::new();
        let na = table.var(true);
        let pending = table.var(false);
        let bar = table.var(false);
        table.expect_field(
            pending,
            PendingField {
                name: String::from("bar"),
                result: bar,
                span: Span::new(1, 4),
            },
        );
        let color = TypeTable::value(ValueType::Color);
        let a = record(&mut table, &[("a", na), ("b", pending), ("c", number())]);
        let top = record(&mut table, &[("top", number())]);
        let b = record(&mut table, &[("a", color), ("b", top), ("c", text())]);
        assert_eq!(table.unify(a, b), Err(Mismatch::Different), "`c` differs");
        assert!(table.is_var(na), "`a` is `na` again");
        assert!(table.is_var(pending), "`b` isn't known again");
        assert!(table.missing_fields.is_empty(), "nor is its field missing");
        assert_eq!(
            table.describe(a).to_string(),
            "a record with `a`, `b` and `c`",
            "the record as it was"
        );
        assert_eq!(table.unify(na, color), Ok(()), "a later unification binds");
        assert!(table.is(na, ValueType::Color), "and keeps what it bound");
    }

    // ADR 0005: `na` is a number or a colour, so a value whose fields are read can't be `na`.
    #[test]
    fn na_has_no_fields() {
        let mut table = TypeTable::new();
        let read = table.var(false);
        let price = table.var(false);
        table.expect_field(
            read,
            PendingField {
                name: String::from("price"),
                result: price,
                span: Span::new(1, 6),
            },
        );
        let na = table.var(true);
        assert_eq!(table.unify(read, na), Err(Mismatch::Different), "merged");
        assert_eq!(
            table.unify(na, read),
            Err(Mismatch::Different),
            "either way"
        );
        let plain = table.var(false);
        assert_eq!(table.unify(plain, na), Ok(()), "`na` with no fields merges");
    }

    // ADR 0014: a record has at most 64 fields, counting those of the records inside it.
    #[test]
    fn fields_are_counted() {
        let mut table = TypeTable::new();
        let names: Vec<String> = (0..MAX_FIELDS).map(|n| alloc::format!("f{n}")).collect();
        let fields: Vec<(&str, Type)> =
            names.iter().map(|name| (name.as_str(), number())).collect();
        let full = record(&mut table, &fields);
        assert_eq!(table.field_count(full), Some(MAX_FIELDS), "64");
        let inner = record(&mut table, &[("a", number())]);
        let over = record(&mut table, &[("in", inner), ("b", number())]);
        assert_eq!(
            table.field_count(over),
            Some(3),
            "counting the inner record's"
        );
        let too_many = record(&mut table, &[("full", full)]);
        assert_eq!(table.field_count(too_many), None, "65");
        assert_eq!(table.field_count(number()), Some(0), "a number has none");
    }

    #[test]
    fn types_are_described() {
        let mut table = TypeTable::new();
        let na = table.var(true);
        let var = table.var(false);
        let unknown_items = table.list(var);
        let na_items = table.list(na);
        let inner = record(&mut table, &[("deep", number())]);
        let outer = record(&mut table, &[("in", inner)]);
        let cases = [
            (number(), "a number"),
            (na, "`na`"),
            (var, "a value"),
            (unknown_items, "a list"),
            (na_items, "a list of numbers"),
            (outer, "a record with `in`"),
            (TypeTable::nothing(), "no value"),
            (TypeTable::unknown(), "a value"),
        ];
        for (ty, name) in cases {
            assert_eq!(table.describe(ty).to_string(), name, "{ty:?}");
        }
        let fields = [Field {
            name: String::from("in"),
            ty: inner,
        }];
        assert_eq!(
            table.describe_fields(&fields),
            crate::errors::TypeName::Record(Vec::from([(
                String::from("in"),
                table.describe(inner)
            )])),
            "a record's fields with their types"
        );
    }

    // ADR 0005: a variable left from `na` is a number, and any other stays unknown.
    #[test]
    fn settling_what_is_left() {
        let mut table = TypeTable::new();
        let na = table.var(true);
        let var = table.var(false);
        table.settle();
        assert!(table.is(na, NUMBER), "a number");
        assert!(table.is_unknown(var), "unknown");
    }
}
