//! The walk that checks history, `state` reads and `na` comparisons, in source order.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    Arg, AssignOp, AssignStmt, AstNode, BinaryExpr, BinaryOp, Expr, IndexSuffix, PostfixExpr,
    Suffix, UnaryOp,
};
use chartscript_syntax::{NodeId, Span, SyntaxKind, SyntaxNode, SyntaxTree};

use super::{Depth, History, HistoryOf, HistoryRead};
use crate::builtins::{ParamType, ValueType};
use crate::errors::{
    Brackets, CheckError, CheckErrorKind, HistoryError, KeptErrors, Keyword, Operator,
};
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::returns::EarlyReturns;
use crate::types::table::MAX_FIELDS;
use crate::types::{Type, TypeKind, Types};
use crate::walk::{Visitor, is_skipped, is_written_out, walk};
use crate::work::{Counted as _, count_steps};
use crate::written::{bare_na, plain_name};

pub(super) struct Walker<'a> {
    tree: &'a SyntaxTree,
    names: &'a Names,
    types: &'a Types,
    /// The `if`, `when` and `for` blocks open now, innermost last, by their `Block` node.
    blocks: Vec<(NodeId, Keyword)>,
    /// What keeps each `let` and `state` from running on every bar, by the declaration's index.
    /// `None` if it always runs.
    skipped_by: Vec<Option<SkippedBy>>,
    returns: EarlyReturns<'a>,
    /// The names the walk will meet as the base of a history read, `x` in `x[1]`, `(x)[1]` or
    /// `x.a[1]`, which aren't bare reads.
    history_bases: BTreeSet<NodeId>,
    /// The first statement that assigns each `state`, by the declaration's index.
    first_assignments: Vec<Option<Assignment>>,
    /// The function the walk is in. Functions are only declared at the top level.
    function: Option<NodeId>,
    /// Each `state` by its name and the function it's declared in, to find the ones a skipped
    /// statement assigns, whose names were never resolved.
    states: BTreeMap<(Option<NodeId>, &'a str), DeclarationId>,
    /// Each `state` a skipped statement may assign. That may be its first assignment, so no read
    /// is reported as coming before it (GRAMMAR.md §7, "No knock-on errors").
    maybe_assigned: BTreeSet<DeclarationId>,
    /// The bare reads of a `state` the walk met before its first assignment was known, or inside
    /// it. `finish` reports those before a first assignment.
    early_reads: Vec<EarlyRead>,
    reads: Vec<HistoryRead>,
    depths: Vec<Option<Depth>>,
    /// Whether each record type read with history has it, worked out once per type, so reading one
    /// record on every line costs one walk of its fields.
    records: BTreeMap<Type, RecordHistory<'a>>,
    errors: KeptErrors,
}

/// Why a declaration doesn't run on every bar.
#[derive(Clone, Copy, Debug)]
enum SkippedBy {
    /// It's in a block.
    Block(Keyword),
    /// It comes after a `return` inside this block, which may end the function first (ADR 0026).
    Return(Keyword),
}

/// A statement that assigns a `state`.
#[derive(Clone, Copy, Debug)]
struct Assignment {
    node: NodeId,
    span: Span,
}

/// A bare read of a `state` that may come before its first assignment.
#[derive(Clone, Copy, Debug)]
struct EarlyRead {
    id: DeclarationId,
    /// The name.
    span: Span,
    /// The `+=` or the like the name is the target of, if it is one.
    compound: Option<Compound>,
}

/// A compound assignment, `total += x`, for the fix that writes it out.
#[derive(Clone, Copy, Debug)]
struct Compound {
    /// `+` for `+=`.
    operator: Operator,
    /// The value after the operator.
    value: Span,
    brackets: Brackets,
}

/// Whether a record type has history.
#[derive(Clone, Debug)]
enum RecordHistory<'a> {
    Kept,
    /// It has a field that's a setting.
    Setting(RecordSetting<'a>),
    /// It has more fields than a record may, which is an error where it's built.
    TooLarge,
}

/// The first field of a record that's a setting, for the error on reading the record's history.
#[derive(Clone, Debug)]
struct RecordSetting<'a> {
    /// Its name after those of the fields around it: `style`, or `line` and `style`.
    path: Vec<&'a str>,
    found: ValueType,
    /// The first field that has history, the same way, if the record has one.
    path_with_history: Option<Vec<&'a str>>,
}

/// What a literal index is: `x[1]`, `x[-1]`, `x[1.5]`, `x[na]`, or computed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Index {
    Bars(u32),
    Negative,
    Fractional,
    Na,
    Computed,
}

/// What a `[…]` read turned out to be, for the reads after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IndexRead {
    /// `x[0]`, this bar's value, which reads `x` as a bare name does.
    ThisBar,
    /// An earlier bar, or an index with an error of its own.
    Earlier,
    /// The value has no history, which has an error.
    NoHistory,
}

/// The value a `[…]` reads the history of.
#[derive(Clone, Copy, Debug)]
struct Operand {
    /// The postfix expression's base, such as `daily` in `daily.close[1]`.
    base: Span,
    /// The plain name in the base, without brackets, or the base if it's no name.
    name: Span,
    /// The value itself, from the base up to `[`: `daily.close`.
    value: Span,
}

/// Why the type of a value has no history.
#[derive(Debug)]
enum NoHistory<'a> {
    /// The value has an error elsewhere, so this one gives none.
    ErrorElsewhere,
    List,
    /// It's a setting, such as a timeframe.
    Setting(ValueType),
    /// It's a record with a field that's a setting.
    RecordWithSetting(RecordSetting<'a>),
}

impl<'a> Walker<'a> {
    pub(super) fn new(tree: &'a SyntaxTree, names: &'a Names, types: &'a Types) -> Self {
        let count = names.declarations().len();
        Self {
            tree,
            names,
            types,
            blocks: Vec::new(),
            skipped_by: core::iter::repeat_n(None, count).collect(),
            returns: EarlyReturns::of(tree),
            history_bases: BTreeSet::new(),
            first_assignments: core::iter::repeat_n(None, count).collect(),
            function: None,
            states: BTreeMap::new(),
            maybe_assigned: BTreeSet::new(),
            early_reads: Vec::new(),
            reads: Vec::new(),
            depths: core::iter::repeat_n(None, count).collect(),
            records: BTreeMap::new(),
            errors: KeptErrors::default(),
        }
    }

    /// Walks the tree in source order, and returns what it found.
    pub(super) fn run(mut self) -> History {
        walk(self.tree.root(), &mut self);
        self.finish()
    }
}

impl<'a> Visitor<'a> for Walker<'a> {
    fn enter(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) -> bool {
        let kind = node.kind();
        if is_skipped(self.tree, node) {
            self.note_skipped_assignments(node);
            return false;
        }
        if is_written_out(kind) {
            return false;
        }
        if kind == SyntaxKind::FnDecl {
            self.function = Some(node.id());
        } else if kind == SyntaxKind::Block {
            self.open_block(node, parent);
        } else if kind == SyntaxKind::LetDecl || kind == SyntaxKind::StateDecl {
            self.note_declaration(node);
        } else if kind == SyntaxKind::AssignStmt {
            self.note_first_assignment(node);
        } else if kind == SyntaxKind::PostfixExpr {
            self.check_history_reads(node);
        } else if kind == SyntaxKind::Arg {
            self.check_kept(node);
        } else if kind == SyntaxKind::BinaryExpr {
            self.check_na_comparisons(node);
        } else if kind == SyntaxKind::NameExpr {
            self.check_bare_read(node, parent);
            return false;
        }
        true
    }

    /// Handles `node` after its children: closes the function or the block it is.
    fn leave(&mut self, node: SyntaxNode<'a>) {
        if node.kind() == SyntaxKind::FnDecl {
            self.function = None;
        }
        if self.blocks.last().is_some_and(|(id, _)| *id == node.id()) {
            self.blocks.pop();
        }
    }
}

impl<'a> Walker<'a> {
    /// Opens the block `node` if it's the block of an `if`, `when` or `for`.
    fn open_block(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) {
        if let Some(keyword) = block_keyword(parent.kind()) {
            self.blocks.push((node.id(), keyword));
        }
    }

    /// Notes what keeps the `let` or `state` `node` from running on every bar, if anything does,
    /// and the name of a `state`.
    fn note_declaration(&mut self, node: SyntaxNode<'a>) {
        // The early `return` comes first: moving this out of its own block would still leave it
        // after the `return`.
        let returned = self
            .function
            .and_then(|function| self.returns.block_before(function, node.id()));
        let block = self.blocks.last().map(|(_, keyword)| *keyword);
        let skipped_by = returned
            .map(SkippedBy::Return)
            .or(block.map(SkippedBy::Block));
        let Some(id) = self.names.declared_by(node.id()) else {
            return;
        };
        if let Some(slot) = self.skipped_by.get_mut(id.index()) {
            *slot = skipped_by;
        }
        if let Some(declaration) = self.names.declaration(id)
            && declaration.kind == DeclarationKind::State
        {
            let name = declaration.name.text(self.tree.source());
            self.states.insert((self.function, name), id);
        }
    }

    /// Notes each `state` that `node`, which the walk skips, may assign: one whose name comes
    /// before `=`, `+=` or the like, or before the `:=` of other languages.
    fn note_skipped_assignments(&mut self, node: SyntaxNode<'a>) {
        let mut name = None;
        for token in node
            .tokens()
            .counted()
            .filter(|token| !token.kind().is_trivia())
        {
            let kind = token.kind();
            if kind == SyntaxKind::Ident {
                name = Some(token.text());
            } else if is_assign_op(kind) {
                let state = name.and_then(|found| self.states.get(&(self.function, found)));
                self.maybe_assigned.extend(state);
            } else if kind != SyntaxKind::Colon {
                name = None;
            }
        }
    }

    /// Notes the first assignment of a `state`.
    fn note_first_assignment(&mut self, node: SyntaxNode<'a>) {
        let Some(Expr::Name(target)) = AssignStmt::cast(node).and_then(AssignStmt::target) else {
            return;
        };
        let Some(id) = self.checked_state(target.syntax().id()) else {
            return;
        };
        if let Some(slot) = self.first_assignments.get_mut(id.index())
            && slot.is_none()
        {
            *slot = Some(Assignment {
                node: node.id(),
                span: node.span(),
            });
        }
    }

    /// The `state` the name `node` means, if this pass checks it: not a list, and of a known
    /// type, in a statement without a syntax error.
    fn checked_state(&self, node: NodeId) -> Option<DeclarationId> {
        let Some(Resolution::Declared(id)) = self.names.resolution(node) else {
            return None;
        };
        let declaration = self.names.declaration(id)?;
        if declaration.kind != DeclarationKind::State || declaration.skipped {
            return None;
        }
        let ty = self.types.of_declaration(id)?;
        match self.types.kind(ty) {
            // Lists are exempt (ADR 0003), and an unknown type already has an error.
            TypeKind::List(_) | TypeKind::Unknown | TypeKind::Nothing => None,
            TypeKind::Value(_) | TypeKind::Record(_) => Some(id),
        }
    }

    /// Checks the name `node`: a bare read of a `state` before its first assignment is an error
    /// (ADR 0003).
    fn check_bare_read(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) {
        if self.history_bases.remove(&node.id()) {
            return;
        }
        let Some(id) = self.checked_state(node.id()) else {
            return;
        };
        let span = node.span();
        let compound = match AssignStmt::cast(parent).filter(|found| is_target_of(*found, node)) {
            None => None,
            Some(statement) => {
                // The name `=` assigns isn't read.
                let Some(found) = compound_of(statement, span) else {
                    return;
                };
                Some(found)
            }
        };
        let assigned = self.first_assignments.get(id.index()).copied().flatten();
        if assigned.is_some_and(|statement| span.start >= statement.span.end) {
            return;
        }
        self.early_reads.push(EarlyRead { id, span, compound });
    }

    /// Checks the history reads in a postfix expression: `x[1]`, `f(x)[1]`, `daily.close[2]`.
    fn check_history_reads(&mut self, node: SyntaxNode<'a>) {
        let Some(postfix) = PostfixExpr::cast(node) else {
            return;
        };
        let Some(base) = postfix.base() else {
            return;
        };
        let base_span = base.syntax().span();
        let name = plain_name(base);
        let mut of = match name.map(|found| self.names.resolution(found.syntax().id())) {
            None => HistoryOf::Computed,
            Some(Some(Resolution::Declared(id))) => HistoryOf::Declaration(id),
            Some(Some(Resolution::Builtin(builtin))) => HistoryOf::Builtin(builtin),
            // The name has an error of its own.
            Some(Some(Resolution::Unresolved) | None) => return,
        };
        let name_span = name.map_or(base_span, |found| found.syntax().span());
        let suffixes: Vec<Suffix<'a>> = postfix.suffixes().counted().collect();
        let mut on_base = true;
        // The value the next suffix applies to ends here.
        let mut operand_end = base_span.end;
        for (at, suffix) in suffixes.iter().enumerate() {
            let operand = Operand {
                base: base_span,
                name: name_span,
                value: Span::new(base_span.start, operand_end),
            };
            operand_end = suffix.syntax().span().end;
            match suffix {
                Suffix::Index(index) => {
                    let rest = suffixes.get(at.saturating_add(1)..).unwrap_or_default();
                    let read = self.check_read(*index, of, operand, rest);
                    if on_base
                        && read != IndexRead::ThisBar
                        && let Some(found) = name
                    {
                        self.history_bases.insert(found.syntax().id());
                    }
                    if read == IndexRead::NoHistory {
                        // The reads after it would repeat the error.
                        return;
                    }
                    on_base = false;
                    of = HistoryOf::Computed;
                }
                Suffix::Call(_) => {
                    on_base = false;
                    of = HistoryOf::Computed;
                }
                Suffix::Field(_) | _ => {}
            }
        }
    }

    /// Checks the read `[…]` of `of`, the value `operand`, whose suffixes after it are `rest`,
    /// and records it.
    fn check_read(
        &mut self,
        suffix: IndexSuffix<'a>,
        of: HistoryOf,
        operand: Operand,
        rest: &[Suffix<'a>],
    ) -> IndexRead {
        let index = suffix.index();
        let literal = literal_index(index);
        let read = if literal == Index::Bars(0) {
            IndexRead::ThisBar
        } else {
            IndexRead::Earlier
        };
        let Some(ty) = self.types.of_expression(suffix.syntax().id()) else {
            return read;
        };
        let read_span = Span::new(operand.base.start, suffix.syntax().span().end);
        let index_span = index.map_or(read_span, |found| found.syntax().span());
        let read_type = self.type_after_fields(ty, rest);
        match read_type.map_or(Some(NoHistory::ErrorElsewhere), |found| {
            self.no_history(found)
        }) {
            None => {
                if let Some(error) = self.declaration_error(of) {
                    self.push_error(operand.name, error);
                    return IndexRead::NoHistory;
                }
            }
            Some(NoHistory::ErrorElsewhere) => {}
            Some(why) => {
                self.report_no_history(&why, read_span, operand.value, index_span);
                return IndexRead::NoHistory;
            }
        }
        let depth = match literal {
            Index::Bars(bars) => Depth::Bars(bars),
            Index::Computed => Depth::Computed,
            Index::Negative => return self.index_error(index_span, HistoryError::NegativeIndex),
            Index::Fractional => {
                return self.index_error(index_span, HistoryError::FractionalIndex);
            }
            Index::Na => return self.index_error(index_span, HistoryError::NaIndex),
        };
        self.reads.push(HistoryRead {
            suffix: suffix.syntax().id(),
            of,
            depth,
        });
        if let HistoryOf::Declaration(id) = of
            && let Some(slot) = self.depths.get_mut(id.index())
        {
            *slot = Some(slot.map_or(depth, |before| before.max(depth)));
        }
        read
    }

    /// Reports an index with an error at `span`. The read is of an earlier bar, as far as the
    /// reads after it are concerned.
    fn index_error(&mut self, span: Span, error: HistoryError) -> IndexRead {
        self.push_error(span, error);
        IndexRead::Earlier
    }

    /// Checks that the argument `node` has a history if it's for a parameter that keeps it, such as
    /// `value_when`'s `src` or the item of a `push` (ADR 0005). The types pass refuses a list there.
    fn check_kept(&mut self, node: SyntaxNode<'a>) {
        let Some(passed) = self.types.parameter(node.id()) else {
            return;
        };
        if !matches!(passed.param.ty, ParamType::Series | ParamType::Item) {
            return;
        }
        let Some(value) = Arg::cast(node).and_then(Arg::value) else {
            return;
        };
        let Some(ty) = self.types.of_expression(value.syntax().id()) else {
            return;
        };
        let function = passed.builtin.name;
        let span = value.syntax().span();
        match self.no_history(ty) {
            None | Some(NoHistory::ErrorElsewhere | NoHistory::List) => {}
            Some(NoHistory::Setting(found)) => {
                self.push_error(span, HistoryError::SettingAsSeries { function, found });
            }
            Some(NoHistory::RecordWithSetting(setting)) => {
                self.errors.push_with(span, |kept| {
                    let error = HistoryError::RecordWithSettingAsSeries {
                        function,
                        field: kept.copy(&setting.path.join(".")),
                        found: setting.found,
                    };
                    CheckError::new(span, CheckErrorKind::History(error))
                });
            }
        }
    }

    /// Why a value of type `ty` has no history, if its type has none: a list, a setting such as a
    /// timeframe, or a record with a field that's a setting.
    fn no_history(&mut self, ty: Type) -> Option<NoHistory<'a>> {
        match self.types.kind(ty) {
            TypeKind::Unknown | TypeKind::Nothing => Some(NoHistory::ErrorElsewhere),
            TypeKind::Value(found) => (!has_history(found)).then_some(NoHistory::Setting(found)),
            TypeKind::List(_) => Some(NoHistory::List),
            TypeKind::Record(_) => match self.record_history(ty) {
                RecordHistory::Kept => None,
                RecordHistory::Setting(setting) => Some(NoHistory::RecordWithSetting(setting)),
                RecordHistory::TooLarge => Some(NoHistory::ErrorElsewhere),
            },
        }
    }

    /// Reports the read at `read` of the history of `value`, whose type has none, as `why` says. `index` is the
    /// index between the brackets.
    fn report_no_history(&mut self, why: &NoHistory<'a>, read: Span, value: Span, index: Span) {
        match why {
            NoHistory::ErrorElsewhere => {}
            NoHistory::List => {
                self.push_error(read, HistoryError::HistoryOfList { list: value, index });
            }
            NoHistory::Setting(setting) => {
                let found = *setting;
                self.push_error(read, HistoryError::HistoryOfSetting { found, index });
            }
            NoHistory::RecordWithSetting(setting) => self.errors.push_with(read, |kept| {
                let written = |path: &[&str]| kept.copy(&path.join("."));
                let error = HistoryError::HistoryOfRecordWithSetting {
                    field: written(&setting.path),
                    found: setting.found,
                    field_with_history: setting.path_with_history.as_deref().map(written),
                    index,
                };
                CheckError::new(read, CheckErrorKind::History(error))
            }),
        }
    }

    /// The type of the field the leading field suffixes of `rest` read from a value of type
    /// `record`, or `record` if `rest` starts with none. A list's methods aren't fields. `None` if a
    /// field isn't one of the record's, which has an error of its own.
    fn type_after_fields(&self, record: Type, rest: &[Suffix<'a>]) -> Option<Type> {
        let mut ty = record;
        for suffix in rest.iter().counted() {
            let Suffix::Field(field) = suffix else {
                break;
            };
            let fields = match self.types.kind(ty) {
                TypeKind::Record(fields) => fields,
                // What comes after a list is a method, which reads the list itself.
                TypeKind::List(_) => return Some(ty),
                TypeKind::Value(_) | TypeKind::Nothing | TypeKind::Unknown => return None,
            };
            let name = field.name()?;
            ty = fields
                .iter()
                .counted()
                .find(|found| found.name() == name.text())?
                .ty();
        }
        Some(ty)
    }

    /// Whether the record type `record` has history, worked out once per type.
    fn record_history(&mut self, record: Type) -> RecordHistory<'a> {
        if let Some(known) = self.records.get(&record) {
            return known.clone();
        }
        let found = self.find_record_setting(record);
        self.records.insert(record, found.clone());
        found
    }

    /// Looks for the first field, by name and depth first, of the record type `record` that's a
    /// setting, and the first one that has history.
    ///
    /// A record holds at most [`MAX_FIELDS`] fields, nested ones included (ADR 0014). One that has
    /// more has an error, but it still has its type, which can stand for more fields than there's
    /// memory for. So the walk stops there.
    fn find_record_setting(&self, record: Type) -> RecordHistory<'a> {
        let types = self.types;
        // Each field met, as its name and the place in `met` of the field it's in.
        let mut met: Vec<(&str, Option<usize>)> = Vec::new();
        let mut setting = None;
        let mut with_history = None;
        let mut stack: Vec<(&str, Type, Option<usize>)> = Vec::new();
        push_fields(&mut stack, types.kind(record), None);
        while let Some((name, ty, parent)) = stack.pop() {
            count_steps(1);
            let place = met.len();
            if place == MAX_FIELDS {
                return RecordHistory::TooLarge;
            }
            met.push((name, parent));
            let kind = types.kind(ty);
            match kind {
                TypeKind::Value(found) if !has_history(found) => {
                    setting = setting.or(Some((place, found)));
                }
                TypeKind::Value(_) => with_history = with_history.or(Some(place)),
                TypeKind::Record(_) => push_fields(&mut stack, kind, Some(place)),
                TypeKind::List(_) | TypeKind::Nothing | TypeKind::Unknown => {}
            }
        }
        let Some((place, found)) = setting else {
            return RecordHistory::Kept;
        };
        RecordHistory::Setting(RecordSetting {
            path: field_path(&met, place),
            found,
            path_with_history: with_history.map(|other| field_path(&met, other)),
        })
    }

    /// The error for history on the declaration `of`, if it has none: a loop variable, or a name
    /// declared inside a block or after an early `return` (GRAMMAR.md §5).
    fn declaration_error(&self, of: HistoryOf) -> Option<HistoryError> {
        let HistoryOf::Declaration(id) = of else {
            return None;
        };
        let declaration = self.names.declaration(id)?;
        if declaration.skipped {
            return None;
        }
        if declaration.kind == DeclarationKind::LoopVariable {
            return Some(HistoryError::HistoryOfLoopVariable);
        }
        let error = match self.skipped_by.get(id.index()).copied().flatten()? {
            SkippedBy::Block(keyword) => HistoryError::HistoryOfBlockName { keyword },
            // The placement pass refuses the `state` itself.
            SkippedBy::Return(_) if declaration.kind == DeclarationKind::State => return None,
            SkippedBy::Return(block) => HistoryError::HistoryOfNameAfterReturn { block },
        };
        Some(error)
    }

    /// Checks the comparisons in `node` for a bare `na` on one side (LANGUAGE.md §5).
    fn check_na_comparisons(&mut self, node: SyntaxNode<'a>) {
        let Some(binary) = BinaryExpr::cast(node) else {
            return;
        };
        let mut left = binary.first();
        for step in binary.steps().counted() {
            let right = step.operand;
            if let (Some(a), Some(b), Some(operator)) =
                (left, right, step.op().and_then(comparison))
            {
                self.check_na_comparison(a, operator, b);
            }
            left = right;
        }
    }

    /// Checks the comparison `a operator b` for a bare `na` on one side or both.
    fn check_na_comparison(&mut self, a: Expr<'a>, operator: Operator, b: Expr<'a>) {
        let a_span = a.syntax().span();
        let b_span = b.syntax().span();
        match (bare_na(a).is_some(), bare_na(b).is_some()) {
            // A bare `na` is a number or a colour, so the type checker accepts this.
            (true, true) => {
                let both = Span::new(a_span.start, b_span.end);
                self.push_error(both, HistoryError::NaComparedWithNa { operator });
            }
            (false, true) if self.can_be_na(a) => {
                let error = HistoryError::ComparedWithNa {
                    operator,
                    other: a_span,
                };
                self.push_error(b_span, error);
            }
            (true, false) if self.can_be_na(b) => {
                let error = HistoryError::ComparedWithNa {
                    operator,
                    other: b_span,
                };
                self.push_error(a_span, error);
            }
            // No bare `na`, or a side that can't be `na`, which the type checker reports.
            (true | false, true | false) => {}
        }
    }

    /// Whether `expr` is a number or a colour, the types that can be `na`. Any other type gets an
    /// error from the type checker for the comparison.
    fn can_be_na(&self, expr: Expr<'a>) -> bool {
        let ty = self.types.of_expression(expr.syntax().id());
        ty.is_some_and(|found| {
            matches!(
                self.types.kind(found),
                TypeKind::Value(ValueType::Number | ValueType::Color)
            )
        })
    }

    fn push_error(&mut self, span: Span, error: HistoryError) {
        self.errors
            .push(CheckError::new(span, CheckErrorKind::History(error)));
    }

    /// Reports the bare reads of each `state` before its first assignment, then gives back what
    /// the walk found.
    fn finish(mut self) -> History {
        for read in core::mem::take(&mut self.early_reads).into_iter().counted() {
            if self.maybe_assigned.contains(&read.id) {
                continue;
            }
            let first = self
                .first_assignments
                .get(read.id.index())
                .copied()
                .flatten();
            // A `state` nothing assigns keeps its initial value, so a bare read is that value.
            let Some(assigned) = first else {
                continue;
            };
            if read.span.start >= assigned.span.end {
                continue;
            }
            let error = match read.compound {
                Some(compound) => HistoryError::CompoundFirstAssignment {
                    operator: compound.operator,
                    value: compound.value,
                    brackets: compound.brackets,
                },
                None => HistoryError::StateReadBeforeAssignment {
                    assigned: assigned.span,
                },
            };
            self.push_error(read.span, error);
        }
        let (errors, more_errors) = self.errors.into_sorted();
        // A postfix expression's reads come before those inside its indexes, which the walk
        // meets later.
        count_steps(self.reads.len());
        self.reads.sort_by_key(|read| read.suffix);
        History {
            reads: self.reads,
            depths: self.depths,
            first_assignments: self
                .first_assignments
                .into_iter()
                .map(|first| first.map(|assignment| assignment.node))
                .collect(),
            errors,
            more_errors,
        }
    }
}

/// Whether `kind` is one of the assignment operators (GRAMMAR.md §4, `assign_op`).
const fn is_assign_op(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::Equals
            | SyntaxKind::PlusEquals
            | SyntaxKind::MinusEquals
            | SyntaxKind::StarEquals
            | SyntaxKind::SlashEquals
    )
}

/// Pushes the fields of `record`, if it's a record, onto `stack` so they pop in order, each with
/// `parent`, the place of the field they're in.
fn push_fields<'t>(
    stack: &mut Vec<(&'t str, Type, Option<usize>)>,
    record: TypeKind<'t>,
    parent: Option<usize>,
) {
    if let TypeKind::Record(fields) = record {
        stack.extend(
            fields
                .iter()
                .rev()
                .map(|field| (field.name(), field.ty(), parent))
                .counted(),
        );
    }
}

/// The names of the fields around the one at `place` in `met`, outermost first, and then its own:
/// `line`, `style`.
fn field_path<'t>(met: &[(&'t str, Option<usize>)], place: usize) -> Vec<&'t str> {
    let mut names = Vec::new();
    let mut next = Some(place);
    while let Some((name, parent)) = next.and_then(|at| met.get(at)) {
        count_steps(1);
        names.push(*name);
        next = *parent;
    }
    names.reverse();
    names
}

/// The kinds of node whose `Block` child is an `if`, `when` or `for` block, and its keyword. A
/// function's body is no such block. A table, because clippy wants every kind of the syntax
/// crate's `SyntaxKind` named in a `match`.
const BLOCK_KEYWORDS: [(SyntaxKind, Keyword); 4] = [
    (SyntaxKind::IfBranch, Keyword::If),
    (SyntaxKind::ElseBranch, Keyword::If),
    (SyntaxKind::WhenStmt, Keyword::When),
    (SyntaxKind::ForStmt, Keyword::For),
];

/// The keyword of a block whose parent is of kind `parent`, if it's an `if`, `when` or `for`
/// block.
fn block_keyword(parent: SyntaxKind) -> Option<Keyword> {
    BLOCK_KEYWORDS
        .iter()
        .find(|(kind, _)| *kind == parent)
        .map(|(_, keyword)| *keyword)
}

/// Whether the name `node` is what `statement` assigns.
fn is_target_of(statement: AssignStmt<'_>, node: SyntaxNode<'_>) -> bool {
    let target = statement.target();
    matches!(target, Some(Expr::Name(name)) if name.syntax().id() == node.id())
}

/// The compound assignment `statement` is, `+=` and the like, whose target is the name at `name`,
/// or `None` for `=`.
fn compound_of(statement: AssignStmt<'_>, name: Span) -> Option<Compound> {
    let operator = match statement.op()? {
        AssignOp::Add => Operator::Add,
        AssignOp::Subtract => Operator::Subtract,
        AssignOp::Multiply => Operator::Multiply,
        AssignOp::Divide => Operator::Divide,
        AssignOp::Assign | _ => return None,
    };
    let value = statement.value();
    let brackets = if matches!(value, Some(Expr::Binary(_) | Expr::If(_) | Expr::IsNa(_))) {
        Brackets::Needed
    } else {
        Brackets::NotNeeded
    };
    Some(Compound {
        operator,
        value: value.map_or(name, |found| found.syntax().span()),
        brackets,
    })
}

/// Whether values of type `value` have history: numbers, bools, text, colours and sides. The rest
/// are settings, which come from literals and inputs (ADR 0005).
const fn has_history(value: ValueType) -> bool {
    match value {
        ValueType::Number
        | ValueType::Bool
        | ValueType::Text
        | ValueType::Color
        | ValueType::Side => true,
        ValueType::Dash
        | ValueType::PlotKind
        | ValueType::Shape
        | ValueType::Place
        | ValueType::Timeframe
        | ValueType::Fraction
        | ValueType::Risk
        | ValueType::Symbol => false,
    }
}

/// The comparison `op` is, if it's one.
const fn comparison(op: BinaryOp) -> Option<Operator> {
    match op {
        BinaryOp::Equal => Some(Operator::Equal),
        BinaryOp::NotEqual => Some(Operator::NotEqual),
        BinaryOp::Less => Some(Operator::Less),
        BinaryOp::LessOrEqual => Some(Operator::LessOrEqual),
        BinaryOp::Greater => Some(Operator::Greater),
        BinaryOp::GreaterOrEqual => Some(Operator::GreaterOrEqual),
        BinaryOp::Or
        | BinaryOp::And
        | BinaryOp::Coalesce
        | BinaryOp::Add
        | BinaryOp::Subtract
        | BinaryOp::Multiply
        | BinaryOp::Divide
        | BinaryOp::Mod
        | _ => None,
    }
}

/// What the index `index` is when it's a literal, with or without `-` and brackets: a number of
/// bars, one below 0 or not whole, or `na`. Anything else is computed.
fn literal_index(index: Option<Expr<'_>>) -> Index {
    let Some(mut expr) = index else {
        return Index::Computed;
    };
    let mut negative = false;
    loop {
        match expr {
            Expr::Paren(paren) => match paren.expr() {
                Some(inner) => expr = inner,
                None => return Index::Computed,
            },
            Expr::Unary(unary) if unary.op() == Some(UnaryOp::Negate) => match unary.operand() {
                Some(inner) => {
                    negative = !negative;
                    expr = inner;
                }
                None => return Index::Computed,
            },
            Expr::Literal(literal) => {
                let Some(token) = literal.token() else {
                    return Index::Computed;
                };
                // A unit literal, such as `5%`, isn't a number, which the type checker reports.
                if token.kind() == SyntaxKind::NaKw {
                    return Index::Na;
                }
                if token.kind() != SyntaxKind::Number {
                    return Index::Computed;
                }
                return match whole_number(token.text()) {
                    Some(0) => Index::Bars(0),
                    Some(_) | None if negative => Index::Negative,
                    Some(bars) => Index::Bars(bars),
                    None => Index::Fractional,
                };
            }
            Expr::Binary(_)
            | Expr::Unary(_)
            | Expr::IsNa(_)
            | Expr::If(_)
            | Expr::Postfix(_)
            | Expr::Name(_)
            | Expr::Text(_)
            | _ => return Index::Computed,
        }
    }
}

/// The value of the number literal `text`, `10_000` or `1.5e3`, if it's a whole number, worked
/// out exactly from its digits, and [`u32::MAX`] past it. `None` if it isn't whole, as `1.5` and
/// `1e-400` aren't.
fn whole_number(text: &str) -> Option<u32> {
    let (mantissa, exponent) = text
        .split_once(['e', 'E'])
        .map_or((text, None), |(mantissa, exponent)| {
            (mantissa, Some(exponent))
        });
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = || {
        whole
            .chars()
            .chain(fraction.chars())
            .filter(char::is_ascii_digit)
    };
    let count = digits().count();
    let trailing_zeros = digits().rev().take_while(|digit| *digit == '0').count();
    if trailing_zeros == count {
        return Some(0);
    }
    let fraction_digits = fraction.chars().filter(char::is_ascii_digit).count();
    // `digits × 10^scale`, once the trailing zeros move into the scale.
    let scale = exponent_value(exponent)
        .saturating_sub(i64::try_from(fraction_digits).unwrap_or(i64::MAX))
        .saturating_add(i64::try_from(trailing_zeros).unwrap_or(i64::MAX));
    if scale < 0 {
        return None;
    }
    let significant = digits().take(count.saturating_sub(trailing_zeros));
    let value = significant
        .filter_map(|digit| digit.to_digit(10))
        .try_fold(0_u32, |sum, digit| sum.checked_mul(10)?.checked_add(digit));
    let scaled = value.and_then(|digits_value| {
        let power = u32::try_from(scale).ok()?;
        digits_value.checked_mul(10_u32.checked_pow(power)?)
    });
    Some(scaled.unwrap_or(u32::MAX))
}

/// The exponent after `e`, saturated at the bounds of an `i64`.
fn exponent_value(written: Option<&str>) -> i64 {
    let Some(exponent) = written else {
        return 0;
    };
    let magnitude = exponent
        .chars()
        .filter_map(|digit| digit.to_digit(10))
        .fold(0_i64, |value, digit| {
            value.saturating_mul(10).saturating_add(i64::from(digit))
        });
    if exponent.starts_with('-') {
        magnitude.saturating_neg()
    } else {
        magnitude
    }
}

#[cfg(test)]
mod tests {
    use super::whole_number;

    #[test]
    fn whole_numbers_from_their_digits() {
        assert_eq!(whole_number("0"), Some(0), "zero");
        assert_eq!(whole_number("0.000"), Some(0), "zero with decimals");
        assert_eq!(whole_number("14"), Some(14), "a whole number");
        assert_eq!(whole_number("10_000"), Some(10_000), "with `_`");
        assert_eq!(whole_number("2.0"), Some(2), "with a zero decimal");
        assert_eq!(whole_number("1.5e1"), Some(15), "with an exponent");
        assert_eq!(whole_number("100e-2"), Some(1), "with a negative exponent");
        assert_eq!(
            whole_number("1E+2"),
            Some(100),
            "with a capital `E` and a sign"
        );
        assert_eq!(whole_number("1.5"), None, "a fraction");
        assert_eq!(whole_number("1e-400"), None, "a tiny fraction");
        assert_eq!(
            whole_number("0.10"),
            None,
            "a fraction with a trailing zero"
        );
        assert_eq!(whole_number("4294967295"), Some(u32::MAX), "the largest");
        assert_eq!(whole_number("4294967296"), Some(u32::MAX), "past it");
        assert_eq!(
            whole_number("1e10"),
            Some(u32::MAX),
            "past it by its exponent"
        );
        assert_eq!(
            whole_number("1e99999999999999999999"),
            Some(u32::MAX),
            "with an exponent past an i64"
        );
        assert_eq!(
            whole_number("4.294967295e9"),
            Some(u32::MAX),
            "with decimals"
        );
    }
}
