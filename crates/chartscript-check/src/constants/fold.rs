//! What a constant is, and its value: the one evaluator the passes share, so they agree on what
//! counts as a constant (BUILTINS.md §2, LANGUAGE.md §9, ADR 0006).

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AstNode, BinaryOp, Expr, InputDecl, InputDefault, NameExpr, UnaryOp,
};
use chartscript_syntax::{NodeId, SyntaxKind, SyntaxTree};

use crate::builtins::BuiltinKind;
use crate::names::{DeclarationId, DeclarationKind, Names, Resolution};
use crate::written::plain_name;

/// What counts as a constant in a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    /// A loop's bounds: a literal, an input whose default isn't a series, a parameter, or
    /// arithmetic on them. A `let` isn't one (LANGUAGE.md §9).
    LoopBound,
    /// A length or another constant argument: a loop bound's constants, and a `let` that holds
    /// one and that nothing assigns again (BUILTINS.md §2).
    Constant,
    /// `tf` and `symbol:`: a literal or an input (BUILTINS.md §11). Arithmetic on a timeframe or a
    /// symbol is a type error, so this rule only has to turn away a `let` and a parameter.
    LiteralOrInput,
}

/// Whether an expression is a constant, and its value if it is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Constness {
    Constant(FoldedValue),
    NotConstant,
}

/// A constant's value, as far as the checker can work it out.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FoldedValue {
    pub(crate) value: Value,
    pub(crate) origin: Origin,
    /// The parameters it reads, and the `let`s it reads that read parameters, each once. It's a
    /// constant only if every call passes a constant for each (ADR 0006).
    pub(crate) reads: BTreeSet<DeclarationId>,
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

/// What a constant's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Origin {
    /// Literals alone, so it's the same for every setting.
    Literals,
    /// Inputs too, so its value here is the one the inputs' defaults give.
    Settings,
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
}

impl<'a> Folder<'a> {
    pub(crate) const fn new(tree: &'a SyntaxTree, names: &'a Names) -> Self {
        Self {
            tree,
            names,
            lets: BTreeMap::new(),
        }
    }

    /// Notes that the `let` `id` holds the constant `folded`, and nothing assigns it again.
    pub(crate) fn hold(&mut self, id: DeclarationId, folded: FoldedValue) {
        self.lets.insert(id, folded);
    }

    /// The constant the `let` `id` holds, if it holds one.
    pub(crate) fn held(&self, id: DeclarationId) -> Option<&FoldedValue> {
        self.lets.get(&id)
    }

    /// Whether `expr` is a constant by `rule`, and its value if it is.
    pub(crate) fn fold(&self, expr: Expr<'a>, rule: Rule) -> Constness {
        let mut tasks = Vec::from([Task::Fold(expr)]);
        let mut values: Vec<(Value, Origin)> = Vec::new();
        let mut reads = BTreeSet::new();
        while let Some(task) = tasks.pop() {
            let folded = match task {
                Task::Fold(found) => match self.fold_one(found, rule, &mut tasks, &mut reads) {
                    Step::Value(value, origin) => (value, origin),
                    Step::Pushed => continue,
                    Step::NotConstant => return Constness::NotConstant,
                },
                Task::Negate => {
                    let (value, origin) =
                        values.pop().unwrap_or((Value::Unknown, Origin::Literals));
                    (negate(value), origin)
                }
                Task::Apply(op) => {
                    let right = values.pop().unwrap_or((Value::Unknown, Origin::Literals));
                    let left = values.pop().unwrap_or((Value::Unknown, Origin::Literals));
                    (apply(op, left.0, right.0), left.1.max(right.1))
                }
            };
            values.push(folded);
        }
        let (value, origin) = values.pop().unwrap_or((Value::Unknown, Origin::Literals));
        Constness::Constant(FoldedValue {
            value,
            origin,
            reads,
        })
    }

    /// Folds `expr` itself, or pushes the steps that fold its parts.
    fn fold_one(
        &self,
        expr: Expr<'a>,
        rule: Rule,
        tasks: &mut Vec<Task<'a>>,
        reads: &mut BTreeSet<DeclarationId>,
    ) -> Step {
        match expr {
            Expr::Literal(literal) => {
                let value = match literal.token() {
                    Some(token) if token.kind() == SyntaxKind::NaKw => Value::Number(f64::NAN),
                    _ => literal.number().map_or(Value::Unknown, Value::Number),
                };
                Step::Value(value, Origin::Literals)
            }
            Expr::Paren(paren) => match paren.expr() {
                Some(inner) => {
                    tasks.push(Task::Fold(inner));
                    Step::Pushed
                }
                // A syntax error, which has its own.
                None => Step::Value(Value::Unknown, Origin::Literals),
            },
            Expr::Unary(unary) if unary.op() == Some(UnaryOp::Negate) => {
                tasks.push(Task::Negate);
                match unary.operand() {
                    Some(operand) => tasks.push(Task::Fold(operand)),
                    None => return Step::Value(Value::Unknown, Origin::Literals),
                }
                Step::Pushed
            }
            Expr::Binary(binary) => {
                let steps: Vec<_> = binary.steps().collect();
                let arithmetic_ops: Option<Vec<BinaryOp>> = steps
                    .iter()
                    .map(|step| step.op().filter(|op| is_arithmetic(*op)))
                    .collect();
                let (Some(ops), Some(first)) = (arithmetic_ops, binary.first()) else {
                    return Step::NotConstant;
                };
                for (step, op) in steps.iter().zip(ops).rev() {
                    tasks.push(Task::Apply(op));
                    let Some(operand) = step.operand else {
                        return Step::Value(Value::Unknown, Origin::Literals);
                    };
                    tasks.push(Task::Fold(operand));
                }
                tasks.push(Task::Fold(first));
                Step::Pushed
            }
            Expr::Name(name) => match self.name(name, rule, reads) {
                Some((value, origin)) => Step::Value(value, origin),
                None => Step::NotConstant,
            },
            Expr::Unary(_) | Expr::IsNa(_) | Expr::If(_) | Expr::Postfix(_) | Expr::Text(_) | _ => {
                Step::NotConstant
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
    ) -> Option<(Value, Origin)> {
        let id = match self.names.resolution(name.syntax().id()) {
            Some(Resolution::Declared(id)) => id,
            Some(Resolution::Builtin(builtin)) => {
                let constant = matches!(builtin.kind, BuiltinKind::Constant(_));
                return constant.then_some((Value::Unknown, Origin::Literals));
            }
            Some(Resolution::Unresolved) | None => return Some((Value::Unknown, Origin::Literals)),
        };
        let declaration = self.names.declaration(id)?;
        if declaration.skipped {
            return Some((Value::Unknown, Origin::Literals));
        }
        match declaration.kind {
            DeclarationKind::Input => self.input(declaration.node),
            DeclarationKind::Parameter if rule != Rule::LiteralOrInput => {
                reads.insert(id);
                Some((Value::Unknown, Origin::Literals))
            }
            DeclarationKind::Let if rule == Rule::Constant => {
                let held = self.lets.get(&id)?;
                if !held.reads.is_empty() {
                    reads.insert(id);
                }
                Some((held.value, held.origin))
            }
            DeclarationKind::Parameter
            | DeclarationKind::Let
            | DeclarationKind::State
            | DeclarationKind::Function
            | DeclarationKind::LoopVariable
            | DeclarationKind::Library => None,
        }
    }

    /// The value of the input `node` with its default, unless its default is a series, such as
    /// `close`, a column the user picks and not a constant (BUILTINS.md §11).
    fn input(&self, node: NodeId) -> Option<(Value, Origin)> {
        let written = self
            .tree
            .node(node)
            .and_then(InputDecl::cast)
            .and_then(InputDecl::default)
            .and_then(InputDefault::value);
        let Some(default) = written else {
            return Some((Value::Unknown, Origin::Settings));
        };
        if let Some(name) = plain_name(default)
            && let Some(Resolution::Builtin(builtin)) = self.names.resolution(name.syntax().id())
            && builtin.kind == BuiltinKind::Value
        {
            return None;
        }
        // An input's default is written out (LANGUAGE.md §6), so it reads no name to fold.
        let value = match self.fold(default, Rule::LoopBound) {
            Constness::Constant(folded) => folded.value,
            Constness::NotConstant => Value::Unknown,
        };
        Some((value, Origin::Settings))
    }
}

/// What folding one expression did.
enum Step {
    /// It's a constant with this value.
    Value(Value, Origin),
    /// It pushed the steps that fold its parts.
    Pushed,
    NotConstant,
}

/// `-value`.
fn negate(value: Value) -> Value {
    match value {
        Value::Number(number) => Value::Number(-number),
        Value::Unknown => Value::Unknown,
    }
}

/// `left op right`, `na` for a result that isn't finite (ADR 0013).
fn apply(op: BinaryOp, left: Value, right: Value) -> Value {
    let (Value::Number(a), Value::Number(b)) = (left, right) else {
        return Value::Unknown;
    };
    let result = match op {
        BinaryOp::Add => a + b,
        BinaryOp::Subtract => a - b,
        BinaryOp::Multiply => a * b,
        BinaryOp::Divide => a / b,
        // The remainder with the sign of the left side, as `mod` is (LANGUAGE.md §7).
        BinaryOp::Mod => a % b,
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
    Value::Number(if result.is_finite() { result } else { f64::NAN })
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
    value.is_finite() && value % 1.0 == 0.0
}
