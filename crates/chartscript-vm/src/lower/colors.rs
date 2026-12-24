//! Which assignments of a colour reach each read of its name (ADR 0027, "Which colours count").
//!
//! The walk goes through a body once, in source order. It keeps the *version* of each name that holds
//! colours and that a statement assigns: the places with what it can hold at this point of the code. An
//! assignment gives a new version. Where the branches of an `if` meet, a name that they left with
//! different versions gets one with the colours of all of them. A name that a loop assigns gets one
//! before the first pass, which each pass adds to. So each step is about one assignment, and a copy of the
//! body has no more of them than it pays for.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::mem;

use chartscript_check::builtins::ValueType;
use chartscript_check::{Checked, DeclarationId, Resolution, Type, TypeKind, Types};
use chartscript_syntax::ast::{AssignStmt, AstNode, Expr};
use chartscript_syntax::{NodeId, Span, SyntaxKind, SyntaxNode};

use super::Lowerer;
use crate::ir::{Address, ColorStep, Op};
use crate::registers::{Registers, Size, Word};

/// The colours of names, for the whole walk.
#[derive(Debug)]
pub(super) struct NameColors {
    /// The version each name in scope has at this point of its body, an index of
    /// [`BodyColors::versions`], by the name's number.
    current: Vec<Option<usize>>,
    /// The names that need a version of their own before the first pass of a loop.
    by_loop: BTreeMap<NodeId, Vec<DeclarationId>>,
    /// The last branch whose end found each name changed, by the name's number, and how many
    /// branches there were.
    found_in: Vec<usize>,
    branches: usize,
}

/// The colours of names in the body being written.
#[derive(Debug, Default)]
pub(super) struct BodyColors {
    versions: Vec<Version>,
    /// Each name that got another version, with the one it had, in the order that happened. A name that
    /// was just declared had none.
    changes: Vec<(DeclarationId, Option<usize>)>,
    /// Whether the walk has just written a `return`, which ends the branch or the loop it's in.
    has_returned: bool,
    /// Where what the body returns is noted, if that can hold a colour.
    result: Option<Version>,
    /// The names whose value at the end of a run lasts, and where that's noted.
    lasting: BTreeMap<DeclarationId, Lasting>,
    /// The lasting names that changed since the last `return`.
    unnoted: Vec<DeclarationId>,
}

/// Places for the colours of one value: one for each of its words.
#[derive(Clone, Copy, Debug)]
struct Version {
    place: u32,
    count: u32,
    /// Another version whose colours are all in this one.
    holds: Option<usize>,
    /// Whether what it holds now is noted as a value at the end of a run.
    is_noted: bool,
}

/// A name whose value at the end of a run lasts: a `state`, or a `let` whose history something reads.
#[derive(Clone, Copy, Debug)]
struct Lasting {
    end: Version,
    variable: Registers<Address>,
}

/// How the branches of an `if` that reach its end leave the names.
#[derive(Debug, Default)]
pub(super) struct Branches {
    reaching: usize,
    /// Each name a branch changed, with its version at the end of that branch.
    changed: Vec<(DeclarationId, usize)>,
}

impl NameColors {
    pub(super) fn new(checked: &Checked<'_>, unrolled: &[NodeId]) -> Self {
        let names = checked.names().declarations().len();
        Self {
            current: vec_of(None, names),
            by_loop: names_by_loop(checked, unrolled),
            found_in: vec_of(0, names),
            branches: 0,
        }
    }

    fn of(&self, id: DeclarationId) -> Option<usize> {
        self.current.get(index_of(id)).copied().flatten()
    }

    fn set(&mut self, id: DeclarationId, version: Option<usize>) {
        if let Some(current) = self.current.get_mut(index_of(id)) {
            *current = version;
        }
    }
}

impl Lowerer<'_> {
    /// Starts the version of the name `id`, which was just declared with its value at `variable`, if
    /// it holds colours and a statement assigns it. Any other name keeps the colours it has, which the
    /// expander finds at its registers.
    pub(super) fn declare_colors(
        &mut self,
        id: DeclarationId,
        ty: Type,
        variable: Registers<Address>,
        at: Span,
    ) -> super::Lowered<()> {
        if !self.assigned.contains(&id) || !holds_color(self.checked.types(), ty) {
            return Ok(());
        }
        let count = self.size_of(ty, at)?.words;
        let version = self.new_version(count);
        self.note_colors(version, variable.word, at);
        self.body.colors.changes.push((id, None));
        self.names_colors.set(id, Some(version));
        let is_state = self.body.slots.contains_key(&id);
        if !is_state && self.checked.history().depth_of(id).is_none() {
            return Ok(());
        }
        let end = self.new_places(count);
        let place = end.place;
        self.color_step(
            at,
            if is_state {
                // A `state` starts with what it can have at the end of a run, so those are its places.
                let from = variable.word;
                ColorStep::Note { place, from, count }
            } else {
                ColorStep::Keep { place, count }
            },
        );
        self.body
            .colors
            .lasting
            .insert(id, Lasting { end, variable });
        self.body.colors.unnoted.push(id);
        Ok(())
    }

    /// Says that the registers of the name `id`, read at `at`, hold its version at this point.
    pub(super) fn recall_colors(&mut self, id: DeclarationId, at: Span) {
        let version = self
            .names_colors
            .of(id)
            .and_then(|index| self.version(index));
        let variable = self.body.names.get(&id);
        if let Some((found, registers)) = version.zip(variable) {
            let step = ColorStep::Recall {
                to: registers.word,
                place: found.place,
                count: found.count,
            };
            self.color_step(at, step);
        }
    }

    /// Gives the name `id` a new version, for what an assignment at `at` left in its registers.
    pub(super) fn assign_colors(&mut self, id: DeclarationId, at: Span) {
        let known = self.names_colors.of(id);
        let variable = self.body.names.get(&id).copied();
        let current = known.and_then(|index| self.version(index));
        if let Some((before, registers)) = current.zip(variable) {
            let version = self.new_version(before.count);
            self.note_colors(version, registers.word, at);
            self.change_version(id, version);
        }
    }

    /// Where a branch or a loop's body starts, for [`end_branch`](Self::end_branch) and
    /// [`end_pass`](Self::end_pass).
    pub(super) const fn color_mark(&self) -> usize {
        self.body.colors.changes.len()
    }

    /// Ends the branch that started at `mark`: adds what it leaves to `branches`, unless it ends in a
    /// `return`, and goes back to the versions from before it.
    pub(super) fn end_branch(&mut self, mark: usize, at: Span, branches: &mut Branches) {
        let changed = self.undo_changes(mark, at);
        if !mem::take(&mut self.body.colors.has_returned) {
            branches.reaching = branches.reaching.saturating_add(1);
            branches.changed.extend(changed);
        }
    }

    /// Goes on after an `if` at `at`, where its `branches` meet. One without an `else` has a branch
    /// that changes nothing too. If none of them reaches the end, the names keep the versions they
    /// have.
    pub(super) fn join_branches(&mut self, mut branches: Branches, at: Span) {
        branches.changed.sort_by_key(|(id, _)| *id);
        let mut left = branches.changed.as_slice();
        while let Some((id, _)) = left.first().copied() {
            let ends = left.partition_point(|(other, _)| *other == id);
            let (of_name, after) = left.split_at_checked(ends).unwrap_or_default();
            left = after;
            let before = self
                .names_colors
                .of(id)
                .filter(|_| ends < branches.reaching);
            let versions = before
                .into_iter()
                .chain(of_name.iter().map(|(_, version)| *version))
                .collect();
            if let Some(joined) = self.join_versions(versions, at) {
                self.change_version(id, joined);
            }
        }
    }

    /// A version with the colours of all `versions`, the first of which can be the one from before an
    /// `if`.
    fn join_versions(&mut self, mut versions: Vec<usize>, at: Span) -> Option<usize> {
        let first = versions.first().copied();
        // One that already holds another needs no version to hold both. So an `if` in an `if` adds
        // one version for a name, and not one for each level.
        let held: BTreeSet<usize> = versions
            .iter()
            .filter_map(|index| self.version(*index)?.holds)
            .collect();
        versions.sort_unstable();
        versions.dedup();
        versions.retain(|index| !held.contains(index));
        let (start, others) = versions.split_first()?;
        if others.is_empty() {
            return Some(*start);
        }
        let from = self.version(*start)?;
        let joined = self.new_version(from.count);
        let place = self.version(joined)?.place;
        let copy = ColorStep::Copy {
            place,
            from: from.place,
            count: from.count,
        };
        self.color_step(at, copy);
        for other in others {
            let with = self.version(*other)?.place;
            let join = ColorStep::Join {
                place,
                with,
                count: from.count,
            };
            self.color_step(at, join);
        }
        if let Some(version) = self.body.colors.versions.get_mut(joined) {
            version.holds = first;
        }
        Some(joined)
    }

    /// Gives each name that the loop `node`, at `at`, assigns a version that its passes can change, and
    /// says where its body starts.
    pub(super) fn start_passes(&mut self, node: NodeId, is_unrolled: bool, at: Span) -> usize {
        let names = self.names_colors.by_loop.remove(&node).unwrap_or_default();
        for id in names {
            let current = self.names_colors.of(id);
            let Some(before) = current.and_then(|index| self.version(index)) else {
                continue;
            };
            let version = self.new_version(before.count);
            let Some(Version { place, count, .. }) = self.version(version) else {
                continue;
            };
            let from = before.place;
            self.color_step(at, ColorStep::Copy { place, from, count });
            if !is_unrolled {
                self.color_step(at, ColorStep::Repeat { place, count });
            }
            self.change_version(id, version);
        }
        self.color_mark()
    }

    /// Ends the body of the loop at `at` that started at `mark`: the next pass, and what's after the
    /// loop, start with what this pass left, unless it ended in a `return`.
    pub(super) fn end_pass(&mut self, mark: usize, is_unrolled: bool, at: Span) {
        let changed = self.undo_changes(mark, at);
        if mem::take(&mut self.body.colors.has_returned) {
            return;
        }
        for (id, end) in changed {
            let start = self.names_colors.of(id);
            let places = start
                .and_then(|index| self.version(index))
                .zip(self.version(end));
            let Some((version, left)) = places else {
                continue;
            };
            let (place, count) = (version.place, version.count);
            let step = if is_unrolled {
                let from = left.place;
                ColorStep::Copy { place, from, count }
            } else {
                let end_place = left.place;
                ColorStep::Again {
                    place,
                    end: end_place,
                    count,
                }
            };
            self.color_step(at, step);
            if let Some(found) = start.and_then(|index| self.body.colors.versions.get_mut(index)) {
                found.is_noted = false;
            }
            self.body.colors.unnoted.push(id);
        }
    }

    /// Notes that a `return` at `at` put a value of type `ty` where the body's result goes. The places
    /// for that start empty in each copy of the body.
    pub(super) fn return_colors(&mut self, ty: Type, at: Span) -> super::Lowered<()> {
        if !holds_color(self.checked.types(), ty) {
            return Ok(());
        }
        let count = self.size_of(ty, at)?.words;
        let known = self.body.colors.result;
        let result = known.unwrap_or_else(|| self.new_places(count));
        let (place, from) = (result.place, Word(Address::Result(0)));
        self.body.colors.result = Some(result);
        self.color_step(at, ColorStep::Add { place, from, count });
        Ok(())
    }

    /// Notes the colours of the lasting names at a `return`, or at the end of the body.
    pub(super) fn note_ends(&mut self, at: Span) {
        for id in mem::take(&mut self.body.colors.unnoted) {
            self.note_end(id, at);
        }
    }

    /// Notes the colours that the name `id` has at this point as ones it can have at the end of a run,
    /// if it's a lasting one.
    fn note_end(&mut self, id: DeclarationId, at: Span) {
        let lasting = self.body.colors.lasting.get(&id).copied();
        let current = self.names_colors.of(id);
        let found = current.and_then(|index| self.body.colors.versions.get_mut(index));
        let Some((Lasting { end, .. }, version)) = lasting.zip(found) else {
            return;
        };
        if mem::replace(&mut version.is_noted, true) {
            return;
        }
        let add = ColorStep::Again {
            place: end.place,
            end: version.place,
            count: end.count,
        };
        self.color_step(at, add);
    }

    /// The places of the colours that the name `id` can have at the end of a run, if those aren't the ones
    /// it has where it's read.
    pub(super) fn end_places(&self, id: DeclarationId) -> Option<u32> {
        let lasting = self.body.colors.lasting.get(&id)?;
        Some(lasting.end.place)
    }

    pub(super) const fn note_returned(&mut self) {
        self.body.colors.has_returned = true;
    }

    /// Notes what the code goes on to after its last statement, at `at`.
    pub(super) fn end_colors(&mut self, at: Span) {
        if !mem::take(&mut self.body.colors.has_returned) {
            self.note_ends(at);
        }
    }

    /// Says which colours the result and the lasting names have at the end of a run, before those
    /// names are kept.
    pub(super) fn recall_ends(&mut self, at: Span) {
        let result = self
            .body
            .colors
            .result
            .map(|end| (Word(Address::Result(0)), end));
        let lasting = mem::take(&mut self.body.colors.lasting);
        let names = lasting
            .into_values()
            .map(|name| (name.variable.word, name.end));
        for (to, end) in result.into_iter().chain(names) {
            let step = ColorStep::Recall {
                to,
                place: end.place,
                count: end.count,
            };
            self.color_step(at, step);
        }
    }

    /// Places for the colours that an `if` expression of type `ty` can give, empty.
    pub(super) fn new_choice(&mut self, ty: Type, size: Size, at: Span) -> Option<Choice> {
        if !holds_color(self.checked.types(), ty) {
            return None;
        }
        let count = size.words;
        let place = self.new_places(count).place;
        self.color_step(at, ColorStep::Clear { place, count });
        Some(Choice { place, count })
    }

    /// Adds the colours that a branch left at `result` to `choice`.
    pub(super) fn add_choice(
        &mut self,
        choice: Option<Choice>,
        result: Registers<Address>,
        at: Span,
    ) {
        if let Some(Choice { place, count }) = choice {
            let from = result.word;
            self.color_step(at, ColorStep::Add { place, from, count });
        }
    }

    /// Says that `result` holds any of the colours of `choice`.
    pub(super) fn end_choice(
        &mut self,
        choice: Option<Choice>,
        result: Registers<Address>,
        at: Span,
    ) {
        if let Some(Choice { place, count }) = choice {
            let to = result.word;
            self.color_step(at, ColorStep::Recall { to, place, count });
        }
    }

    fn color_step(&mut self, at: Span, step: ColorStep) {
        self.step(0, at, Op::Colors(step));
    }

    fn note_colors(&mut self, version: usize, from: Word<Address>, at: Span) {
        if let Some(Version { place, count, .. }) = self.version(version) {
            self.color_step(at, ColorStep::Note { place, from, count });
        }
    }

    fn version(&self, index: usize) -> Option<Version> {
        self.body.colors.versions.get(index).copied()
    }

    fn new_version(&mut self, count: u32) -> usize {
        let version = self.new_places(count);
        self.body.colors.versions.push(version);
        self.body.colors.versions.len().saturating_sub(1)
    }

    /// Takes `count` places that nothing else in the body uses.
    const fn new_places(&mut self, count: u32) -> Version {
        let place = self.body.current.color_places;
        self.body.current.color_places = place.saturating_add(count);
        Version {
            place,
            count,
            holds: None,
            is_noted: false,
        }
    }

    fn change_version(&mut self, id: DeclarationId, version: usize) {
        let before = self.names_colors.of(id);
        self.body.colors.changes.push((id, before));
        self.names_colors.set(id, Some(version));
        self.body.colors.unnoted.push(id);
    }

    /// Goes back to the versions at `mark`, and gives each name that had another, with that one. The
    /// names declared since then end here, at `at`, so they have none before it, and their last value is the
    /// one that lasts.
    fn undo_changes(&mut self, mark: usize, at: Span) -> Vec<(DeclarationId, usize)> {
        let changes = self.body.colors.changes.split_off(mark);
        self.names_colors.branches = self.names_colors.branches.saturating_add(1);
        let branch = self.names_colors.branches;
        let mut ends = Vec::new();
        for (id, before) in changes {
            // A name's first change has the version from before the branch.
            let found = self.names_colors.found_in.get_mut(index_of(id));
            if found.is_none_or(|last| mem::replace(last, branch) == branch) {
                continue;
            }
            if before.is_none() {
                self.note_end(id, at);
            } else if let Some(end) = self.names_colors.of(id) {
                ends.push((id, end));
                self.body.colors.unnoted.push(id);
            }
            self.names_colors.set(id, before);
        }
        ends
    }
}

/// Places for what an `if` expression can give.
#[derive(Clone, Copy, Debug)]
pub(super) struct Choice {
    place: u32,
    count: u32,
}

/// Whether a value of type `ty` is a colour, or a record with one in it.
fn holds_color(types: &Types, ty: Type) -> bool {
    match types.kind(ty) {
        TypeKind::Value(value) => value == ValueType::Color,
        TypeKind::Record(fields) => fields.iter().any(|field| holds_color(types, field.ty())),
        TypeKind::List(_) | TypeKind::Nothing | TypeKind::Unknown | _ => false,
    }
}

/// A `for` statement, among those around an assignment.
struct Loop {
    node: NodeId,
    /// The loop it's in, an index of all of them.
    outer: Option<usize>,
    depth: usize,
    is_unrolled: bool,
}

/// Where the names that hold colours are declared and assigned.
#[derive(Default)]
struct Assignments {
    loops: Vec<Loop>,
    /// The loop each name is declared in, if it's in one.
    declared_in: BTreeMap<DeclarationId, usize>,
    /// The loop each assignment is in, by name, in the order of the walk.
    assigned_in: BTreeMap<DeclarationId, Vec<Option<usize>>>,
}

/// The names that need a version of their own before the first pass of each loop.
///
/// A name from outside a loop that the loop assigns can have another value at the start of each pass.
/// A loop in a loop has that in common with the one around it if every assignment that the outer one has
/// is in the inner one: what a pass of either starts with is then the same. So a name gets one version for
/// the outermost loop that assigns it, and one more only where assignments part ways, however deep the
/// loops go. An unrolled loop's copies follow each other, so an ordinary loop in one needs its own as well.
fn names_by_loop(
    checked: &Checked<'_>,
    unrolled: &[NodeId],
) -> BTreeMap<NodeId, Vec<DeclarationId>> {
    let found = assignments(checked, unrolled);
    let mut needed: BTreeSet<(usize, DeclarationId)> = BTreeSet::new();
    for (id, assigned_in) in &found.assigned_in {
        let scope = found.declared_in.get(id).copied();
        for innermost in assigned_in {
            found.each_around(*innermost, scope, |index, repeated| {
                let outer = repeated.outer.filter(|around| Some(*around) != scope);
                let is_in_copies = outer
                    .and_then(|around| found.loops.get(around))
                    .is_some_and(|around| around.is_unrolled && !repeated.is_unrolled);
                if outer.is_none() || is_in_copies {
                    needed.insert((index, *id));
                }
            });
        }
        for pair in assigned_in.windows(2) {
            if let [first, second] = pair {
                let parted = found.parted(*first, *second);
                needed.extend(parted.into_iter().flatten().map(|index| (index, *id)));
            }
        }
    }
    let mut by_loop: BTreeMap<NodeId, Vec<DeclarationId>> = BTreeMap::new();
    for (index, id) in needed {
        if let Some(repeated) = found.loops.get(index) {
            by_loop.entry(repeated.node).or_default().push(id);
        }
    }
    by_loop
}

impl Assignments {
    /// Calls `see` with each loop from `innermost` out, up to the one a name is declared in.
    fn each_around(
        &self,
        innermost: Option<usize>,
        scope: Option<usize>,
        mut see: impl FnMut(usize, &Loop),
    ) {
        let mut next = innermost;
        while let Some(index) = next.filter(|_| next != scope) {
            let Some(repeated) = self.loops.get(index) else {
                return;
            };
            see(index, repeated);
            next = repeated.outer;
        }
    }

    /// The outermost loops around two places that aren't around both.
    fn parted(&self, first: Option<usize>, second: Option<usize>) -> [Option<usize>; 2] {
        let depth = |at: Option<usize>| at.and_then(|index| Some(self.loops.get(index)?.depth));
        let outer = |at: Option<usize>| self.loops.get(at?)?.outer;
        let (mut a, mut b) = (first, second);
        let mut last = [None, None];
        while a != b {
            let (depth_a, depth_b) = (depth(a), depth(b));
            let [last_a, last_b] = &mut last;
            if depth_a >= depth_b {
                *last_a = a;
                a = outer(a);
            }
            if depth_b >= depth_a {
                *last_b = b;
                b = outer(b);
            }
        }
        last
    }
}

/// Goes through the tree of `checked` for the loops around each declaration and assignment of a colour.
fn assignments(checked: &Checked<'_>, unrolled: &[NodeId]) -> Assignments {
    let mut found = Assignments::default();
    let mut open: Vec<(SyntaxNode<'_>, Option<usize>)> = Vec::from([(checked.tree().root(), None)]);
    while let Some((node, outer)) = open.pop() {
        let mut around = outer;
        if node.kind() == SyntaxKind::ForStmt {
            let depth = outer.and_then(|index| found.loops.get(index));
            around = Some(found.loops.len());
            found.loops.push(Loop {
                node: node.id(),
                outer,
                depth: depth.map_or(0, |parent| parent.depth.saturating_add(1)),
                is_unrolled: unrolled.binary_search(&node.id()).is_ok(),
            });
        } else if let Some((id, index)) = checked.names().declared_by(node.id()).zip(outer) {
            found.declared_in.insert(id, index);
        }
        if let Some(id) = assigned_color(checked, node) {
            found.assigned_in.entry(id).or_default().push(outer);
        }
        open.extend(node.children().map(|child| (child, around)));
    }
    found
}

/// The name that `node` assigns, if it's an assignment of a value with colours.
fn assigned_color(checked: &Checked<'_>, node: SyntaxNode<'_>) -> Option<DeclarationId> {
    let Expr::Name(name) = AssignStmt::cast(node)?.target()? else {
        return None;
    };
    let Resolution::Declared(id) = checked.names().resolution(name.syntax().id())? else {
        return None;
    };
    let ty = checked.types().of_declaration(id)?;
    holds_color(checked.types(), ty).then_some(id)
}

fn index_of(id: DeclarationId) -> usize {
    usize::try_from(id.get()).unwrap_or(usize::MAX)
}

fn vec_of<V: Copy>(value: V, count: usize) -> Vec<V> {
    core::iter::repeat_n(value, count).collect()
}
