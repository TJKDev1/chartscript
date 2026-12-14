//! The walk that checks history, `state` reads and `na` comparisons, in source order.

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AssignOp, AssignStmt, AstNode, BinaryExpr, BinaryOp, Expr, IndexSuffix, PostfixExpr, Suffix,
    UnaryOp,
};
use chartscript_syntax::{Children, MAX_ERRORS, NodeId, Span, SyntaxKind, SyntaxNode, SyntaxTree};

use super::{Depth, History, HistoryOf, HistoryRead};
use crate::builtins::ValueType;
use crate::errors::{CheckError, CheckErrorKind, HistoryError, Keyword, Operator};
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::types::{Field, Type, TypeKind, Types};

pub(super) struct Walker<'a> {
    tree: &'a SyntaxTree,
    names: &'a Names,
    types: &'a Types,
    /// The `if`, `when` and `for` blocks open now, innermost last, by their `Block` node.
    blocks: Vec<(NodeId, Keyword)>,
    /// The block each `let` and `state` is declared in, by the declaration's index.
    declared_in: Vec<Option<Keyword>>,
    /// The names the walk will meet as the base of a history read, `x` in `x[1]` or `x.a[1]`,
    /// which aren't bare reads.
    history_bases: BTreeSet<NodeId>,
    /// The first statement that assigns each `state`, and its span, by the declaration's index.
    first_assignments: Vec<Option<(NodeId, Span)>>,
    /// The bare reads of a `state` the walk met before its first assignment was known, or inside
    /// it. `finish` reports those before a first assignment.
    early_reads: Vec<EarlyRead>,
    reads: Vec<HistoryRead>,
    depths: Vec<Option<Depth>>,
    errors: Vec<CheckError>,
    more_errors: usize,
}

/// A bare read of a `state` that may come before its first assignment.
#[derive(Clone, Copy, Debug)]
struct EarlyRead {
    id: DeclarationId,
    /// The name.
    span: Span,
    /// For `+=` and the like: the operator, the value and whether it needs brackets.
    compound: Option<(Operator, Span, bool)>,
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

impl<'a> Walker<'a> {
    pub(super) fn new(tree: &'a SyntaxTree, names: &'a Names, types: &'a Types) -> Self {
        let count = names.declarations().len();
        Self {
            tree,
            names,
            types,
            blocks: Vec::new(),
            declared_in: core::iter::repeat_n(None, count).collect(),
            history_bases: BTreeSet::new(),
            first_assignments: core::iter::repeat_n(None, count).collect(),
            early_reads: Vec::new(),
            reads: Vec::new(),
            depths: core::iter::repeat_n(None, count).collect(),
            errors: Vec::new(),
            more_errors: 0,
        }
    }

    /// Walks the tree in source order, with an explicit stack of the nodes open, and returns
    /// what it found.
    pub(super) fn run(mut self) -> History {
        let root = self.tree.root();
        let mut stack: Vec<(SyntaxNode<'a>, Children<'a>)> = Vec::from([(root, root.children())]);
        while let Some((entry, children)) = stack.last_mut() {
            let node = *entry;
            if let Some(child) = children.next() {
                if self.enter(child, node) {
                    stack.push((child, child.children()));
                }
            } else {
                stack.pop();
                self.leave(node);
            }
        }
        self.finish()
    }

    /// Handles `node` before its children, and says whether to walk into them.
    fn enter(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) -> bool {
        if node.kind() == SyntaxKind::Error
            || self
                .tree
                .broken_statements()
                .binary_search(&node.id())
                .is_ok()
        {
            return false;
        }
        let kind = node.kind();
        if kind == SyntaxKind::Block {
            if let Some(keyword) = block_keyword(parent.kind()) {
                self.blocks.push((node.id(), keyword));
            }
        } else if kind == SyntaxKind::LetDecl || kind == SyntaxKind::StateDecl {
            let block = self.blocks.last().map(|(_, keyword)| *keyword);
            let declared = self.names.declared_by(node.id());
            if let Some(slot) = declared.and_then(|id| self.declared_in.get_mut(id_index(id))) {
                *slot = block;
            }
        } else if kind == SyntaxKind::AssignStmt {
            self.assignment(node);
        } else if kind == SyntaxKind::PostfixExpr {
            self.postfix(node);
        } else if kind == SyntaxKind::BinaryExpr {
            self.comparisons(node);
        } else if kind == SyntaxKind::NameExpr {
            self.name(node, parent);
            return false;
        }
        true
    }

    /// Handles `node` after its children: closes the block it is.
    fn leave(&mut self, node: SyntaxNode<'a>) {
        if self.blocks.last().is_some_and(|(id, _)| *id == node.id()) {
            self.blocks.pop();
        }
    }

    /// Notes the first assignment of a `state`.
    fn assignment(&mut self, node: SyntaxNode<'a>) {
        let Some(Expr::Name(target)) = AssignStmt::cast(node).and_then(AssignStmt::target) else {
            return;
        };
        let Some(id) = self.state(target.syntax().id()) else {
            return;
        };
        let index = id_index(id);
        if let Some(slot) = self.first_assignments.get_mut(index)
            && slot.is_none()
        {
            *slot = Some((node.id(), node.span()));
        }
    }

    /// The `state` the name `node` means, if it's one this pass checks: not a list, and of a
    /// known type, in a statement without a syntax error.
    fn state(&self, node: NodeId) -> Option<DeclarationId> {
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

    /// A name: a bare read of a `state` before its first assignment is an error (ADR 0003).
    fn name(&mut self, node: SyntaxNode<'a>, parent: SyntaxNode<'a>) {
        if self.history_bases.remove(&node.id()) {
            return;
        }
        let Some(id) = self.state(node.id()) else {
            return;
        };
        let assignment = AssignStmt::cast(parent).filter(|statement| {
            matches!(statement.target(), Some(Expr::Name(target)) if target.syntax().id() == node.id())
        });
        let compound = match assignment.map(AssignStmt::op) {
            None => None,
            // The name `=` assigns isn't read.
            Some(Some(AssignOp::Assign) | None) => return,
            Some(Some(op)) => {
                let value = assignment.and_then(AssignStmt::value);
                let bracketed =
                    matches!(value, Some(Expr::Binary(_) | Expr::If(_) | Expr::IsNa(_)));
                let value_span = value.map_or(node.span(), |found| found.syntax().span());
                Some((compound_operator(op), value_span, bracketed))
            }
        };
        let span = node.span();
        let index = id_index(id);
        let assigned = self.first_assignments.get(index).copied().flatten();
        if assigned.is_some_and(|(_, statement)| span.start >= statement.end) {
            return;
        }
        self.early_reads.push(EarlyRead { id, span, compound });
    }

    /// The history reads in a postfix expression: `x[1]`, `f(x)[1]`, `daily.close[2]`.
    fn postfix(&mut self, node: SyntaxNode<'a>) {
        let Some(postfix) = PostfixExpr::cast(node) else {
            return;
        };
        let base = postfix.base();
        let base_span = base.map_or(Span::new(0, 0), |found| found.syntax().span());
        let base_name = match base {
            Some(Expr::Name(name)) => Some(name.syntax().id()),
            Some(
                Expr::Binary(_)
                | Expr::Unary(_)
                | Expr::IsNa(_)
                | Expr::If(_)
                | Expr::Postfix(_)
                | Expr::Paren(_)
                | Expr::Literal(_)
                | Expr::Text(_)
                | _,
            )
            | None => None,
        };
        let mut of = match base_name.map(|name| self.names.resolution(name)) {
            None => HistoryOf::Computed,
            Some(Some(Resolution::Declared(id))) => HistoryOf::Declaration(id),
            Some(Some(Resolution::Builtin(builtin))) => HistoryOf::Builtin(builtin),
            // The name has an error of its own.
            Some(Some(Resolution::Unresolved) | None) => return,
        };
        let suffixes: Vec<Suffix<'a>> = postfix.suffixes().collect();
        let mut on_base = true;
        // The value the next suffix applies to ends here.
        let mut operand_end = base_span.end;
        for (at, suffix) in suffixes.iter().enumerate() {
            let operand = Operand {
                base: base_span,
                value: Span::new(base_span.start, operand_end),
            };
            operand_end = suffix.syntax().span().end;
            match suffix {
                Suffix::Index(index) => {
                    let rest = suffixes.get(at.saturating_add(1)..).unwrap_or_default();
                    let read = self.index(*index, of, operand, rest);
                    if on_base
                        && read != Some(true)
                        && let Some(name) = base_name
                    {
                        self.history_bases.insert(name);
                    }
                    // The value has no history, so the reads after it would repeat the error.
                    if read.is_none() {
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

    /// The read `[…]` of `of`, the value `operand`, whose suffixes after it are `rest`. Says
    /// whether the index is the literal 0, which reads this bar's value, as a bare name does, or
    /// `None` if the value has no history.
    fn index(
        &mut self,
        suffix: IndexSuffix<'a>,
        of: HistoryOf,
        operand: Operand,
        rest: &[Suffix<'a>],
    ) -> Option<bool> {
        let index = suffix.index();
        let literal = literal_index(index);
        let zero = literal == Index::Bars(0);
        let Some(ty) = self.types.of_expression(suffix.syntax().id()) else {
            return Some(zero);
        };
        let span = Span::new(operand.base.start, suffix.syntax().span().end);
        let index_span = index.map_or(span, |found| found.syntax().span());
        let found = match self.operand_error(ty, rest, operand.value, index_span) {
            Ok(()) => self.declaration_error(of),
            Err(found) => found,
        };
        if let Some((place, error)) = found {
            let at = match place {
                Place::Base => operand.base,
                Place::Read => span,
            };
            self.error(at, error);
            return None;
        }
        let depth = match literal {
            Index::Bars(bars) => Depth::Bars(bars),
            Index::Computed => Depth::Computed,
            Index::Negative | Index::Fractional | Index::Na => {
                let error = match literal {
                    Index::Negative => HistoryError::NegativeIndex,
                    Index::Fractional => HistoryError::FractionalIndex,
                    Index::Na | Index::Bars(_) | Index::Computed => HistoryError::NaIndex,
                };
                self.error(index_span, error);
                return Some(false);
            }
        };
        self.reads.push(HistoryRead {
            index: suffix.syntax().id(),
            of,
            depth,
        });
        if let HistoryOf::Declaration(id) = of
            && let Some(slot) = self.depths.get_mut(id_index(id))
        {
            *slot = Some(slot.map_or(depth, |before| before.max(depth)));
        }
        Some(zero)
    }

    /// The error for history on a value of type `ty`, if its type has none: a list, a setting
    /// such as a timeframe, or a record with a field of one. The fields `rest` reads after `[…]`
    /// pick the value whose type counts. `Err` holds the error, or `None` for a type with an
    /// error elsewhere.
    fn operand_error(
        &self,
        ty: Type,
        rest: &[Suffix<'a>],
        list: Span,
        index: Span,
    ) -> Result<(), Option<(Place, HistoryError)>> {
        let read = self.read_field(ty, rest).ok_or(None)?;
        match self.types.kind(read) {
            TypeKind::Unknown | TypeKind::Nothing => Err(None),
            TypeKind::List(_) => Err(Some((
                Place::Read,
                HistoryError::ListHistory { list, index },
            ))),
            TypeKind::Value(found) if !has_history(found) => Err(Some((
                Place::Read,
                HistoryError::NoHistory { found, index },
            ))),
            TypeKind::Value(_) => Ok(()),
            TypeKind::Record(fields) => match self.field_without_history(fields) {
                Some((field, found)) => {
                    let other = fields
                        .iter()
                        .find(|other| {
                            matches!(self.types.kind(other.ty()), TypeKind::Value(value) if has_history(value))
                        })
                        .map(|other| String::from(other.name()));
                    Err(Some((
                        Place::Read,
                        HistoryError::FieldWithoutHistory {
                            field,
                            found,
                            other,
                            index,
                        },
                    )))
                }
                None => Ok(()),
            },
        }
    }

    /// The type of the field the leading field suffixes of `rest` read from a value of type `ty`,
    /// or `ty` if `rest` starts with none. `None` if a field isn't one of the record's, which has
    /// an error of its own.
    fn read_field(&self, record: Type, rest: &[Suffix<'a>]) -> Option<Type> {
        let mut ty = record;
        for suffix in rest {
            let Suffix::Field(field) = suffix else {
                break;
            };
            let TypeKind::Record(fields) = self.types.kind(ty) else {
                return None;
            };
            let name = field.name()?;
            ty = fields
                .iter()
                .find(|found| found.name() == name.text())?
                .ty();
        }
        Some(ty)
    }

    /// The first field, by name, of a record with `fields` whose type has no history, with the
    /// fields around it, and its type. A record holds at most 65 fields, counting those inside
    /// it, before its error, so the walk is short.
    fn field_without_history(&self, fields: &[Field]) -> Option<(String, ValueType)> {
        let mut stack: Vec<(String, Type)> = fields
            .iter()
            .rev()
            .map(|field| (String::from(field.name()), field.ty()))
            .collect();
        while let Some((path, ty)) = stack.pop() {
            match self.types.kind(ty) {
                TypeKind::Value(found) if !has_history(found) => return Some((path, found)),
                TypeKind::Record(inner) => {
                    stack.extend(inner.iter().rev().map(|field| {
                        let mut inner_path = path.clone();
                        inner_path.push('.');
                        inner_path.push_str(field.name());
                        (inner_path, field.ty())
                    }));
                }
                TypeKind::Value(_) | TypeKind::List(_) | TypeKind::Nothing | TypeKind::Unknown => {}
            }
        }
        None
    }

    /// The error for history on the declaration `of`, if it has none: a loop variable, or a name
    /// declared inside a block (GRAMMAR.md §5).
    fn declaration_error(&self, of: HistoryOf) -> Option<(Place, HistoryError)> {
        let HistoryOf::Declaration(id) = of else {
            return None;
        };
        let declaration = self.names.declaration(id)?;
        if declaration.skipped {
            return None;
        }
        if declaration.kind == DeclarationKind::LoopVariable {
            return Some((Place::Base, HistoryError::LoopVariable));
        }
        let index = usize::try_from(id.get()).ok()?;
        let keyword = self.declared_in.get(index).copied().flatten()?;
        Some((Place::Base, HistoryError::DeclaredInBlock { keyword }))
    }

    /// Comparisons with a bare `na` on one side (LANGUAGE.md §5).
    fn comparisons(&mut self, node: SyntaxNode<'a>) {
        let Some(binary) = BinaryExpr::cast(node) else {
            return;
        };
        let mut left = binary.first();
        for step in binary.steps() {
            let right = step.operand;
            if let (Some(a), Some(b), Some(operator)) =
                (left, right, step.op().and_then(comparison))
            {
                let sides = if is_bare_na(b) {
                    Some((b, a))
                } else if is_bare_na(a) {
                    Some((a, b))
                } else {
                    None
                };
                if let Some((na, other)) = sides
                    && self.can_be_na(other)
                {
                    let error = HistoryError::ComparedWithNa {
                        operator,
                        other: other.syntax().span(),
                    };
                    self.error(na.syntax().span(), error);
                }
            }
            left = right;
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

    /// Keeps `error` at `span` if it's among the first `MAX_ERRORS` in source order so far, and
    /// counts it otherwise.
    fn error(&mut self, span: Span, kind: HistoryError) {
        let error = CheckError {
            span,
            kind: CheckErrorKind::History(kind),
        };
        if self.errors.len() < MAX_ERRORS {
            self.errors.push(error);
            return;
        }
        self.more_errors = self.more_errors.saturating_add(1);
        let latest = self
            .errors
            .iter_mut()
            .max_by_key(|kept| kept.span.start)
            .filter(|kept| span.start < kept.span.start);
        if let Some(kept) = latest {
            *kept = error;
        }
    }

    /// Reports the bare reads of each `state` before its first assignment, then gives back what
    /// the walk found.
    fn finish(mut self) -> History {
        for read in core::mem::take(&mut self.early_reads) {
            let index = id_index(read.id);
            // A `state` nothing assigns keeps its initial value, so a bare read is that value.
            let Some((_, assigned)) = self.first_assignments.get(index).copied().flatten() else {
                continue;
            };
            if read.span.start >= assigned.end {
                continue;
            }
            let error = match read.compound {
                Some((operator, value, bracketed)) => HistoryError::CompoundBeforeAssignment {
                    operator,
                    value,
                    bracketed,
                },
                None => HistoryError::StateReadBeforeAssignment { assigned },
            };
            self.error(read.span, error);
        }
        self.errors.sort_by_key(|error| error.span.start);
        // A postfix expression's reads come before those inside its indexes, which the walk
        // meets later.
        self.reads.sort_by_key(|read| read.index);
        History {
            reads: self.reads,
            depths: self.depths,
            first_assignments: self
                .first_assignments
                .into_iter()
                .map(|first| first.map(|(node, _)| node))
                .collect(),
            errors: self.errors,
            more_errors: self.more_errors,
        }
    }
}

/// The value a `[…]` reads the history of.
#[derive(Clone, Copy, Debug)]
struct Operand {
    /// The postfix expression's base, such as the name in `daily.close[1]`.
    base: Span,
    /// The value itself, from the base up to `[`: `daily.close`.
    value: Span,
}

/// Where an error about a read of history points: at the name read, or at the whole read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Base,
    Read,
}

/// The keyword of a block whose parent is of kind `parent`: `if` for a branch of an `if`
/// statement, `when` and `for`. A function's body is no such block.
fn block_keyword(parent: SyntaxKind) -> Option<Keyword> {
    if parent == SyntaxKind::IfBranch || parent == SyntaxKind::ElseBranch {
        Some(Keyword::If)
    } else if parent == SyntaxKind::WhenStmt {
        Some(Keyword::When)
    } else if parent == SyntaxKind::ForStmt {
        Some(Keyword::For)
    } else {
        None
    }
}

/// The index of the declaration `id` in the tables kept by declaration.
fn id_index(id: DeclarationId) -> usize {
    usize::try_from(id.get()).unwrap_or(usize::MAX)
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

/// The operator a compound assignment applies: `+` for `+=`.
const fn compound_operator(op: AssignOp) -> Operator {
    match op {
        AssignOp::Subtract => Operator::Subtract,
        AssignOp::Multiply => Operator::Multiply,
        AssignOp::Divide => Operator::Divide,
        // `=` never reaches here; the caller handles it.
        AssignOp::Add | AssignOp::Assign | _ => Operator::Add,
    }
}

/// Whether `expr` is `na` and nothing else, in brackets or not.
fn is_bare_na(value: Expr<'_>) -> bool {
    let mut expr = value;
    loop {
        match expr {
            Expr::Paren(paren) => match paren.expr() {
                Some(inner) => expr = inner,
                None => return false,
            },
            Expr::Literal(literal) => {
                return literal
                    .token()
                    .is_some_and(|token| token.kind() == SyntaxKind::NaKw);
            }
            Expr::Binary(_)
            | Expr::Unary(_)
            | Expr::IsNa(_)
            | Expr::If(_)
            | Expr::Postfix(_)
            | Expr::Name(_)
            | Expr::Text(_)
            | _ => return false,
        }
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
