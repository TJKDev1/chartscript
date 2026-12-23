//! A script worked out straight from its syntax tree, one bar after another, to compare the VM with.
//!
//! It's written from LANGUAGE.md and shares no code with the compiler or the VM: it keeps every value
//! of every bar, looks names up by their text, and counts units as it goes (LANGUAGE.md §8). It
//! covers what the generator writes, and panics on anything else.

#![expect(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_lines,
    reason = "it covers what the generator writes, one arm for each construct, and panics on the rest"
)]

extern crate alloc;

use alloc::collections::BTreeMap;
use core::cmp::Ordering;

use chartscript_maths::{RangeEnd, range_passes, round};
use chartscript_syntax::ast::{
    AssignOp, AstNode, BinaryOp, Block, Expr, FnBody, FnDecl, IfStmt, Item, PostfixExpr, Script,
    Stmt, Suffix, UnaryOp,
};
use chartscript_syntax::{SyntaxKind, SyntaxTree};
use chartscript_vm::{Bars, UNITS_PER_RUN};

/// A value. `na` is NaN.
#[derive(Clone, Debug)]
pub(crate) enum Value {
    Num(f64),
    Bool(bool),
    Record(BTreeMap<String, Value>),
}

impl Value {
    fn num(&self) -> f64 {
        match self {
            Self::Num(number) => *number,
            Self::Bool(_) | Self::Record(_) => panic!("{self:?} isn't a number"),
        }
    }

    fn bool(&self) -> bool {
        match self {
            Self::Bool(value) => *value,
            Self::Num(_) | Self::Record(_) => panic!("{self:?} isn't a bool"),
        }
    }

    /// How many values it holds, for the price of a copy.
    fn size(&self) -> u32 {
        match self {
            Self::Num(_) | Self::Bool(_) => 1,
            Self::Record(fields) => fields.values().map(Self::size).sum(),
        }
    }

    /// The value of its type before the data (ADR 0005).
    fn empty(&self) -> Self {
        match self {
            Self::Num(_) => Self::Num(f64::NAN),
            Self::Bool(_) => Self::Bool(false),
            Self::Record(fields) => {
                let empty = |(name, value): (&String, &Self)| (name.clone(), value.empty());
                Self::Record(fields.iter().map(empty).collect())
            }
        }
    }

    fn field(&self, name: &str) -> &Self {
        match self {
            Self::Record(fields) => &fields[name],
            Self::Num(_) | Self::Bool(_) => panic!("{self:?} has no field `{name}`"),
        }
    }
}

/// Where a call or a name is: the calls and passes that lead there, and then the name or the read.
type Path = String;

pub(crate) struct Reference<'a> {
    tree: &'a SyntaxTree,
    bars: Bars<'a>,
    row: usize,
    /// The value of each name and computed read on every closed bar.
    kept: BTreeMap<Path, Vec<Value>>,
    /// The same on this bar.
    now: BTreeMap<Path, Value>,
    /// The first value of each `state`.
    initial: BTreeMap<Path, Value>,
    units: u32,
}

/// The names of the script's own code or of one call.
struct Frame {
    path: Path,
    names: BTreeMap<String, Value>,
    states: Vec<String>,
}

/// A read of history.
struct Read<'n> {
    /// The name it reads, if it isn't of a computed value.
    name: Option<&'n str>,
    /// The fields between the name and the index.
    fields: &'n [String],
    back: f64,
    /// Which of the script's reads it is.
    node: String,
}

impl Read<'_> {
    fn field_of(&self, value: &Value) -> Value {
        let fields = self.fields.iter();
        fields.fold(value.clone(), |found, field| found.field(field).clone())
    }
}

/// Whether a statement went on to the next.
enum Flow {
    Next,
    Return(Value),
}

impl<'a> Reference<'a> {
    pub(crate) fn new(tree: &'a SyntaxTree, bars: Bars<'a>) -> Self {
        Self {
            tree,
            bars,
            row: 0,
            kept: BTreeMap::new(),
            now: BTreeMap::new(),
            initial: BTreeMap::new(),
            units: 0,
        }
    }

    /// Runs the next bar's final pass, and gives the script's own names outside its blocks and the
    /// units used, without the price of what's kept.
    pub(crate) fn close_bar(&mut self) -> (BTreeMap<String, Value>, u32) {
        self.units = 0;
        let script = Script::cast(self.tree.root()).unwrap();
        let mut frame = Frame {
            path: Path::new(),
            names: BTreeMap::new(),
            states: Vec::new(),
        };
        for item in script.items() {
            match item {
                Item::Input(input) => {
                    let name = input.name().unwrap().text().to_owned();
                    let value = self.eval(input.default().unwrap().value().unwrap(), &mut frame);
                    frame.names.insert(name, value);
                }
                Item::Stmt(statement) => {
                    self.statement(statement, &mut frame);
                }
                _ => {}
            }
        }
        let names = frame.names.clone();
        self.keep_names(&frame);
        for (path, value) in core::mem::take(&mut self.now) {
            self.kept.entry(path).or_default().push(value);
        }
        self.row = self.row.strict_add(1);
        (names, self.units)
    }

    /// Notes what the names of `frame` hold at its end, as this bar's values.
    fn keep_names(&mut self, frame: &Frame) {
        for (name, value) in &frame.names {
            self.now
                .insert(format!("{}/{name}", frame.path), value.clone());
        }
    }

    fn block(&mut self, block: Block<'a>, frame: &mut Frame) -> Flow {
        for statement in block.statements() {
            if let Flow::Return(value) = self.statement(statement, frame) {
                return Flow::Return(value);
            }
        }
        Flow::Next
    }

    /// Pays for an operation that gives `value`: 1, and 1 for every 8 values it copies.
    fn pay_for(&mut self, value: &Value) {
        self.units = self
            .units
            .strict_add(1)
            .strict_add(value.size().strict_div(8));
    }

    fn statement(&mut self, statement: Stmt<'a>, frame: &mut Frame) -> Flow {
        match statement {
            Stmt::Let(declaration) => {
                let value = self.eval(declaration.value().unwrap(), frame);
                self.pay_for(&value);
                let name = declaration.name().unwrap().text().to_owned();
                frame.names.insert(name, value);
            }
            Stmt::State(declaration) => {
                let first = self.eval(declaration.value().unwrap(), frame);
                self.pay_for(&first);
                let name = declaration.name().unwrap().text().to_owned();
                let path = format!("{}/{name}", frame.path);
                let last = self
                    .kept
                    .get(&path)
                    .and_then(|values| values.last())
                    .cloned();
                let value = last.unwrap_or_else(|| {
                    self.initial.insert(path, first.clone());
                    first
                });
                frame.states.push(name.clone());
                frame.names.insert(name, value);
            }
            Stmt::Assign(assignment) => {
                let value = self.eval(assignment.value().unwrap(), frame);
                self.pay_for(&value);
                let Some(Expr::Name(target)) = assignment.target() else {
                    panic!("a name is assigned");
                };
                let name = target.name().unwrap().text();
                let place = frame.names.get_mut(name).unwrap();
                let op = match assignment.op().unwrap() {
                    AssignOp::Assign => {
                        *place = value;
                        return Flow::Next;
                    }
                    AssignOp::Add => BinaryOp::Add,
                    AssignOp::Subtract => BinaryOp::Subtract,
                    AssignOp::Multiply => BinaryOp::Multiply,
                    AssignOp::Divide => BinaryOp::Divide,
                    _ => panic!("an operator"),
                };
                *place = Value::Num(arithmetic(op, place.num(), value.num()));
            }
            Stmt::If(choice) => return self.if_statement(choice, frame),
            Stmt::For(repeated) => {
                let from = self.eval(repeated.range_start().unwrap(), frame).num();
                let to = self.eval(repeated.range_end().unwrap(), frame).num();
                self.units = self.units.strict_add(1);
                let included =
                    repeated.range_operator().unwrap().kind() == SyntaxKind::DotDotEquals;
                let name = repeated.variable().unwrap().text().to_owned();
                let outer = frame.path.clone();
                let end = if included {
                    RangeEnd::Included
                } else {
                    RangeEnd::Excluded
                };
                for pass in 0..range_passes(from, to, end) {
                    // The fuel ends a huge loop.
                    if self.units > UNITS_PER_RUN {
                        break;
                    }
                    self.units = self.units.strict_add(1);
                    frame.path = format!("{outer}#{pass}");
                    let value = finite(from + f64::from(pass));
                    frame.names.insert(name.clone(), Value::Num(value));
                    let flow = self.block(repeated.block().unwrap(), frame);
                    frame.path.clone_from(&outer);
                    if let Flow::Return(returned) = flow {
                        return Flow::Return(returned);
                    }
                }
            }
            Stmt::Return(returned) => {
                let value = self.eval(returned.value().unwrap(), frame);
                self.pay_for(&value);
                return Flow::Return(value);
            }
            _ => panic!(
                "the generator doesn't write {:?}",
                statement.syntax().text()
            ),
        }
        Flow::Next
    }

    fn if_statement(&mut self, choice: IfStmt<'a>, frame: &mut Frame) -> Flow {
        for branch in choice.branches() {
            let holds = self.eval(branch.condition().unwrap(), frame).bool();
            self.units = self.units.strict_add(1);
            if holds {
                return self.block(branch.block().unwrap(), frame);
            }
        }
        choice.else_branch().map_or(Flow::Next, |otherwise| {
            self.block(otherwise.block().unwrap(), frame)
        })
    }

    fn eval(&mut self, expr: Expr<'a>, frame: &mut Frame) -> Value {
        match expr {
            Expr::Paren(inner) => self.eval(inner.expr().unwrap(), frame),
            Expr::Literal(literal) => match literal.token().unwrap().text() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                "na" => Value::Num(f64::NAN),
                _ => Value::Num(literal.number().unwrap()),
            },
            Expr::Name(name) => self.name(name.name().unwrap().text(), frame),
            Expr::Unary(unary) => {
                let value = self.eval(unary.operand().unwrap(), frame);
                self.units = self.units.strict_add(1);
                if unary.op() == Some(UnaryOp::Not) {
                    Value::Bool(!value.bool())
                } else {
                    Value::Num(-value.num())
                }
            }
            Expr::IsNa(test) => {
                let value = self.eval(test.operand().unwrap(), frame).num();
                self.units = self.units.strict_add(1);
                Value::Bool(value.is_nan() != test.is_negated())
            }
            Expr::Binary(chain) => {
                let mut left = self.eval(chain.first().unwrap(), frame);
                for step in chain.steps() {
                    let right = step.operand.unwrap();
                    self.units = self.units.strict_add(1);
                    left = match step.op().unwrap() {
                        BinaryOp::And if !left.bool() => Value::Bool(false),
                        BinaryOp::Or if left.bool() => Value::Bool(true),
                        BinaryOp::And | BinaryOp::Or => self.eval(right, frame),
                        op => {
                            let value = self.eval(right, frame);
                            operator(op, &left, &value)
                        }
                    };
                }
                left
            }
            Expr::If(choice) => {
                for branch in choice.branches() {
                    let holds = self.eval(branch.condition().unwrap(), frame).bool();
                    // Every branch gives a value of one size, so what this one costs is known.
                    let units = self.units;
                    let value = self.eval(branch.value().unwrap(), frame);
                    if holds {
                        self.pay_for(&value);
                        return value;
                    }
                    self.units = units;
                    self.pay_for(&value);
                }
                let otherwise = choice.else_branch().unwrap();
                self.eval(otherwise.value().unwrap(), frame)
            }
            Expr::Postfix(postfix) => self.postfix(postfix, frame),
            _ => panic!("the generator doesn't write {:?}", expr.syntax().text()),
        }
    }

    fn name(&self, name: &str, frame: &Frame) -> Value {
        if let Some(value) = frame.names.get(name) {
            return value.clone();
        }
        self.bar_value(name, self.row)
    }

    /// The value of the bar `name` at `row`.
    fn bar_value(&self, name: &str, row: usize) -> Value {
        let price = |column: &[f64]| {
            let value = column.get(row).copied().unwrap_or(f64::NAN);
            finite(value)
        };
        let bars = &self.bars;
        Value::Num(match name {
            "is_closed" => return Value::Bool(true),
            "close" => price(bars.close),
            "low" => price(bars.low),
            "hl2" => finite(price(bars.high) + price(bars.low)) / 2.0,
            "bar_index" => f64::from(u32::try_from(row).unwrap()),
            _ => panic!("the generator doesn't read `{name}`"),
        })
    }

    fn postfix(&mut self, postfix: PostfixExpr<'a>, frame: &mut Frame) -> Value {
        let base = postfix.base().unwrap();
        let suffixes: Vec<Suffix<'a>> = postfix.suffixes().collect();
        let named = match base {
            Expr::Name(name) => Some(name.name().unwrap().text()),
            _ => None,
        };
        let (mut value, rest) = match (named, suffixes.first()) {
            (Some(name), Some(Suffix::Call(_))) => (self.call(name, postfix, frame), 1),
            _ => (self.eval(base, frame), 0),
        };
        // The name a read is of, with the fields before it, as long as nothing else is.
        let mut fields: Vec<String> = Vec::new();
        let mut indexed = false;
        for (place, suffix) in suffixes[rest..].iter().enumerate() {
            match suffix {
                Suffix::Field(field) => {
                    let name = field.name().unwrap().text();
                    value = value.field(name).clone();
                    fields.push(name.to_owned());
                }
                Suffix::Index(index) => {
                    let back = self.eval(index.index().unwrap(), frame).num();
                    let read = Read {
                        // Only the first index reads a name: `x[1][2]` reads the value `x[1]`.
                        name: named.filter(|_| rest == 0 && !indexed),
                        fields: &fields,
                        back,
                        node: format!("{}.{place}", postfix.syntax().id().get()),
                    };
                    value = self.history(&read, &value, frame);
                    indexed = true;
                    fields.clear();
                    self.pay_for(&value);
                }
                _ => panic!("the generator doesn't write {:?}", postfix.syntax().text()),
            }
        }
        value
    }

    /// The value `read` reads, where `now` is what it reads on this bar.
    fn history(&mut self, read: &Read<'_>, now: &Value, frame: &Frame) -> Value {
        let path = match read.name {
            Some(found) => format!("{}/{found}", frame.path),
            None => format!("{}@{}", frame.path, read.node),
        };
        if read.name.is_none() {
            self.now.insert(path.clone(), now.clone());
        }
        // More bars than there are here is as good as one more.
        let row = u32::try_from(self.row).unwrap();
        let back = read.back.floor();
        let Some(bars_back) = (0..=row).find(|bars| same_number(f64::from(*bars), back)) else {
            // A `state` has its initial value before the first bar, as far back as 5,000 bars, which
            // is what a computed index keeps.
            let is_state = read
                .name
                .is_some_and(|found| frame.states.iter().any(|state| state == found));
            return if is_state && back > 0.0 && back <= 5_000.0 {
                read.field_of(&self.initial[&path])
            } else {
                now.empty()
            };
        };
        if bars_back == 0 {
            return now.clone();
        }
        let then = usize::try_from(row.strict_sub(bars_back)).unwrap();
        match read.name {
            // A name is the script's or a parameter's before it's the bar's.
            Some(found) if !frame.names.contains_key(found) => self.bar_value(found, then),
            _ => read.field_of(&self.kept[&path][then]),
        }
    }

    fn call(&mut self, name: &str, postfix: PostfixExpr<'a>, frame: &mut Frame) -> Value {
        let Some(Suffix::Call(call)) = postfix.suffixes().next() else {
            panic!("a call");
        };
        let mut args = Vec::new();
        for arg in call.args() {
            let field = arg.name().map(|found| found.text().to_owned());
            args.push((field, self.eval(arg.value().unwrap(), frame)));
        }
        let written = u32::try_from(args.len()).unwrap();
        self.units = self.units.strict_add(1).strict_add(written);
        let nums = |given: &[(Option<String>, Value)]| -> Vec<f64> {
            given.iter().map(|(_, value)| value.num()).collect()
        };
        match name {
            "record" => {
                let copied: u32 = args
                    .iter()
                    .filter(|(_, value)| matches!(value, Value::Record(_)))
                    .map(|(_, value)| value.size())
                    .sum();
                self.units = self.units.strict_add(copied.strict_div(8));
                let fields = args
                    .into_iter()
                    .map(|(field, value)| (field.unwrap(), value));
                Value::Record(fields.collect())
            }
            "min" | "max" => Value::Num(least_or_most(name, &nums(&args))),
            "round" => {
                let given = nums(&args);
                Value::Num(round(given[0], given[1]))
            }
            "abs" => Value::Num(nums(&args)[0].abs()),
            "sqrt" => Value::Num(finite(nums(&args)[0].sqrt())),
            "floor" => Value::Num(nums(&args)[0].floor()),
            "ceil" => Value::Num(nums(&args)[0].ceil()),
            _ => {
                let values = args.into_iter().map(|(_, value)| value).collect();
                let path = format!("{}>{}", frame.path, call.syntax().id().get());
                self.function(name, values, path)
            }
        }
    }

    /// Runs the function `name`, called at `path`.
    fn function(&mut self, name: &str, args: Vec<Value>, path: Path) -> Value {
        let script = Script::cast(self.tree.root()).unwrap();
        let mut names = BTreeMap::new();
        // A function reads the inputs too, which the generator puts first.
        for item in script.items() {
            if let Item::Input(input) = item {
                let mut outside = Frame {
                    path: Path::new(),
                    names: BTreeMap::new(),
                    states: Vec::new(),
                };
                let default = input.default().unwrap().value().unwrap();
                let value = self.eval(default, &mut outside);
                names.insert(input.name().unwrap().text().to_owned(), value);
            }
        }
        let is_it = |function: &FnDecl<'a>| function.name().unwrap().text() == name;
        let function = script
            .items()
            .find_map(|item| match item {
                Item::Fn(function) => Some(function).filter(is_it),
                _ => None,
            })
            .unwrap();
        for (param, value) in function.params().zip(args) {
            names.insert(param.name().unwrap().text().to_owned(), value);
        }
        let mut frame = Frame {
            path,
            names,
            states: Vec::new(),
        };
        let Some(FnBody::Block(body)) = function.body() else {
            panic!("the generator writes blocks");
        };
        let Flow::Return(value) = self.block(body, &mut frame) else {
            panic!("a function returns a value");
        };
        self.keep_names(&frame);
        value
    }
}

/// `value`, or `na` if it isn't finite.
fn finite(value: f64) -> f64 {
    if value.is_finite() { value } else { f64::NAN }
}

/// Whether they're one number, as 0 and -0 are. `na` equals nothing.
fn same_number(a: f64, b: f64) -> bool {
    a.partial_cmp(&b) == Some(Ordering::Equal)
}

fn arithmetic(op: BinaryOp, a: f64, b: f64) -> f64 {
    finite(match op {
        BinaryOp::Add => a + b,
        BinaryOp::Subtract => a - b,
        BinaryOp::Multiply => a * b,
        BinaryOp::Divide => a / b,
        BinaryOp::Mod => a % b,
        _ => panic!("arithmetic"),
    })
}

fn operator(op: BinaryOp, a: &Value, b: &Value) -> Value {
    if let (Value::Bool(left), Value::Bool(right)) = (a, b) {
        return Value::Bool((left == right) == (op == BinaryOp::Equal));
    }
    let (left, right) = (a.num(), b.num());
    match op {
        BinaryOp::Less => Value::Bool(left < right),
        BinaryOp::LessOrEqual => Value::Bool(left <= right),
        BinaryOp::Greater => Value::Bool(left > right),
        BinaryOp::GreaterOrEqual => Value::Bool(left >= right),
        BinaryOp::Equal => Value::Bool(same_number(left, right)),
        BinaryOp::NotEqual => Value::Bool(!(same_number(left, right))),
        BinaryOp::Coalesce => Value::Num(if left.is_nan() { right } else { left }),
        _ => Value::Num(arithmetic(op, left, right)),
    }
}

/// `min` or `max`, `na` if any argument is.
fn least_or_most(name: &str, args: &[f64]) -> f64 {
    if args.iter().any(|arg| arg.is_nan()) {
        return f64::NAN;
    }
    let sorted = {
        let mut values = args.to_vec();
        values.sort_by(f64::total_cmp);
        values
    };
    if name == "min" {
        sorted[0]
    } else {
        *sorted.last().unwrap()
    }
}
