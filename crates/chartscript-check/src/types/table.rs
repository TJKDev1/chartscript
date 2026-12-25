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
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use alloc::vec::Vec;

use chartscript_syntax::Span;

use super::{Field, Type, TypeKind};
use crate::builtins::{TYPE_KEYWORDS, ValueType};
use crate::errors::TypeName;
use crate::kept::Kept;
use crate::work::{Counted as _, count_steps};

/// The most fields a record may have, counting those of the records inside it (ADR 0014).
pub(crate) const MAX_FIELDS: usize = 64;

/// How deep a walk over a type goes before it gives up: a record inside a record, 64 deep, with a
/// list around it.
const MAX_DEPTH: usize = MAX_FIELDS.saturating_add(2);

/// How many records [`TypeTable::describe`] looks into, one inside the other: a message shows the
/// types of a record's fields, and the names of the fields of a record in one of them.
const DESCRIBED_RECORDS: usize = 2;

/// How many types one unification may visit. Two types a script can have take at most 261: a list,
/// its record and 64 fields to unify, then one more look at each variable bound and two at each
/// field, to see that none holds itself. So only a crafted script reaches it.
const UNIFY_STEPS: usize = 512;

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

/// A field read from a value whose type isn't known yet, and the type its reads give.
#[derive(Clone, Debug)]
pub(super) struct PendingField {
    name: Arc<str>,
    result: Type,
}

/// One read of a field from a value whose type wasn't known yet, to check once every type is.
#[derive(Clone, Debug)]
struct FieldRead {
    of: Type,
    name: Arc<str>,
    span: Span,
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
    /// A type not known yet.
    Var {
        /// Whether it came from `na`, so it can only be a number or a colour.
        na: bool,
        /// The fields read from it, one for each name and at most [`MAX_FIELDS`], because a record
        /// has no more. So saving a variable to undo a change takes little, however often a script
        /// reads a field.
        fields: Vec<PendingField>,
        /// How many variables are merged into it. Merging links the smaller into the larger, so
        /// every chain of links stays short: at most `log2` of the variables.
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
    /// How many fields read from two variables the unification under way has matched.
    matched: usize,
    /// The variables the unification under way has bound to a record or a list.
    bound: Vec<Type>,
    /// Each slot the unification under way changed, with what it held before, so a failed one
    /// can put them back.
    trail: Vec<(Type, Slot)>,
    /// Every read of a field from a variable.
    reads: Vec<FieldRead>,
    /// Every field name, once. A name can be as long as a script, so types share it instead of
    /// copying it, and two names are the same if they're the same `Arc`.
    names: BTreeSet<Arc<str>>,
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
            matched: 0,
            bound: Vec::new(),
            trail: Vec::new(),
            reads: Vec::new(),
            names: BTreeSet::new(),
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
        count_steps(fields.len());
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
    #[cfg_attr(test, track_caller)]
    pub(super) fn slot(&self, ty: Type) -> &Slot {
        self.slots
            .get(self.find(ty).index())
            .unwrap_or(&Slot::Unknown)
    }

    /// What `ty` is, as [`Types::kind`](super::Types::kind) gives it. A type that isn't known yet is
    /// [`TypeKind::Unknown`].
    #[cfg_attr(test, track_caller)]
    pub(super) fn kind(&self, ty: Type) -> TypeKind<'_> {
        match self.slot(ty) {
            Slot::Value(value) => TypeKind::Value(*value),
            Slot::Record(fields) => TypeKind::Record(fields),
            Slot::List(item) => TypeKind::List(*item),
            Slot::Nothing => TypeKind::Nothing,
            Slot::Unknown | Slot::Var { .. } | Slot::Link(_) => TypeKind::Unknown,
        }
    }

    /// The fields of `ty` that are known, sorted by name, with their types: those of a record, or those read from a
    /// value whose type isn't known yet.
    pub(super) fn known_fields(&self, ty: Type) -> Vec<(&str, Type)> {
        let mut found: Vec<(&str, Type)> = match self.slot(ty) {
            Slot::Record(fields) => {
                let own = fields.iter().map(|field| (&*field.name, field.ty));
                own.counted().collect()
            }
            Slot::Var { fields, .. } => {
                let read = fields.iter().map(|field| (&*field.name, field.result));
                read.counted().collect()
            }
            Slot::Value(_) | Slot::List(_) | Slot::Nothing | Slot::Unknown | Slot::Link(_) => {
                Vec::new()
            }
        };
        found.sort_by_key(|(name, _)| *name);
        found
    }

    /// The type `ty` stands for, following links.
    #[cfg_attr(test, track_caller)]
    pub(super) fn find(&self, ty: Type) -> Type {
        let mut found = ty;
        // Each link points at a slot made later or bound later, so this ends; the bound keeps a
        // bug from looping.
        for _ in 0..self.slots.len() {
            count_steps(1);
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
            .binary_search_by(|field| (*field.name).cmp(name))
            .ok()
            .and_then(|index| fields.get(index))
            .map(|field| field.ty)
    }

    /// The field `name` of the record `ty`, as [`field`](Self::field) finds it. The names are shared,
    /// so they're compared by their `Arc`: a call may compare a name as long as the script again.
    fn field_shared(&self, ty: Type, name: &Arc<str>) -> Option<Type> {
        let Slot::Record(fields) = self.slot(ty) else {
            return None;
        };
        fields
            .iter()
            .counted()
            .find(|field| Arc::ptr_eq(&field.name, name))
            .map(|field| field.ty)
    }

    /// `text` as the name of a field, shared with every other field of that name.
    pub(super) fn field_name(&mut self, text: &str) -> Arc<str> {
        if let Some(known) = self.names.get(text) {
            return Arc::clone(known);
        }
        count_steps(text.len());
        let name = Arc::<str>::from(text);
        self.names.insert(Arc::clone(&name));
        name
    }

    /// The type of the field `name` of the variable `var`, read at `span`. Every read of the name
    /// gives the same type, and [`missing_fields`](Self::missing_fields) checks the field is there
    /// once `var` is known. Past [`MAX_FIELDS`] names it's unknown, because no record has them all.
    pub(super) fn expect_field(&mut self, var: Type, name: &str, span: Span) -> Type {
        let shared = self.field_name(name);
        let of = self.find(var);
        self.reads.push(FieldRead {
            of,
            name: Arc::clone(&shared),
            span,
        });
        let Slot::Var { fields, .. } = self.slot(of) else {
            return UNKNOWN;
        };
        if let Some(known) = pending(fields, &shared) {
            return known;
        }
        if fields.len() >= MAX_FIELDS {
            return UNKNOWN;
        }
        let result = self.var(false);
        if let Some(Slot::Var { fields: added, .. }) = self.slots.get_mut(of.index()) {
            added.push(PendingField {
                name: shared,
                result,
            });
        }
        result
    }

    /// Each read of a field from a value that turned out to be a type without it: where, the name
    /// and the type.
    pub(super) fn missing_fields(&self) -> impl Iterator<Item = (Span, &str, Type)> {
        self.reads
            .iter()
            .counted()
            .filter(|read| match self.slot(read.of) {
                Slot::Record(_) => self.field_shared(read.of, &read.name).is_none(),
                Slot::Value(_) | Slot::List(_) | Slot::Nothing => true,
                Slot::Unknown | Slot::Var { .. } | Slot::Link(_) => false,
            })
            .map(|read| (read.span, &*read.name, read.of))
    }

    /// Makes `a` and `b` one type, binding the variables in them. If they can't be, every slot is
    /// put back as it was.
    pub(super) fn unify(&mut self, a: Type, b: Type) -> Result<(), Mismatch> {
        self.steps = UNIFY_STEPS;
        self.matched = 0;
        self.bound.clear();
        self.trail.clear();
        let unified = self.unify_at(a, b, 0).and_then(|()| self.check_bound());
        if unified.is_err() {
            while let Some((ty, slot)) = self.trail.pop() {
                if let Some(changed) = self.slots.get_mut(ty.index()) {
                    *changed = slot;
                }
            }
        }
        self.trail.clear();
        unified
    }

    fn unify_at(&mut self, first: Type, second: Type, depth: usize) -> Result<(), Mismatch> {
        // Two equal types count too, so a step is a fixed amount of work.
        self.steps = self.steps.checked_sub(1).ok_or(Mismatch::TooLarge)?;
        let (a, b) = (self.find(first), self.find(second));
        if a == b {
            return Ok(());
        }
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
            Slot::Var { .. } => return self.merge(var, to, depth),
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
        if matches!(self.slot(to), Slot::Record(_) | Slot::List(_)) {
            self.bound.push(var);
        }
        for field in self.unlink(var, to) {
            self.check_pending(to, &field, depth)?;
        }
        Ok(())
    }

    /// Merges two variables, linking the one with fewer merged into it to the other. A field read
    /// from both has one type.
    fn merge(&mut self, a: Type, b: Type, depth: usize) -> Result<(), Mismatch> {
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
            *into_size = into_size.saturating_add(size);
            // `na` is a number or a colour, and neither has fields.
            if *into_na && !(into_fields.is_empty() && fields.is_empty()) {
                return Err(Mismatch::Different);
            }
        }
        fields
            .into_iter()
            .try_for_each(|field| self.add_pending(into, field, depth))
    }

    /// Adds `field`, read from a variable now merged into `var`, to `var`'s own. The merge may have
    /// made `var` a known type by now, if the variables are fields of each other.
    fn add_pending(
        &mut self,
        var: Type,
        field: PendingField,
        depth: usize,
    ) -> Result<(), Mismatch> {
        let of = self.find(var);
        let Slot::Var { fields, .. } = self.slot(of) else {
            return self.check_pending(of, &field, depth);
        };
        let inner = depth.saturating_add(1);
        if let Some(known) = pending(fields, &field.name) {
            // Both are records in the end, with every field either has, so past 64 no record is
            // both. Stopping there keeps a merge that fails on every line of a script cheap.
            self.matched = self.matched.saturating_add(1);
            if self.matched > MAX_FIELDS {
                return Err(Mismatch::TooLarge);
            }
            return self.unify_at(known, field.result, inner);
        }
        if fields.len() >= MAX_FIELDS {
            return Err(Mismatch::TooLarge);
        }
        if let Some(Slot::Var { fields: added, .. }) = self.slots.get_mut(of.index()) {
            added.push(field);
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
            if let Slot::Var { fields, .. } = slot {
                count_steps(fields.len());
            }
            self.trail.push((ty, slot.clone()));
        }
    }

    /// Checks a field read from a variable now bound to `ty`.
    fn check_pending(
        &mut self,
        ty: Type,
        field: &PendingField,
        depth: usize,
    ) -> Result<(), Mismatch> {
        if self.is_unknown(ty) {
            return Ok(());
        }
        if let Some(found) = self.field_shared(ty, &field.name) {
            return self.unify_at(found, field.result, depth.saturating_add(1));
        }
        self.unify_at(field.result, UNKNOWN, depth.saturating_add(1))
    }

    /// Checks that no variable just bound holds itself, and that none is too deep. It's done once
    /// everything is bound, and only if all of it fits, so a type that doesn't fit costs no walk
    /// for each of its fields.
    fn check_bound(&mut self) -> Result<(), Mismatch> {
        let mut heights = BTreeMap::new();
        for var in core::mem::take(&mut self.bound) {
            self.height(var, 0, &mut heights)?;
        }
        Ok(())
    }

    /// How many levels are inside the type `ty`, which is itself `depth` levels deep. `heights` has
    /// those worked out already. A type that holds itself goes on past [`MAX_DEPTH`], which is an
    /// error.
    fn height(
        &mut self,
        ty: Type,
        depth: usize,
        heights: &mut BTreeMap<Type, usize>,
    ) -> Result<usize, Mismatch> {
        self.steps = self.steps.checked_sub(1).ok_or(Mismatch::TooLarge)?;
        let found = self.find(ty);
        if let Some(known) = heights.get(&found).copied() {
            let deepest = depth.saturating_add(known);
            return (deepest <= MAX_DEPTH)
                .then_some(known)
                .ok_or(Mismatch::TooLarge);
        }
        if depth > MAX_DEPTH {
            return Err(Mismatch::TooLarge);
        }
        let inner: Vec<Type> = match self.slot(found) {
            Slot::List(item) => Vec::from([*item]),
            Slot::Record(fields) => fields.iter().map(|field| field.ty).collect(),
            Slot::Value(_) | Slot::Nothing | Slot::Unknown | Slot::Var { .. } | Slot::Link(_) => {
                Vec::new()
            }
        };
        let mut height = 0_usize;
        for part in inner {
            let below = self.height(part, depth.saturating_add(1), heights)?;
            height = height.max(below.saturating_add(1));
        }
        heights.insert(found, height);
        Ok(height)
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

    /// The name of `ty` for an error, which has to be a kept one.
    pub(super) fn describe(&self, ty: Type, _kept: &Kept) -> TypeName {
        self.describe_in(ty, 0)
    }

    /// The name of `ty` inside `records` records of the type an error names. A record past
    /// [`DESCRIBED_RECORDS`] isn't shown, so the walk ends after at most 64 fields and the 64 of
    /// each.
    fn describe_in(&self, ty: Type, records: usize) -> TypeName {
        let record = |fields: Vec<(Arc<str>, Type)>| {
            if records >= DESCRIBED_RECORDS {
                return TypeName::Unknown;
            }
            let inner = records.saturating_add(1);
            let named = fields
                .into_iter()
                .map(|(name, field)| (name, self.describe_in(field, inner)));
            TypeName::Record(named.collect())
        };
        match self.slot(ty) {
            Slot::Value(value) => TypeName::Value(*value),
            Slot::Record(fields) => record(
                fields
                    .iter()
                    .map(|field| (Arc::clone(&field.name), field.ty))
                    .collect(),
            ),
            // A list in a list is an error, so there's no more to look into than one's items.
            Slot::List(item) => TypeName::List(match self.slot(*item) {
                Slot::Unknown | Slot::Nothing | Slot::List(_) | Slot::Link(_) => None,
                Slot::Var { na, fields, .. } if !na && fields.is_empty() => None,
                Slot::Value(_) | Slot::Record(_) | Slot::Var { .. } => {
                    Some(Box::new(self.describe_in(*item, records)))
                }
            }),
            Slot::Nothing => TypeName::Nothing,
            Slot::Var { na: true, .. } => TypeName::Na,
            // Fields read from it say it's a record with at least those.
            Slot::Var {
                na: false, fields, ..
            } if !fields.is_empty() => {
                let mut read: Vec<(Arc<str>, Type)> = fields
                    .iter()
                    .map(|field| (Arc::clone(&field.name), field.result))
                    .collect();
                read.sort_by(|a, b| a.0.cmp(&b.0));
                record(read)
            }
            Slot::Var { na: false, .. } | Slot::Unknown | Slot::Link(_) => TypeName::Unknown,
        }
    }

    /// Settles every type that nothing in the script says: a record of the fields read from it, or a number if none is
    /// (LANGUAGE.md §5). Gives the place of the first read from such a record that is too large, as one that would
    /// hold itself is. Each that's too large is unknown from then on, so what uses it or holds it gets no second error.
    pub(super) fn settle(&mut self) -> Option<Span> {
        let open: Vec<usize> = (0..self.reads.len())
            .counted()
            .filter(|index| {
                let read = self.reads.get(*index);
                read.is_some_and(|found| matches!(self.slot(found.of), Slot::Var { .. }))
            })
            .collect();
        for slot in self.slots.iter_mut().counted() {
            if let Slot::Var { fields, .. } = slot {
                *slot = settled(fields);
            }
        }
        let mut looked_at = BTreeSet::new();
        let mut first = None;
        for index in open.into_iter().counted() {
            let Some(read) = self.reads.get(index) else {
                continue;
            };
            let record = self.find(read.of);
            // Past 64 names, a read isn't among the fields.
            let fits = self.field_shared(record, &read.name).is_some()
                && (!looked_at.insert(record) || self.field_count(record).is_some());
            if !fits {
                first = first.or(Some(read.span));
                if let Some(slot) = self.slots.get_mut(record.index()) {
                    *slot = Slot::Unknown;
                }
            }
        }
        first
    }
}

/// What a variable is when nothing but the reads of `fields` says it.
fn settled(fields: &[PendingField]) -> Slot {
    if fields.is_empty() {
        return Slot::Link(TypeTable::value(ValueType::Number));
    }
    let mut sorted: Vec<Field> = fields
        .iter()
        .counted()
        .map(|field| Field {
            name: Arc::clone(&field.name),
            ty: field.result,
        })
        .collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    Slot::Record(sorted)
}

impl Type {
    fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// The types of the fields `a` and `b` share, side by side, if they have the same names. Names are
/// compared by their `Arc` (see [`TypeTable::names`]).
fn same_fields(a: &[Field], b: &[Field]) -> Option<Vec<(Type, Type)>> {
    if a.len() != b.len() {
        return None;
    }
    a.iter()
        .zip(b)
        .counted()
        .map(|(x, y)| Arc::ptr_eq(&x.name, &y.name).then_some((x.ty, y.ty)))
        .collect()
}

/// The type of the field `name` in `fields`, the ones read from a variable.
fn pending(fields: &[PendingField], name: &Arc<str>) -> Option<Type> {
    fields
        .iter()
        .counted()
        .find(|field| Arc::ptr_eq(&field.name, name))
        .map(|field| field.result)
}

#[cfg(test)]
mod tests {
    use alloc::boxed::Box;
    use alloc::string::{String, ToString};
    use alloc::sync::Arc;
    use alloc::vec::Vec;

    use chartscript_syntax::Span;

    use super::{MAX_DEPTH, MAX_FIELDS, Mismatch, Slot, TypeTable};
    use crate::builtins::ValueType;
    use crate::errors::TypeName;
    use crate::kept::Kept;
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
                name: table.field_name(name),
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

    // Nor can it through a field read before its type was known, or through two variables bound at
    // once.
    #[test]
    fn types_that_hold_each_other() {
        let mut table = TypeTable::new();
        let value = table.var(false);
        let next = table.expect_field(value, "next", Span::new(1, 5));
        let around = table.list(value);
        let node = record(&mut table, &[("next", around)]);
        assert_eq!(
            table.unify(value, node),
            Err(Mismatch::TooLarge),
            "`value.next` is a list of `value`"
        );
        assert!(table.is_var(value) && table.is_var(next), "both as before");

        let (a, b) = (table.var(false), table.var(false));
        let list_of_a = table.list(a);
        let list_of_b = table.list(b);
        let crossed = record(&mut table, &[("x", a), ("y", b)]);
        let holders = record(&mut table, &[("x", list_of_b), ("y", list_of_a)]);
        assert_eq!(
            table.unify(crossed, holders),
            Err(Mismatch::TooLarge),
            "each holds the other"
        );
        let shared = table.list(number());
        let both = record(&mut table, &[("x", shared), ("y", shared)]);
        assert_eq!(table.unify(crossed, both), Ok(()), "one type in two fields");
    }

    // ADR 0014: two variables with more fields in common than a record has aren't the same record,
    // and finding that out stops there.
    #[test]
    fn merging_stops_past_64_common_fields() {
        let read = |table: &mut TypeTable, count: usize| {
            let var = table.var(false);
            let inner = table.expect_field(var, "in", Span::new(0, 1));
            for n in 1..count {
                table.expect_field(inner, &alloc::format!("f{n}"), Span::new(0, 1));
            }
            var
        };
        let mut table = TypeTable::new();
        let (a, b) = (read(&mut table, MAX_FIELDS), read(&mut table, MAX_FIELDS));
        assert_eq!(table.unify(a, b), Ok(()), "64, nested ones included");
        let (c, d) = (
            read(&mut table, MAX_FIELDS + 1),
            read(&mut table, MAX_FIELDS + 1),
        );
        assert_eq!(table.unify(c, d), Err(Mismatch::TooLarge), "65");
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
        let result = table.expect_field(var, "bar", Span::new(3, 6));
        let again = table.expect_field(var, "bar", Span::new(13, 16));
        assert_eq!(result, again, "one type for every read");
        assert_eq!(
            table.describe(var, &Kept::in_a_test()).to_string(),
            "a record with `bar`",
            "what it read, once"
        );
        let other = table.var(false);
        assert_eq!(table.unify(other, var), Ok(()), "merged, the field moves");
        let found = record(&mut table, &[("bar", number())]);
        assert_eq!(table.unify(found, other), Ok(()), "bound");
        assert!(table.is(result, NUMBER), "the field's type");
        assert_eq!(table.missing_fields().count(), 0, "it has the field");
        let missing = table.var(false);
        let missing_result = table.expect_field(missing, "bar", Span::new(23, 26));
        table.expect_field(missing, "bar", Span::new(33, 36));
        assert_eq!(table.missing_fields().count(), 0, "not known yet");
        let without = record(&mut table, &[("top", number())]);
        assert_eq!(table.unify(missing, without), Ok(()), "bound");
        let places: Vec<u32> = table.missing_fields().map(|(at, _, _)| at.start).collect();
        assert_eq!(places, [23, 33], "each read of the missing field");
        assert!(table.is_unknown(missing_result), "an unknown field");
        let text_read = table.var(false);
        table.expect_field(text_read, "bar", Span::new(43, 46));
        assert_eq!(table.unify(text_read, text()), Ok(()), "text");
        assert_eq!(table.missing_fields().count(), 3, "which has no fields");
    }

    // A field read from two variables has one type once they're merged.
    #[test]
    fn merged_variables_share_their_fields() {
        let mut table = TypeTable::new();
        let (a, b) = (table.var(false), table.var(false));
        let in_a = table.expect_field(a, "bar", Span::new(1, 4));
        let in_b = table.expect_field(b, "bar", Span::new(5, 8));
        let only_a = table.expect_field(a, "top", Span::new(9, 12));
        assert_eq!(table.unify(a, b), Ok(()), "merged");
        assert_eq!(table.unify(in_a, number()), Ok(()), "a number in one");
        assert!(table.is(in_b, NUMBER), "is one in the other");
        let whole = record(&mut table, &[("bar", number()), ("top", text())]);
        assert_eq!(table.unify(b, whole), Ok(()), "bound");
        assert!(table.is(only_a, ValueType::Text), "every field moved");

        let (c, d) = (table.var(false), table.var(false));
        let in_c = table.expect_field(c, "bar", Span::new(1, 4));
        let in_d = table.expect_field(d, "bar", Span::new(5, 8));
        assert_eq!(table.unify(in_c, number()), Ok(()), "a number");
        assert_eq!(table.unify(in_d, text()), Ok(()), "and text");
        assert_eq!(table.unify(c, d), Err(Mismatch::Different), "can't merge");
        assert!(table.is_var(c) && table.is_var(d), "so neither changed");
        assert_ne!(table.find(c), table.find(d), "nor were they linked");
    }

    // ADR 0014: a record has at most 64 fields, so a variable keeps no more however many names a
    // script reads from it, and two with more between them can't be one record.
    #[test]
    fn a_variable_keeps_64_fields() {
        let kept = |table: &TypeTable, var: Type| {
            let Slot::Var { fields, .. } = table.slot(var) else {
                panic!("a variable, not {:?}", table.slot(var));
            };
            fields.len()
        };
        let mut table = TypeTable::new();
        let (a, b) = (table.var(false), table.var(false));
        for n in 0..MAX_FIELDS {
            let read = table.expect_field(a, &alloc::format!("a{n}"), Span::new(0, 1));
            assert!(table.is_var(read), "field {n}");
        }
        assert_eq!(kept(&table, a), MAX_FIELDS, "64");
        let past = table.expect_field(a, "past", Span::new(0, 1));
        assert!(table.is_unknown(past), "the 65th");
        let first = table.expect_field(a, "a0", Span::new(0, 1));
        assert!(table.is_var(first), "one it has");
        let shared = table.expect_field(b, "a0", Span::new(0, 1));
        assert_eq!(table.unify(b, a), Ok(()), "64 between them");
        assert_eq!(table.find(shared), table.find(first), "one field");
        let c = table.var(false);
        table.expect_field(c, "more", Span::new(0, 1));
        assert_eq!(table.unify(c, a), Err(Mismatch::TooLarge), "65");
        assert_eq!(kept(&table, a), MAX_FIELDS, "still 64");
        assert_eq!(kept(&table, c), 1, "and one");
    }

    // A failed unification puts back every slot it bound, so no field counts as missing, the types
    // an error names are the ones the script wrote, and no half-bound type gives a
    // second error.
    #[test]
    fn a_failed_unification_changes_nothing() {
        let mut table = TypeTable::new();
        let na = table.var(true);
        let pending = table.var(false);
        table.expect_field(pending, "bar", Span::new(1, 4));
        let color = TypeTable::value(ValueType::Color);
        let a = record(&mut table, &[("a", na), ("b", pending), ("c", number())]);
        let top = record(&mut table, &[("top", number())]);
        let b = record(&mut table, &[("a", color), ("b", top), ("c", text())]);
        assert_eq!(table.unify(a, b), Err(Mismatch::Different), "`c` differs");
        assert!(table.is_var(na), "`a` is `na` again");
        assert!(table.is_var(pending), "`b` isn't known again");
        assert!(
            table.missing_fields().next().is_none(),
            "nor is its field missing"
        );
        assert_eq!(
            table.describe(a, &Kept::in_a_test()).to_string(),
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
        table.expect_field(read, "price", Span::new(1, 6));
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
            assert_eq!(
                table.describe(ty, &Kept::in_a_test()).to_string(),
                name,
                "{ty:?}"
            );
        }
    }

    // A message shows a record's fields with their types, and the names in a record inside it, so a
    // description goes no further, through a list's items too.
    #[test]
    fn descriptions_stop_two_records_in() {
        let mut table = TypeTable::new();
        let third = record(&mut table, &[("c", number())]);
        let second = record(&mut table, &[("b", third)]);
        let items = table.list(second);
        let first = record(&mut table, &[("a", second), ("items", items)]);
        let named = |fields: &[(&str, TypeName)]| {
            let owned = fields
                .iter()
                .map(|(name, ty)| (Arc::from(*name), ty.clone()));
            TypeName::Record(owned.collect())
        };
        let inner = named(&[("b", TypeName::Unknown)]);
        assert_eq!(
            table.describe(first, &Kept::in_a_test()),
            named(&[
                ("a", inner.clone()),
                ("items", TypeName::List(Some(Box::new(inner))))
            ])
        );
    }

    // LANGUAGE.md §5: what nothing says the type of is a number, or a record of the fields read from it.
    #[test]
    fn settling_what_is_left() {
        let mut table = TypeTable::new();
        let na = table.var(true);
        let var = table.var(false);
        let read = table.var(false);
        let (b, a) = (
            table.expect_field(read, "b", Span::new(0, 1)),
            table.expect_field(read, "a", Span::new(1, 2)),
        );
        let inner = table.expect_field(a, "c", Span::new(2, 3));
        let wrong = TypeTable::unknown();
        assert_eq!(table.settle(), None, "nothing too large");
        for (ty, what) in [
            (na, "`na`"),
            (var, "a value"),
            (b, "a field"),
            (inner, "a field in one"),
        ] {
            assert!(table.is(ty, NUMBER), "{what} is a number");
        }
        assert_eq!(table.known_fields(read), [("a", a), ("b", b)], "sorted");
        assert_eq!(table.known_fields(a), [("c", inner)], "the record inside");
        assert!(table.is_unknown(wrong), "what has an error stays unknown");
    }
}
