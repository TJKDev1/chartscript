//! What a constant is, and its value: the one evaluator the passes share, so they agree on what
//! counts as a constant. BUILTINS.md §2 defines a constant; [`Rule`] adds the stricter rule for
//! `tf` and `symbol:` (BUILTINS.md §11).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use chartscript_maths::{NA, add, divide, equal, multiply, negate, remainder, subtract};
use chartscript_syntax::ast::{
    AssignStmt, AstNode, BinaryOp, Expr, InputDecl, InputDefault, LetDecl, NameExpr, UnaryOp,
};
use chartscript_syntax::{Span, SyntaxKind, SyntaxNode, SyntaxTree};

use super::Folded;
use super::inputs::{Contradiction, contradiction};
use crate::builtins::BuiltinKind;
use crate::errors::{Assigned, ValueFrom};
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::walk::{Visitor, walk};
use crate::work::{Counted as _, count_steps};
use crate::written::{is_literal, plain_name};

/// What counts as a constant in a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// A loop's bounds, a length or another constant argument (BUILTINS.md §2).
    Constant,
    /// `tf` and `symbol:`: a literal or an input (BUILTINS.md §11). Arithmetic on a timeframe or a
    /// symbol is a type error, so this rule only has to turn away a `let` and a parameter.
    LiteralOrInput,
}

/// Whether an expression is a constant, and its value if it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Constness {
    Constant(FoldedValue),
    NotConstant {
        /// The `let` it reads that a statement assigns again, if that's why, for the message.
        assigned: Option<Assigned>,
    },
}

/// A constant's value, as far as the checker can work it out.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FoldedValue {
    pub(crate) value: Value,
    pub(crate) from: ValueFrom,
    /// The parameters it reads, and the `let`s it reads that read parameters, each once. It's a
    /// constant only if every call passes a constant for each (ADR 0006).
    pub(crate) reads: BTreeSet<DeclarationId>,
}

impl FoldedValue {
    /// The value as the compiler gets it.
    pub(crate) fn for_compiler(&self) -> Folded {
        if !self.reads.is_empty() {
            return Folded::Parameters;
        }
        if self.from == ValueFrom::Settings {
            return Folded::Settings;
        }
        match self.value {
            Value::Number(number) if number.is_nan() => Folded::Na,
            Value::Number(number) => Folded::Number(number),
            Value::Unknown => Folded::Written,
        }
    }
}

/// A constant's value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Value {
    /// A number: `na` is NaN, and any result that isn't finite becomes `na` (ADR 0013).
    Number(f64),
    /// Not a number, such as `1d`, or a value that depends on a parameter or a name with an error
    /// of its own.
    Unknown,
}

/// A part of a constant being folded: its value and what the value comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Part {
    value: Value,
    from: ValueFrom,
}

impl Part {
    /// A part whose value isn't known, which counts as coming from literals.
    const UNKNOWN: Self = Self {
        value: Value::Unknown,
        from: ValueFrom::Literals,
    };
}

/// A step of a fold, which keeps an explicit stack so brackets nested to the limit need no deep
/// native stack.
enum Task<'a> {
    Fold(Expr<'a>),
    Negate,
    Apply(BinaryOp),
}

/// Works out whether expressions are constants, and their values.
pub(crate) struct Folder<'a> {
    tree: &'a SyntaxTree,
    names: &'a Names,
    /// Each `let` that holds a constant and that nothing assigns again, and its value.
    lets: BTreeMap<DeclarationId, FoldedValue>,
    /// Each of those `let`s whose value is just the name of an input or a parameter, directly or
    /// through other such `let`s, and that input or parameter.
    aliases: BTreeMap<DeclarationId, DeclarationId>,
    /// Each input and its value with its default, or `None` if its default is a series.
    inputs: BTreeMap<DeclarationId, Option<Part>>,
    /// Each input that contradicts itself, and how. Its value isn't known, so the one mistake
    /// gives one error.
    contradictions: BTreeMap<DeclarationId, Contradiction>,
    /// Each declaration a statement assigns after it's declared, and the first such statement.
    assigned: BTreeMap<DeclarationId, Span>,
}

impl<'a> Folder<'a> {
    /// A folder for `tree`, which works out the constant each `let` and input holds first. A
    /// `let` or an input only reads names declared above it, so one pass in source order finds
    /// each name's value before its first read, with no recursion.
    pub(crate) fn new(tree: &'a SyntaxTree, names: &'a Names) -> Self {
        let mut folder = Self {
            tree,
            names,
            lets: BTreeMap::new(),
            aliases: BTreeMap::new(),
            inputs: BTreeMap::new(),
            contradictions: BTreeMap::new(),
            assigned: BTreeMap::new(),
        };
        let declarations = folder.find_assignments();
        for node in declarations.into_iter().counted() {
            if let Some(input) = InputDecl::cast(node) {
                folder.note_input(input);
            } else if let Some(declaration) = LetDecl::cast(node) {
                folder.note_let(declaration);
            }
        }
        folder
    }

    /// Notes every declaration a statement assigns, and returns each `let` and input, in source
    /// order.
    fn find_assignments(&mut self) -> Vec<SyntaxNode<'a>> {
        let mut found = Assignments {
            names: self.names,
            assigned: BTreeMap::new(),
            declarations: Vec::new(),
        };
        walk(self.tree.root(), &mut found);
        self.assigned = found.assigned;
        found.declarations
    }

    /// Notes the value the input `input` has with its default.
    fn note_input(&mut self, input: InputDecl<'a>) {
        let Some(id) = self.names.declared_by(input.syntax().id()) else {
            return;
        };
        let mut part = self.input(input);
        if let Some(found) = contradiction(input, |value| self.number(value)) {
            self.contradictions.insert(id, found);
            part = part.map(|settings| Part {
                value: Value::Unknown,
                ..settings
            });
        }
        self.inputs.insert(id, part);
    }

    /// Notes the constant a `let` holds, if it holds one and nothing assigns it again.
    fn note_let(&mut self, declaration: LetDecl<'a>) {
        let Some(id) = self.names.declared_by(declaration.syntax().id()) else {
            return;
        };
        let Some(value) = declaration.value() else {
            return;
        };
        if self.assigned.contains_key(&id) {
            return;
        }
        if let Constness::Constant(folded) = self.fold(value, Rule::Constant) {
            if let Some(named) = self.named(value) {
                self.aliases.insert(id, named);
            }
            self.lets.insert(id, folded);
        }
    }

    /// How the input `id` contradicts itself, if it does.
    pub(super) fn contradiction(&self, id: DeclarationId) -> Option<Contradiction> {
        self.contradictions.get(&id).copied()
    }

    /// The number that `value`, a part of an input, is. `None` for one that isn't written out, such
    /// as `na` or a name, which has the type checker's error (LANGUAGE.md §6).
    pub(super) fn number(&self, value: Expr<'a>) -> Option<f64> {
        if !is_literal(value) {
            return None;
        }
        match self.fold(value, Rule::Constant) {
            Constness::Constant(FoldedValue {
                value: Value::Number(number),
                ..
            }) => Some(number),
            Constness::Constant(_) | Constness::NotConstant { .. } => None,
        }
    }

    /// The constant the `let` `id` holds, if it holds one.
    #[cfg_attr(test, track_caller)]
    pub(crate) fn held(&self, id: DeclarationId) -> Option<&FoldedValue> {
        count_steps(1);
        self.lets.get(&id)
    }

    /// The input or the parameter `expr` names, in brackets or not, directly or through `let`s
    /// that hold it, as in `let k = n`.
    #[cfg_attr(test, track_caller)]
    pub(crate) fn named(&self, expr: Expr<'a>) -> Option<DeclarationId> {
        count_steps(1);
        let name = plain_name(expr)?;
        let Some(Resolution::Declared(id)) = self.names.resolution(name.syntax().id()) else {
            return None;
        };
        let declaration = self.names.declaration(id)?;
        if declaration.skipped {
            return None;
        }
        match declaration.kind {
            DeclarationKind::Input | DeclarationKind::Parameter => Some(id),
            DeclarationKind::Let => self.aliases.get(&id).copied(),
            DeclarationKind::State
            | DeclarationKind::Function
            | DeclarationKind::LoopVariable
            | DeclarationKind::Library => None,
        }
    }

    /// Whether `expr` is a constant by `rule`, and its value if it is.
    pub(crate) fn fold(&self, expr: Expr<'a>, rule: Rule) -> Constness {
        let mut tasks = Vec::from([Task::Fold(expr)]);
        let mut parts: Vec<Part> = Vec::new();
        let mut reads = BTreeSet::new();
        while let Some(task) = tasks.pop() {
            count_steps(1);
            let part = match task {
                Task::Fold(found) => match self.fold_one(found, rule, &mut tasks, &mut reads) {
                    Ok(Some(part)) => part,
                    Ok(None) => continue,
                    Err(assigned) => return Constness::NotConstant { assigned },
                },
                Task::Negate => {
                    let operand = parts.pop().unwrap_or(Part::UNKNOWN);
                    Part {
                        value: negated(operand.value),
                        from: operand.from,
                    }
                }
                Task::Apply(op) => {
                    let right = parts.pop().unwrap_or(Part::UNKNOWN);
                    let left = parts.pop().unwrap_or(Part::UNKNOWN);
                    Part {
                        value: apply(op, left.value, right.value),
                        from: left.from.max(right.from),
                    }
                }
            };
            parts.push(part);
        }
        let Part { value, from } = parts.pop().unwrap_or(Part::UNKNOWN);
        Constness::Constant(FoldedValue { value, from, reads })
    }

    /// Folds `expr` itself, or pushes the steps that fold its parts and gives `None`. An error
    /// means it isn't a constant, with the `let` assigned again that's why, if that's why.
    fn fold_one(
        &self,
        expr: Expr<'a>,
        rule: Rule,
        tasks: &mut Vec<Task<'a>>,
        reads: &mut BTreeSet<DeclarationId>,
    ) -> Result<Option<Part>, Option<Assigned>> {
        match expr {
            Expr::Literal(literal) => {
                let written = literal.token();
                count_steps(written.map_or(0, |token| token.text().len()));
                let value = match written {
                    Some(token) if token.kind() == SyntaxKind::NaKw => Value::Number(NA),
                    _ => literal.number().map_or(Value::Unknown, Value::Number),
                };
                Ok(Some(Part {
                    value,
                    from: ValueFrom::Literals,
                }))
            }
            Expr::Paren(paren) => match paren.expr() {
                Some(inner) => {
                    tasks.push(Task::Fold(inner));
                    Ok(None)
                }
                // A syntax error, which has its own.
                None => Ok(Some(Part::UNKNOWN)),
            },
            Expr::Unary(unary) if unary.op() == Some(UnaryOp::Negate) => {
                tasks.push(Task::Negate);
                match unary.operand() {
                    Some(operand) => tasks.push(Task::Fold(operand)),
                    None => return Ok(Some(Part::UNKNOWN)),
                }
                Ok(None)
            }
            Expr::Binary(binary) => {
                let steps: Vec<_> = binary.steps().counted().collect();
                let arithmetic_ops: Option<Vec<BinaryOp>> = steps
                    .iter()
                    .map(|step| step.op().filter(|op| is_arithmetic(*op)))
                    .collect();
                let (Some(ops), Some(first)) = (arithmetic_ops, binary.first()) else {
                    return Err(None);
                };
                for (step, op) in steps.iter().zip(ops).rev() {
                    tasks.push(Task::Apply(op));
                    let Some(operand) = step.operand else {
                        return Ok(Some(Part::UNKNOWN));
                    };
                    tasks.push(Task::Fold(operand));
                }
                tasks.push(Task::Fold(first));
                Ok(None)
            }
            Expr::Name(name) => self.name(name, rule, reads).map(Some),
            Expr::Unary(_) | Expr::IsNa(_) | Expr::If(_) | Expr::Postfix(_) | Expr::Text(_) | _ => {
                Err(None)
            }
        }
    }

    /// The value of the name `name` if it's a constant by `rule`, adding the parameters it
    /// depends on to `reads`. A name with an error of its own counts as one, so it gets no second
    /// error.
    fn name(
        &self,
        name: NameExpr<'a>,
        rule: Rule,
        reads: &mut BTreeSet<DeclarationId>,
    ) -> Result<Part, Option<Assigned>> {
        let id = match self.names.resolution(name.syntax().id()) {
            Some(Resolution::Declared(id)) => id,
            Some(Resolution::Builtin(builtin)) => {
                let constant = matches!(builtin.kind, BuiltinKind::Constant(_));
                return constant.then_some(Part::UNKNOWN).ok_or(None);
            }
            Some(Resolution::Unresolved) | None => return Ok(Part::UNKNOWN),
        };
        let Some(declaration) = self.names.declaration(id) else {
            return Err(None);
        };
        if declaration.skipped {
            return Ok(Part::UNKNOWN);
        }
        match declaration.kind {
            // An input below this read has an error of its own.
            DeclarationKind::Input => self.inputs.get(&id).copied().map_or(
                Ok(Part {
                    value: Value::Unknown,
                    from: ValueFrom::Settings,
                }),
                |part| part.ok_or(None),
            ),
            DeclarationKind::Parameter if rule == Rule::Constant => {
                reads.insert(id);
                Ok(Part::UNKNOWN)
            }
            DeclarationKind::Let if rule == Rule::Constant => {
                let Some(held) = self.lets.get(&id) else {
                    let assigned = self.assigned.get(&id).map(|at| Assigned {
                        name: name.syntax().span(),
                        at: *at,
                    });
                    return Err(assigned);
                };
                if !held.reads.is_empty() {
                    reads.insert(id);
                }
                Ok(Part {
                    value: held.value,
                    from: held.from,
                })
            }
            DeclarationKind::Parameter
            | DeclarationKind::Let
            | DeclarationKind::State
            | DeclarationKind::Function
            | DeclarationKind::LoopVariable
            | DeclarationKind::Library => Err(None),
        }
    }

    /// The value of the input `input` with its default, or `None` if its default is a series,
    /// such as `close`, a column the user picks and not a constant (BUILTINS.md §11).
    fn input(&self, input: InputDecl<'a>) -> Option<Part> {
        let settings = |value| Part {
            value,
            from: ValueFrom::Settings,
        };
        let Some(default) = input.default().and_then(InputDefault::value) else {
            return Some(settings(Value::Unknown));
        };
        if let Some(name) = plain_name(default)
            && let Some(Resolution::Builtin(builtin)) = self.names.resolution(name.syntax().id())
            && builtin.kind == BuiltinKind::Value
        {
            return None;
        }
        // A default is written out (LANGUAGE.md §6); one that isn't has an error of its own.
        let value = match self.fold(default, Rule::Constant) {
            Constness::Constant(folded) => folded.value,
            Constness::NotConstant { .. } => Value::Unknown,
        };
        Some(settings(value))
    }
}

/// The walk that finds each `let` and input, and what's assigned.
struct Assignments<'a> {
    names: &'a Names,
    /// Each declaration a statement assigns, and the first such statement.
    assigned: BTreeMap<DeclarationId, Span>,
    /// Each `let` and input, in source order.
    declarations: Vec<SyntaxNode<'a>>,
}

impl<'a> Visitor<'a> for Assignments<'a> {
    /// Walks into statements with a syntax error too. A name in one never resolved, so it assigns
    /// nothing here, and what it declares has a value no pass asks for.
    fn enter(&mut self, node: SyntaxNode<'a>, _parent: SyntaxNode<'a>) -> bool {
        if matches!(node.kind(), SyntaxKind::LetDecl | SyntaxKind::InputDecl) {
            self.declarations.push(node);
        } else if let Some(statement) = AssignStmt::cast(node)
            && let Some(name) = assigned_name(statement)
            && let Some(Resolution::Declared(id)) = self.names.resolution(name.syntax().id())
        {
            self.assigned.entry(id).or_insert(statement.syntax().span());
        }
        true
    }

    fn leave(&mut self, _node: SyntaxNode<'a>) {}
}

/// The name `statement` assigns: a field or an item is assigned through the name it's read
/// from.
pub(crate) fn assigned_name(statement: AssignStmt<'_>) -> Option<NameExpr<'_>> {
    let target = statement.target()?;
    let read_from = if let Expr::Postfix(postfix) = target {
        postfix.base()?
    } else {
        target
    };
    plain_name(read_from)
}

/// `-value`.
fn negated(value: Value) -> Value {
    match value {
        Value::Number(number) => Value::Number(negate(number)),
        Value::Unknown => Value::Unknown,
    }
}

/// `left op right`, worked out with the functions the VM runs with, so a constant has the bits the VM would give it
/// (ADR 0013).
fn apply(op: BinaryOp, left: Value, right: Value) -> Value {
    let (Value::Number(a), Value::Number(b)) = (left, right) else {
        return Value::Unknown;
    };
    let result = match op {
        BinaryOp::Add => add(a, b),
        BinaryOp::Subtract => subtract(a, b),
        BinaryOp::Multiply => multiply(a, b),
        BinaryOp::Divide => divide(a, b),
        BinaryOp::Mod => remainder(a, b),
        BinaryOp::Or
        | BinaryOp::And
        | BinaryOp::Coalesce
        | BinaryOp::Equal
        | BinaryOp::NotEqual
        | BinaryOp::Less
        | BinaryOp::LessOrEqual
        | BinaryOp::Greater
        | BinaryOp::GreaterOrEqual
        | _ => return Value::Unknown,
    };
    Value::Number(result)
}

/// Whether `op` is arithmetic, which keeps a constant a constant (BUILTINS.md §2).
pub(crate) const fn is_arithmetic(op: BinaryOp) -> bool {
    match op {
        BinaryOp::Add
        | BinaryOp::Subtract
        | BinaryOp::Multiply
        | BinaryOp::Divide
        | BinaryOp::Mod => true,
        BinaryOp::Or
        | BinaryOp::And
        | BinaryOp::Coalesce
        | BinaryOp::Equal
        | BinaryOp::NotEqual
        | BinaryOp::Less
        | BinaryOp::LessOrEqual
        | BinaryOp::Greater
        | BinaryOp::GreaterOrEqual
        | _ => false,
    }
}

/// Whether `value` is a whole number: finite, with nothing after the point.
pub(crate) fn is_whole(value: f64) -> bool {
    equal(remainder(value, 1.0), 0.0)
}

/// How far a constant's value may be from one a place takes for a message to say it's off by
/// rounding, in place of its digits, such as `3.0000000000000004`. The value is still refused.
pub(crate) const ROUNDING: f64 = 1e-9;

/// Whether `value`, which isn't whole, is within [`ROUNDING`] of a whole number, as `0.1 * 3 * 10`
/// is.
pub(crate) fn is_nearly_whole(value: f64) -> bool {
    let fraction = remainder(value, 1.0).abs();
    value.is_finite() && !(ROUNDING..=1.0 - ROUNDING).contains(&fraction)
}

#[cfg(test)]
mod tests {
    use chartscript_maths::NA;
    use chartscript_syntax::ast::BinaryOp;

    use super::{Value, apply, negated};

    fn bits(value: Value) -> Option<u64> {
        match value {
            Value::Number(number) => Some(number.to_bits()),
            Value::Unknown => None,
        }
    }

    /// ADR 0013: a result that isn't finite is `na`, and there's one `na`, with one set of bits.
    #[test]
    fn folding_gives_the_bits_the_vm_would() {
        for (op, left, right, result) in [
            (BinaryOp::Add, 0.1, 0.2, 0.300_000_000_000_000_04),
            (BinaryOp::Subtract, 0.3, 0.1, 0.199_999_999_999_999_98),
            (BinaryOp::Multiply, 0.1, 3.0, 0.300_000_000_000_000_04),
            (BinaryOp::Divide, 1.0, 3.0, 0.333_333_333_333_333_3),
            (BinaryOp::Mod, -7.5, 2.0, -1.5),
            (BinaryOp::Mod, -4.0, 2.0, -0.0),
            (BinaryOp::Add, f64::MAX, f64::MAX, NA),
            (BinaryOp::Subtract, f64::MIN, f64::MAX, NA),
            (BinaryOp::Multiply, f64::MAX, -2.0, NA),
            (BinaryOp::Divide, -1.0, 0.0, NA),
            (BinaryOp::Mod, 1.0, 0.0, NA),
            (BinaryOp::Add, -NA, 1.0, NA),
        ] {
            let folded = apply(op, Value::Number(left), Value::Number(right));
            assert_eq!(
                bits(folded),
                Some(result.to_bits()),
                "{left} {op:?} {right}"
            );
        }
        for (number, result) in [(1.5, -1.5), (0.0, -0.0), (NA, NA)] {
            assert_eq!(
                bits(negated(Value::Number(number))),
                Some(result.to_bits()),
                "-{number}"
            );
        }
    }
}
