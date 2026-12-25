//! A script worked out straight from its syntax tree, one bar after another, to compare the VM with.
//!
//! It's written from LANGUAGE.md, and has its own code for everything but four things that are tested
//! elsewhere: the parser, the indicators' kernels (in the engine), and two in `chartscript-maths`: `round` and the
//! printing of numbers (against exact decimals), and `exp`, `log` and `pow` (against exact results). It keeps every value of every bar, looks names up by their
//! text, and counts units as it goes (LANGUAGE.md §8). It covers what the generator writes, and panics on
//! anything else.

#![expect(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_lines,
    reason = "it covers what the generator writes, one arm for each construct, and panics on the rest"
)]

extern crate alloc;

mod indicators;

use alloc::collections::{BTreeMap, BTreeSet};
use core::cmp::Ordering;
use core::iter::Peekable;

use chartscript_maths::{Fixed, Shortest, exp, log, pow, round};
use chartscript_syntax::ast::{
    AssignOp, AstNode, BinaryExpr, BinaryOp, Block, CallSuffix, Expr, FnBody, FnDecl, ForStmt,
    IfStmt, Item, PostfixExpr, Script, Stmt, Suffix, Text, TextPart, UnaryOp, WhenStmt,
};
use chartscript_syntax::{Span, SyntaxKind, SyntaxTree};
use chartscript_vm::{Account, Bars, Pass, Side, UNITS_PER_RUN};

use self::indicators::described;

/// A value. `na` is NaN.
#[derive(Clone, Debug)]
pub(crate) enum Value {
    Num(f64),
    Bool(bool),
    Side(Side),
    Text(String),
    /// `None` is `na`.
    Color(Option<Color>),
    /// A constant such as `dashed`.
    Name(String),
    Record(BTreeMap<String, Value>),
    List(List),
}

/// A list. The newest item comes first.
#[derive(Clone, Debug)]
pub(crate) struct List {
    items: Vec<Value>,
    capacity: usize,
    /// What `at` gives past the end.
    empty: Box<Value>,
}

impl List {
    /// The item that `place` counts to, if there's one: `place` rounded down, found by trying each.
    fn index(&self, place: f64) -> Option<usize> {
        let mut numbered = (0_u32..).zip(&self.items);
        let found = numbered.find(|(at, _)| same_number(f64::from(*at), place.floor()))?;
        Some(usize::try_from(found.0).unwrap())
    }

    /// What `method` gives, called with `args`: one that only reads the list.
    fn read(&self, method: &str, args: &[Value]) -> Value {
        match method {
            "size" => Value::Num(f64::from(u32::try_from(self.items.len()).unwrap())),
            "at" => {
                let index = self.index(args[0].num());
                index.map_or(&*self.empty, |at| &self.items[at]).clone()
            }
            _ => panic!("the generator doesn't call `{method}` here"),
        }
    }
}

/// What a call of a list's method costs that has these arguments and gives `found`, apart from the items it moves. It
/// copies one item: the one it's given or the one it gives. A place and a size are 1 value.
fn units_of_method(args: &[Value], found: &Value) -> u32 {
    let copied = args.iter().chain([found]).map(Value::size).max().unwrap();
    let written = u32::try_from(args.len()).unwrap();
    written.strict_add(1).strict_add(copied.strict_div(8))
}

/// The field of `whole` that the next suffixes read, if they do: `xs.at(i).x` copies only that field (ADR 0023).
fn fields_of<'a>(
    whole: Value,
    suffixes: &mut Peekable<impl Iterator<Item = (PostfixExpr<'a>, Suffix<'a>)>>,
) -> Value {
    let mut found = whole;
    while let Some((_, Suffix::Field(field))) = suffixes.peek() {
        found = found.field(field.name().unwrap().text()).clone();
        suffixes.next();
    }
    found
}

/// What a list called `name` gives past its end. The generator starts the name of a list with what it holds.
fn empty_item(name: &str) -> Value {
    let (number, color) = (Value::Num(f64::NAN), Value::Color(None));
    match name.split_at(2).0 {
        "ln" => number,
        "lb" => Value::Bool(false),
        "ls" => Value::Side(Side::Flat),
        "lc" => color,
        "lr" => {
            let fields = [("x", number), ("y", Value::Bool(false)), ("z", color)];
            let named = fields.map(|(field, value)| (field.to_owned(), value));
            Value::Record(named.into_iter().collect())
        }
        _ => panic!("the generator doesn't call a list `{name}`"),
    }
}

/// A colour as the script makes it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Color {
    /// `up`, or a literal without its opacity.
    Written(String, f64),
    /// The opacity is the one a `fade` gives.
    Mix(Box<Self>, Box<Self>, f64, Option<f64>),
}

impl Color {
    fn faded(self, to: f64) -> Self {
        match self {
            Self::Written(name, _) => Self::Written(name, to),
            Self::Mix(a, b, share, _) => Self::Mix(a, b, share, Some(to)),
        }
    }

    /// The colour of `#rrggbb` or `#rrggbbaa`.
    fn literal(text: &str) -> Self {
        let (color, opacity) = text.split_at(7);
        let opaque = if opacity.is_empty() { "ff" } else { opacity };
        let alpha = u8::from_str_radix(opaque, 16).unwrap();
        Self::Written(color.to_owned(), f64::from(alpha) / 255.0)
    }
}

/// What an alert or an order fires: its name, with the message of an alert or the side of an `exit`, and each
/// of its values in the order of BUILTINS.md §14 with its unit, `na` for one that's left out.
pub(crate) type Fired = (String, Vec<(Value, Unit)>);

/// What an amount of an order counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    /// A plain number, or a side.
    None,
    Percent,
    Risk,
}

/// How `value` prints, with this many decimals if they're written (LANGUAGE.md §4).
fn printed(value: &Value, places: Option<u8>) -> String {
    match (value, places) {
        (Value::Num(number), Some(count)) => Fixed::new(*number, count).unwrap().to_string(),
        (Value::Num(number), None) => Shortest::new(*number).to_string(),
        (Value::Bool(holds), None) => holds.to_string(),
        (Value::Text(text), None) => text.clone(),
        _ => panic!("the generator doesn't print {value:?}"),
    }
}

/// The unit of `written`, an argument of an order: a literal, an input or something worked out.
fn unit_of(written: Expr<'_>) -> Unit {
    let text = written.syntax().text();
    if text.ends_with('%') {
        Unit::Percent
    } else if text.ends_with('R') || text == "reward" {
        Unit::Risk
    } else {
        Unit::None
    }
}

/// What an output draws: its name, and each argument that changes from bar to bar with its value, in
/// the order of BUILTINS.md §13.
pub(crate) type Drawn = (String, Vec<(String, Value)>);

impl Value {
    fn num(&self) -> f64 {
        match self {
            Self::Num(number) => *number,
            _ => panic!("{self:?} isn't a number"),
        }
    }

    fn bool(&self) -> bool {
        match self {
            Self::Bool(value) => *value,
            _ => panic!("{self:?} isn't a bool"),
        }
    }

    fn color(&self) -> Option<Color> {
        match self {
            Self::Color(color) => color.clone(),
            _ => panic!("{self:?} isn't a colour"),
        }
    }

    /// How many values it holds, for the price of a copy.
    fn size(&self) -> u32 {
        match self {
            Self::Num(_)
            | Self::Bool(_)
            | Self::Side(_)
            | Self::Text(_)
            | Self::Color(_)
            | Self::Name(_) => 1,
            Self::Record(fields) => fields.values().map(Self::size).sum(),
            Self::List(list) => list.items.iter().map(Self::size).sum(),
        }
    }

    /// The value of its type before the data (ADR 0005).
    fn empty(&self) -> Self {
        match self {
            Self::Num(_) => Self::Num(f64::NAN),
            Self::Bool(_) => Self::Bool(false),
            Self::Side(_) => Self::Side(Side::Flat),
            Self::Text(_) => Self::Text(String::new()),
            Self::Color(_) => Self::Color(None),
            Self::Name(_) | Self::List(_) => {
                panic!("the checker refuses the history of {self:?}")
            }
            Self::Record(fields) => {
                let empty = |(name, value): (&String, &Self)| (name.clone(), value.empty());
                Self::Record(fields.iter().map(empty).collect())
            }
        }
    }

    /// The same value under the name `name`, which says what a list holds.
    fn named(self, name: &str) -> Self {
        match self {
            Self::List(list) => Self::List(List {
                empty: Box::new(empty_item(name)),
                ..list
            }),
            other => other,
        }
    }

    fn field(&self, name: &str) -> &Self {
        match self {
            Self::Record(fields) => &fields[name],
            _ => panic!("{self:?} has no field `{name}`"),
        }
    }

    /// Adds `path` to `paths` for a value, and the path of each field of a record.
    fn add_paths(&self, path: &str, paths: &mut BTreeSet<Path>) {
        if let Self::Record(fields) = self {
            for (name, value) in fields {
                value.add_paths(&format!("{path}.{name}"), paths);
            }
        } else if matches!(self, Self::List(_)) {
            // A `state` list costs something only when a run changes it.
        } else {
            paths.insert(path.to_owned());
        }
    }
}

/// Where something is: the calls and the passes of loops that lead there, and then what it is.
/// `#9.2>41/n` is the name `n` in the call at node 41, in pass 2 of the loop at node 9, and `@57.0` is
/// the computed read at suffix 0 of node 57.
type Path = String;

pub(crate) struct Reference<'a> {
    tree: &'a SyntaxTree,
    bars: Bars<'a>,
    pass: Pass,
    /// The account of each run: the one now last, after those of the closed bars.
    accounts: Vec<Account>,
    row: usize,
    /// The value of each name and computed read on every closed bar. Whatever is read with history is
    /// worked out on every bar (LANGUAGE.md §9), so its value at `n` is that of bar `n`.
    kept: BTreeMap<Path, Vec<Value>>,
    /// The same on this bar.
    now: BTreeMap<Path, Value>,
    /// The arguments of each indicator on every closed bar, and on this one.
    arguments: BTreeMap<Path, Vec<Vec<Value>>>,
    arguments_now: BTreeMap<Path, Vec<Value>>,
    /// The `state` lists that this run has changed.
    changed: BTreeSet<Path>,
    /// The first value of each `state`.
    initial: BTreeMap<Path, Value>,
    /// What each run pays first, for what the script keeps.
    keeping: u32,
    units: u32,
    /// The calls that led to what's worked out now, the outermost first.
    calls: Vec<Caller>,
    stopped: Option<Stop>,
    /// What this run has drawn.
    drawn: Vec<Drawn>,
    /// What this run has fired, each with its place.
    fired: Vec<(Span, Fired)>,
    /// The statements that earlier runs on this bar fired.
    fired_before: Vec<Span>,
    /// The paths of the values the script keeps, while [`Reference::price_of_keeping`] looks for them.
    looking: Option<BTreeSet<Path>>,
}

/// A function, and the call of it.
pub(crate) type Caller = (String, Span);

/// The operation a run had no fuel left for, or that made a text that's too long.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stop {
    pub(crate) at: Span,
    /// The calls that led there, the innermost first.
    pub(crate) calls: Vec<Caller>,
    /// How many bytes the text would have, if that's why.
    pub(crate) bytes: Option<u32>,
}

/// What a run gives.
#[derive(Debug)]
pub(crate) struct Outcome {
    /// The values of all the script's names.
    pub(crate) names: BTreeMap<String, Value>,
    pub(crate) drawn: Vec<Drawn>,
    /// What it fires, in order.
    pub(crate) fired: Vec<Fired>,
    pub(crate) units: u32,
    pub(crate) stopped: Option<Stop>,
}

/// The names of the script's own code or of one call. Blocks share it, because the generator never
/// uses a name twice.
struct Frame {
    path: Path,
    /// The path with the pass of each loop around the code that runs now.
    pass_path: Path,
    names: BTreeMap<String, Value>,
    states: Vec<String>,
}

impl Frame {
    fn new(path: Path, names: BTreeMap<String, Value>) -> Self {
        Self {
            pass_path: path.clone(),
            path,
            names,
            states: Vec::new(),
        }
    }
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
        let mut made = Self {
            tree,
            bars,
            pass: Pass::Close,
            accounts: vec![Account::flat(1_000.0)],
            row: 0,
            kept: BTreeMap::new(),
            now: BTreeMap::new(),
            arguments: BTreeMap::new(),
            arguments_now: BTreeMap::new(),
            changed: BTreeSet::new(),
            initial: BTreeMap::new(),
            keeping: 0,
            units: 0,
            calls: Vec::new(),
            stopped: None,
            drawn: Vec::new(),
            fired: Vec::new(),
            fired_before: Vec::new(),
            looking: None,
        };
        made.keeping = made.price_of_keeping();
        made
    }

    /// What the script keeps costs 1, and 1 for every 8 values of its `state`s and of what it reads
    /// with history, in each call and each pass that keeps its own (LANGUAGE.md §8, ADR 0023).
    ///
    /// To find them, this runs the script once in a way of its own. It goes into every branch, and
    /// into every loop once, or once for each pass if the passes keep something each. Nothing costs
    /// anything then.
    fn price_of_keeping(&mut self) -> u32 {
        self.looking = Some(BTreeSet::new());
        self.script();
        let found = self.looking.take().unwrap();
        self.now.clear();
        self.initial.clear();
        u32::try_from(found.len())
            .unwrap()
            .strict_div(8)
            .strict_add(1)
    }

    /// Runs the bar at the row after the last one closed, with `bars`.
    pub(crate) fn run(&mut self, bars: Bars<'a>, account: Account, pass: Pass) -> Outcome {
        self.accounts.truncate(self.row);
        self.accounts.push(account);
        self.bars = bars;
        self.pass = pass;
        self.units = self.keeping;
        self.stopped = None;
        self.now.clear();
        self.arguments_now.clear();
        self.changed.clear();
        self.drawn.clear();
        self.fired.clear();
        let names = self.script();
        if self.stopped.is_some() {
            self.fired.clear();
        }
        self.fired_before
            .extend(self.fired.iter().map(|(at, _)| *at));
        if pass == Pass::Close {
            for (path, value) in core::mem::take(&mut self.now) {
                self.kept.entry(path).or_default().push(value);
            }
            for (path, args) in core::mem::take(&mut self.arguments_now) {
                self.arguments.entry(path).or_default().push(args);
            }
            self.fired_before.clear();
            self.row = self.row.strict_add(1);
        }
        Outcome {
            names,
            drawn: core::mem::take(&mut self.drawn),
            fired: self.fired.drain(..).map(|(_, fired)| fired).collect(),
            units: self.units,
            stopped: self.stopped.take(),
        }
    }

    /// Runs the script's own code, and gives the values of its names.
    fn script(&mut self) -> BTreeMap<String, Value> {
        let script = Script::cast(self.tree.root()).unwrap();
        let mut frame = Frame::new(Path::new(), self.inputs());
        for item in script.items() {
            if let Item::Stmt(statement) = item {
                self.statement(statement, &mut frame);
            }
        }
        self.keep_names(&frame);
        frame.names
    }

    /// The inputs, which functions read too.
    fn inputs(&mut self) -> BTreeMap<String, Value> {
        let script = Script::cast(self.tree.root()).unwrap();
        let mut outside = Frame::new(Path::new(), BTreeMap::new());
        for item in script.items() {
            if let Item::Input(input) = item {
                let value = self.eval(input.default().unwrap().value().unwrap(), &mut outside);
                let name = input.name().unwrap().text().to_owned();
                outside.names.insert(name, value);
            }
        }
        outside.names
    }

    /// Whether `name` is an input that's a value of the bar, for a default such as `close`, or one
    /// that's a constant.
    fn input_is_column(&self, name: &str) -> Option<bool> {
        let script = Script::cast(self.tree.root()).unwrap();
        script.items().find_map(|item| match item {
            Item::Input(input) if input.name().unwrap().text() == name => {
                let default = input.default().unwrap().value().unwrap();
                let is_field = |found: Expr<'_>| found.syntax().text() == "close";
                Some(is_field(default))
            }
            _ => None,
        })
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
            let flow = self.statement(statement, frame);
            // While it looks for what's kept, a `return` in a block doesn't end the code after it.
            let ends = self.looking.is_none() || matches!(statement, Stmt::Return(_));
            if ends && matches!(flow, Flow::Return(_)) {
                return flow;
            }
        }
        Flow::Next
    }

    /// Pays `units` for the operation at `at`, if there's enough left. The run stops at the first one
    /// there isn't enough for. What this works out after that counts for nothing.
    fn pay(&mut self, units: u32, at: Span) {
        if self.looking.is_some() || self.stopped.is_some() {
            return;
        }
        self.units = self.units.strict_add(units);
        if self.units > UNITS_PER_RUN {
            self.units = UNITS_PER_RUN;
            self.stop(at, None);
        }
    }

    fn stop(&mut self, at: Span, bytes: Option<u32>) {
        self.stopped = Some(Stop {
            at,
            calls: self.calls.iter().rev().cloned().collect(),
            bytes,
        });
    }

    /// Pays for an operation at `at` that gives `value`: 1, and 1 for every 8 values it copies.
    fn pay_for(&mut self, value: &Value, at: Span) {
        self.pay(value.size().strict_div(8).strict_add(1), at);
    }

    fn statement(&mut self, statement: Stmt<'a>, frame: &mut Frame) -> Flow {
        let at = statement.syntax().span();
        match statement {
            Stmt::Let(declaration) => {
                let value = self.eval(declaration.value().unwrap(), frame);
                self.pay_for(&value, at);
                let name = declaration.name().unwrap().text().to_owned();
                let named = value.named(&name);
                frame.names.insert(name, named);
            }
            Stmt::State(declaration) => {
                let value = self.eval(declaration.value().unwrap(), frame);
                self.pay_for(&value, at);
                let name = declaration.name().unwrap().text().to_owned();
                let first = value.named(&name);
                let path = format!("{}/{name}", frame.path);
                if let Some(paths) = &mut self.looking {
                    first.add_paths(&format!("state {path}"), paths);
                }
                let last = self
                    .kept
                    .get(&path)
                    .and_then(|values| values.last())
                    .cloned();
                let held = last.unwrap_or_else(|| {
                    self.initial.insert(path, first.clone());
                    first
                });
                frame.states.push(name.clone());
                frame.names.insert(name, held);
            }
            Stmt::Assign(assignment) => {
                let value = self.eval(assignment.value().unwrap(), frame);
                self.pay_for(&value, at);
                let Some(Expr::Name(target)) = assignment.target() else {
                    panic!("a name is assigned");
                };
                let name = target.name().unwrap().text();
                if let (Value::Text(before), Value::Text(added), Some(AssignOp::Add)) =
                    (&frame.names[name], &value, assignment.op())
                {
                    let joined = self.text_operator(BinaryOp::Add, before, added, at);
                    frame.names.insert(name.to_owned(), joined);
                    return Flow::Next;
                }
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
            Stmt::For(repeated) => return self.for_statement(repeated, frame),
            Stmt::When(event) => self.when(event, frame),
            Stmt::Return(returned) => {
                let value = self.eval(returned.value().unwrap(), frame);
                if matches!(value, Value::List(_)) {
                    // Nothing can change it before it's read, so it isn't copied (ADR 0023).
                    self.pay(1, at);
                } else {
                    self.pay_for(&value, at);
                }
                return Flow::Return(value);
            }
            Stmt::Expr(call) => {
                let Some(Expr::Postfix(postfix)) = call.expr() else {
                    panic!("the generator writes calls");
                };
                if holds_list(postfix, frame).is_some() {
                    self.postfix(postfix, frame);
                } else {
                    self.output(postfix, frame);
                }
            }
            _ => panic!(
                "the generator doesn't write {:?}",
                statement.syntax().text()
            ),
        }
        Flow::Next
    }

    /// Runs the block of `event` if its form says so (LANGUAGE.md §8).
    fn when(&mut self, event: WhenStmt<'a>, frame: &mut Frame) {
        let holds = self.eval(event.condition().unwrap(), frame).bool();
        self.pay(1, event.syntax().span());
        let path = format!("when {}", event.syntax().id().get());
        let block = event.block().unwrap();
        if let Some(paths) = &mut self.looking {
            paths.insert(path);
            self.block(block, frame);
            return;
        }
        let bars = self.kept.get(&path).and_then(|values| values.last());
        let held = bars.is_some_and(Value::bool);
        self.now.insert(path, Value::Bool(holds));
        let form = event
            .timing()
            .map_or_else(String::new, |written| written.syntax().text().to_owned());
        let is_time = self.pass == Pass::Close || form.ends_with("tick");
        let is_new = !held || form.starts_with("on every");
        if holds && is_time && is_new {
            self.block(block, frame);
        }
    }

    /// The characters of `text`. It has no escapes.
    fn text(&mut self, text: Text<'a>, frame: &mut Frame) -> String {
        let mut made = String::new();
        let mut values = 0_u32;
        for part in text.parts() {
            match part {
                TextPart::Chunk(chunk) => made.push_str(chunk.text()),
                TextPart::Interpolation(interpolation) => {
                    values = values.strict_add(1);
                    let value = self.eval(interpolation.expr().unwrap(), frame);
                    made.push_str(&printed(&value, interpolation.places()));
                }
                _ => panic!("the reference doesn't know this part of a text"),
            }
        }
        if values > 0 {
            let at = text.syntax().span();
            self.pay(values, at);
            self.pay_for_text(&made, at);
        }
        made
    }

    /// Fires the alert or the order `call` of `name`, at `at`, unless it has fired on this bar.
    fn effect(&mut self, name: &str, call: CallSuffix<'a>, at: Span, frame: &mut Frame) {
        let mut fired = name.to_owned();
        let mut in_order = Vec::new();
        let mut named = BTreeMap::new();
        for arg in call.args() {
            let written = arg.value().unwrap();
            match (written, arg.name()) {
                _ if name == "alert" => {
                    let message = self.eval(written, frame);
                    fired = format!("alert {}", printed(&message, None));
                }
                // The side of an `exit` isn't a value: `all` is none.
                (_, None) if name == "exit" && fired == "exit" => {
                    fired = format!("exit {}", written.syntax().text());
                }
                (_, None) => in_order.push((self.eval(written, frame), unit_of(written))),
                (_, Some(param)) => {
                    let value = (self.eval(written, frame), unit_of(written));
                    drop(named.insert(param.text(), value));
                }
            }
        }
        let count = u32::try_from(call.args().count()).unwrap();
        self.pay(count.strict_add(1), at);
        let params: &[(&str, f64)] = match name {
            "enter" => &[
                ("size", f64::NAN),
                ("stop", f64::NAN),
                ("take", f64::NAN),
                ("stop_price", f64::NAN),
                ("take_price", f64::NAN),
                ("trail", f64::NAN),
                ("limit", f64::NAN),
            ],
            "exit" => &[("size", 1.0)],
            _ => &[],
        };
        // The arguments in order come first: the side of an `enter`, and then its size, or that of an `exit`.
        let mut values = in_order;
        let given_in_order = values.len().saturating_sub(usize::from(name == "enter"));
        for (param, default) in params.iter().skip(given_in_order) {
            let unit = if *param == "size" {
                Unit::Percent
            } else {
                Unit::None
            };
            let given = named.get(param).cloned();
            values.push(given.unwrap_or((Value::Num(*default), unit)));
        }
        // `na` has no unit.
        for (value, unit) in &mut values {
            if matches!(value, Value::Num(number) if number.is_nan()) {
                *unit = Unit::None;
            }
        }
        // To be flat is no order.
        let is_none = matches!(values.first(), Some((Value::Side(Side::Flat), _)));
        let is_at = |known: &Span| *known == at;
        let has_fired =
            self.fired_before.iter().any(is_at) || self.fired.iter().any(|(known, _)| is_at(known));
        if self.looking.is_some() || self.stopped.is_some() || has_fired || is_none {
            return;
        }
        self.fired.push((at, (fired, values)));
    }

    fn if_statement(&mut self, choice: IfStmt<'a>, frame: &mut Frame) -> Flow {
        for branch in choice.branches() {
            let holds = self.eval(branch.condition().unwrap(), frame).bool();
            self.pay(1, branch.syntax().span());
            if self.looking.is_some() {
                self.block(branch.block().unwrap(), frame);
            } else if holds {
                return self.block(branch.block().unwrap(), frame);
            }
        }
        choice.else_branch().map_or(Flow::Next, |otherwise| {
            self.block(otherwise.block().unwrap(), frame)
        })
    }

    fn for_statement(&mut self, repeated: ForStmt<'a>, frame: &mut Frame) -> Flow {
        let at = repeated.syntax().span();
        if let Some(list) = repeated.list() {
            return self.list_loop(repeated, list, frame);
        }
        let from = self.eval(repeated.range_start().unwrap(), frame).num();
        let to = self.eval(repeated.range_end().unwrap(), frame).num();
        self.pay(1, at);
        let is_included = repeated.range_operator().unwrap().kind() == SyntaxKind::DotDotEquals;
        let outer = frame.pass_path.clone();
        let paths = format!("{outer}#{}.", repeated.syntax().id().get());
        if self.looking.is_some() {
            frame.pass_path = format!("{paths}0");
            self.loop_pass(repeated, from, frame);
            frame.pass_path.clone_from(&outer);
            let kept = self.looking.as_mut().unwrap();
            let before = kept.len();
            kept.retain(|path| !path.contains(&paths));
            if kept.len() == before {
                // The passes share what they keep, so one copy of the body does for all.
                return Flow::Next;
            }
        }
        for pass in 0_u32.. {
            if !is_in_range(from, pass, to, is_included) || self.stopped.is_some() {
                break;
            }
            self.pay(1, at);
            frame.pass_path = format!("{paths}{pass}");
            let flow = self.loop_pass(repeated, finite(from + f64::from(pass)), frame);
            frame.pass_path.clone_from(&outer);
            if self.looking.is_none() && matches!(flow, Flow::Return(_)) {
                return flow;
            }
        }
        Flow::Next
    }

    /// Goes over the items that the list `written` has before the first pass. Nothing in such a loop can keep anything
    /// from bar to bar (LANGUAGE.md §9).
    fn list_loop(&mut self, repeated: ForStmt<'a>, written: Expr<'a>, frame: &mut Frame) -> Flow {
        let at = repeated.syntax().span();
        let value = self.eval(written, frame);
        let mut bare = written;
        while let Expr::Paren(inner) = bare {
            bare = inner.expr().unwrap();
        }
        // The body could change the list that an `if` or a function gives, so the loop pays for a copy (ADR 0023).
        if matches!(bare, Expr::Name(_)) {
            self.pay(1, at);
        } else {
            self.pay_for(&value, at);
        }
        let Value::List(list) = value else {
            panic!("`{}` is a list", written.syntax().text());
        };
        for item in list.items {
            if self.stopped.is_some() {
                break;
            }
            self.pay_for(&item, at);
            let flow = self.pass_with(repeated, item, frame);
            if matches!(flow, Flow::Return(_)) {
                return flow;
            }
        }
        Flow::Next
    }

    /// Runs the body of `repeated` once, with its variable at `value`.
    fn loop_pass(&mut self, repeated: ForStmt<'a>, value: f64, frame: &mut Frame) -> Flow {
        self.pass_with(repeated, Value::Num(value), frame)
    }

    fn pass_with(&mut self, repeated: ForStmt<'a>, value: Value, frame: &mut Frame) -> Flow {
        let name = repeated.variable().unwrap().text().to_owned();
        frame.names.insert(name, value);
        self.block(repeated.block().unwrap(), frame)
    }

    fn eval(&mut self, expr: Expr<'a>, frame: &mut Frame) -> Value {
        let at = expr.syntax().span();
        match expr {
            Expr::Paren(inner) => self.eval(inner.expr().unwrap(), frame),
            Expr::Literal(literal) => match literal.token().unwrap().text() {
                "true" => Value::Bool(true),
                "false" => Value::Bool(false),
                "na" => Value::Num(f64::NAN),
                text if text.starts_with('#') => Value::Color(Some(Color::literal(text))),
                risk if risk.ends_with('R') => {
                    Value::Num(risk.trim_end_matches('R').parse().unwrap())
                }
                _ => Value::Num(literal.number().unwrap()),
            },
            Expr::Text(text) => Value::Text(self.text(text, frame)),
            Expr::Name(name) => self.name(name.name().unwrap().text(), frame),
            Expr::Unary(unary) => {
                let value = self.eval(unary.operand().unwrap(), frame);
                self.pay(1, unary.operator().unwrap().span());
                if unary.op() == Some(UnaryOp::Not) {
                    Value::Bool(!value.bool())
                } else {
                    Value::Num(-value.num())
                }
            }
            Expr::IsNa(test) => {
                let value = self.eval(test.operand().unwrap(), frame);
                self.pay(1, at);
                let is_na = match value {
                    Value::Color(color) => color.is_none(),
                    other => other.num().is_nan(),
                };
                Value::Bool(is_na != test.is_negated())
            }
            Expr::Binary(chain) => self.chain(chain, frame),
            Expr::If(choice) => {
                // The generator chooses between single values, so each condition costs 1.
                for branch in choice.branches() {
                    let holds = self.eval(branch.condition().unwrap(), frame).bool();
                    self.pay(1, branch.syntax().span());
                    if self.looking.is_some() {
                        self.eval(branch.value().unwrap(), frame);
                    } else if holds {
                        return self.eval(branch.value().unwrap(), frame);
                    }
                }
                let otherwise = choice.else_branch().unwrap().value().unwrap();
                let first = choice.branches().next().unwrap().value().unwrap();
                // The one place where the generator writes the `na` of a colour.
                if first.syntax().text() == "up" && otherwise.syntax().text() == "na" {
                    return Value::Color(None);
                }
                self.eval(otherwise, frame)
            }
            Expr::Postfix(postfix) => self.postfix(postfix, frame),
            _ => panic!("the generator doesn't write {:?}", expr.syntax().text()),
        }
    }

    /// Operators of one level, from the left (LANGUAGE.md §7).
    fn chain(&mut self, chain: BinaryExpr<'a>, frame: &mut Frame) -> Value {
        let mut left = self.eval(chain.first().unwrap(), frame);
        for step in chain.steps() {
            let right = step.operand.unwrap();
            let at = step.operator.span();
            let op = step.op().unwrap();
            if matches!(op, BinaryOp::And | BinaryOp::Or) {
                self.pay(1, at);
                let is_decided = left.bool() == (op == BinaryOp::Or);
                if !is_decided || self.looking.is_some() {
                    left = self.eval(right, frame);
                }
            } else {
                let value = self.eval(right, frame);
                self.pay(1, at);
                left = if let (Value::Text(a), Value::Text(b)) = (&left, &value) {
                    self.text_operator(op, a, b, at)
                } else {
                    operator(op, &left, &value)
                };
            }
        }
        left
    }

    /// `a op b`, two texts, for the operator at `at`.
    fn text_operator(&mut self, op: BinaryOp, a: &str, b: &str, at: Span) -> Value {
        match op {
            BinaryOp::Add => {
                let joined = format!("{a}{b}");
                self.pay_for_text(&joined, at);
                Value::Text(joined)
            }
            BinaryOp::Equal | BinaryOp::NotEqual => {
                let shorter = u32::try_from(a.len().min(b.len())).unwrap();
                self.pay(shorter.strict_div(16), at);
                Value::Bool((a == b) == (op == BinaryOp::Equal))
            }
            _ => panic!("no operator on texts: {op:?}"),
        }
    }

    /// Pays for the bytes of `made`, a text that the operation at `at` made, and stops if there are too many.
    fn pay_for_text(&mut self, made: &str, at: Span) {
        let bytes = u32::try_from(made.len()).unwrap();
        self.pay(bytes.div_ceil(16), at);
        if bytes > 1_024 && self.looking.is_none() && self.stopped.is_none() {
            self.stop(at, Some(bytes));
        }
    }

    fn name(&self, name: &str, frame: &Frame) -> Value {
        if let Some(value) = frame.names.get(name) {
            return value.clone();
        }
        self.builtin(name, self.row)
    }

    /// The built-in value or constant `name`, on the bar at `row`.
    fn builtin(&self, name: &str, row: usize) -> Value {
        let price = |column: &[f64]| {
            let value = column.get(row).copied().unwrap_or(f64::NAN);
            finite(value)
        };
        let bars = &self.bars;
        Value::Num(match name {
            // Every bar before this one has closed.
            "is_closed" => return Value::Bool(row < self.row || self.pass == Pass::Close),
            "long" => return Value::Side(Side::Long),
            "short" => return Value::Side(Side::Short),
            "flat" => return Value::Side(Side::Flat),
            "equity" => self.accounts[row].equity,
            "position" => {
                let account = self.accounts[row];
                let fields = [
                    ("side", Value::Side(account.side)),
                    ("size", Value::Num(account.size)),
                    ("entry", Value::Num(account.entry)),
                    ("pnl", Value::Num(account.pnl)),
                ];
                let named = fields.map(|(field, value)| (field.to_owned(), value));
                return Value::Record(named.into_iter().collect());
            }
            "close" => price(bars.close),
            "low" => price(bars.low),
            "hl2" => finite(price(bars.high) + price(bars.low)) / 2.0,
            "bar_index" => f64::from(u32::try_from(row).unwrap()),
            "up" | "down" | "accent" | "muted" | "warning" | "paper" => {
                return Value::Color(Some(Color::Written(name.to_owned(), 1.0)));
            }
            "solid" | "dashed" | "dotted" | "line" | "steps" | "circle" | "square" | "above"
            | "below" => return Value::Name(name.to_owned()),
            _ => panic!("the generator doesn't read `{name}`"),
        })
    }

    fn postfix(&mut self, postfix: PostfixExpr<'a>, frame: &mut Frame) -> Value {
        // `(x)[1]` is `x[1]`, and `(p[1]).price` copies one field, as `p[1].price` does.
        let mut parts = vec![postfix];
        let mut base = postfix.base().unwrap();
        loop {
            let reads_field = matches!(parts[0].suffixes().next(), Some(Suffix::Field(_)));
            base = match base {
                Expr::Paren(inner) => inner.expr().unwrap(),
                Expr::Postfix(inner) if reads_field => {
                    parts.insert(0, inner);
                    inner.base().unwrap()
                }
                _ => break,
            };
        }
        // Each suffix with the expression that it's in.
        let written = parts
            .into_iter()
            .flat_map(|part| part.suffixes().map(move |suffix| (part, suffix)));
        let mut suffixes = written.collect::<Vec<_>>().into_iter().peekable();
        // The name the next index reads: `x[1][2]` reads the history of `x`, and then of `x[1]`.
        let mut named = match base {
            Expr::Name(name) => Some(name.name().unwrap().text()),
            _ => None,
        };
        let holds_list = named
            .filter(|name| matches!(frame.names.get(*name), Some(Value::List(_))))
            .filter(|_| matches!(suffixes.peek(), Some((_, Suffix::Field(_)))));
        let mut value = if let Some(name) = holds_list {
            named = None;
            let (Some((_, Suffix::Field(method))), Some((part, Suffix::Call(call)))) =
                (suffixes.next(), suffixes.next())
            else {
                panic!("the generator only calls methods of a list");
            };
            let args = self.values_of(call, frame);
            let called = (name, method.name().unwrap().text());
            let (whole, moved) = self.method(called, &args, frame);
            let found = fields_of(whole, &mut suffixes);
            let units = units_of_method(&args, &found);
            self.pay(units.strict_add(moved), up_to(part, call));
            found
        } else if let (Some(name), Some((part, Suffix::Call(_)))) =
            (named, suffixes.peek().copied())
        {
            suffixes.next();
            named = None;
            self.call(name, part, frame)
        } else {
            self.eval(base, frame)
        };
        // The fields read since the base or the last index. The next index reads their history.
        let mut fields: Vec<String> = Vec::new();
        let mut place = 0_usize;
        while let Some((part, suffix)) = suffixes.next() {
            match suffix {
                // A list that's an `if` or a call, whose items are only read.
                Suffix::Field(method) if matches!(value, Value::List(_)) => {
                    let (Value::List(list), Some((_, Suffix::Call(call)))) =
                        (&value, suffixes.next())
                    else {
                        panic!("the generator only calls methods of a list");
                    };
                    named = None;
                    let args = self.values_of(call, frame);
                    let whole = list.read(method.name().unwrap().text(), &args);
                    value = fields_of(whole, &mut suffixes);
                    self.pay(units_of_method(&args, &value), up_to(part, call));
                }
                Suffix::Field(field) => {
                    let name = field.name().unwrap().text();
                    value = value.field(name).clone();
                    fields.push(name.to_owned());
                }
                Suffix::Index(index) => {
                    // `p[1].price` is `p.price[1]`, and copies only that field (ADR 0023).
                    while let Some((_, Suffix::Field(field))) = suffixes.peek() {
                        let name = field.name().unwrap().text();
                        value = value.field(name).clone();
                        fields.push(name.to_owned());
                        suffixes.next();
                    }
                    let read = Read {
                        name: named.take(),
                        fields: &fields,
                        back: self.eval(index.index().unwrap(), frame).num(),
                        node: format!("{}.{place}", postfix.syntax().id().get()),
                    };
                    value = self.history(&read, &value, frame);
                    fields.clear();
                    self.pay_for(&value, up_to(part, index));
                }
                _ => panic!("the generator doesn't write {:?}", postfix.syntax().text()),
            }
            place = place.strict_add(1);
        }
        value
    }

    fn values_of(&mut self, call: CallSuffix<'a>, frame: &mut Frame) -> Vec<Value> {
        let mut values = Vec::new();
        for arg in call.args() {
            values.push(self.eval(arg.value().unwrap(), frame));
        }
        values
    }

    /// Calls `method` of the list `name`. Gives its value, and what it costs for the items that it moves, and for the
    /// copy of a `state` list that it causes.
    fn method(
        &mut self,
        (name, method): (&str, &str),
        args: &[Value],
        frame: &mut Frame,
    ) -> (Value, u32) {
        let path = format!("{}/{name}", frame.path);
        let is_state = frame.states.iter().any(|state| state == name);
        let Some(Value::List(list)) = frame.names.get_mut(name) else {
            panic!("`{name}` is a list");
        };
        let place = args.first().filter(|_| method != "push");
        let index = place.and_then(|counted| list.index(counted.num()));
        let mut moved = 0;
        match method {
            "size" | "at" => return (list.read(method, args), 0),
            "push" => {
                list.items.insert(0, args[0].clone());
                list.items.truncate(list.capacity);
            }
            "set" => {
                if let Some(at) = index {
                    list.items[at] = args[1].clone();
                }
            }
            "remove" => {
                if let Some(at) = index {
                    moved = list
                        .items
                        .iter()
                        .skip(at.strict_add(1))
                        .map(Value::size)
                        .sum();
                    list.items.remove(at);
                }
            }
            "clear" => list.items.clear(),
            _ => panic!("the generator doesn't call `{method}`"),
        }
        let mut units = moved.strict_div(8);
        // The first change of a run pays for the copy of a `state` list: what it held when the last bar closed.
        if is_state && self.looking.is_none() && self.changed.insert(path.clone()) {
            let before = self.kept.get(&path).and_then(|values| values.last());
            let copied = before.map_or(0, Value::size).strict_div(8);
            units = units.strict_add(copied);
        }
        (Value::Bool(false), units)
    }

    /// The value `read` reads, where `now` is what it reads on this bar.
    fn history(&mut self, read: &Read<'_>, now: &Value, frame: &Frame) -> Value {
        let path = match read.name {
            // The whole script shares its inputs.
            Some(found) if self.input_is_column(found).is_some() => format!("/{found}"),
            Some(found) => format!("{}/{found}", frame.path),
            None => format!("{}@{}", frame.pass_path, read.node),
        };
        if read.name.is_none() {
            self.now.insert(path.clone(), now.clone());
        }
        self.look_at(read, &path, now, frame);
        // The whole number that `back` is, found by trying each. `na`, a negative number and a bar
        // before the first match none.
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
            // A name is the script's or a parameter's before it's a built-in's.
            Some(found) if !frame.names.contains_key(found) => {
                read.field_of(&self.builtin(found, then))
            }
            _ => read.field_of(&self.kept[&path][then]),
        }
    }

    /// Notes the values that `read` keeps at `path`, while this looks for them. `now` is one of them.
    fn look_at(&mut self, read: &Read<'_>, path: &str, now: &Value, frame: &Frame) {
        let of_account = read
            .name
            .filter(|name| matches!(*name, "equity" | "position"));
        // Values of the bar and constants aren't kept.
        let is_free = read.name.is_some_and(|name| {
            !frame.names.contains_key(name) || self.input_is_column(name) == Some(true)
        });
        if let Some(paths) = self
            .looking
            .as_mut()
            .filter(|_| !is_free || of_account.is_some())
        {
            let fields = read.fields.iter();
            // The whole script shares its account.
            let start = of_account.unwrap_or(path).to_owned();
            let whole = fields.fold(start, |of, field| format!("{of}.{field}"));
            now.add_paths(&whole, paths);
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
        let at = up_to(postfix, call);
        let copied: u32 = args
            .iter()
            .filter(|(_, value)| name == "record" && matches!(value, Value::Record(_)))
            .map(|(_, value)| value.size())
            .sum();
        // `pow` costs 2 more than its call (LANGUAGE.md §8).
        let extra = if name == "pow" {
            2
        } else {
            copied.strict_div(8)
        };
        self.pay(written.strict_add(1).strict_add(extra), at);
        let nums = |given: &[(Option<String>, Value)]| -> Vec<f64> {
            given.iter().map(|(_, value)| value.num()).collect()
        };
        match name {
            "list" => Value::List(List {
                items: Vec::new(),
                capacity: (0..=40)
                    .zip(0_usize..)
                    .find(|(count, _)| same_number(f64::from(*count), args[0].1.num()))
                    .unwrap()
                    .1,
                empty: Box::new(Value::Num(f64::NAN)),
            }),
            "record" => {
                let fields = args
                    .into_iter()
                    .map(|(field, value)| (field.unwrap(), value));
                Value::Record(fields.collect())
            }
            "fade" => {
                let opacity = args[1].1.num();
                let color = args[0].1.color().filter(|_| !opacity.is_nan());
                Value::Color(color.map(|found| found.faded(opacity.clamp(0.0, 1.0))))
            }
            "mix" => {
                let pair = args[0].1.color().zip(args[1].1.color());
                Value::Color(
                    pair.map(|(a, b)| Color::Mix(Box::new(a), Box::new(b), args[2].1.num(), None)),
                )
            }
            "tr" => {
                let price = |column: &[f64], row: usize| column.get(row).copied().and_then(known);
                let (high, low) = (
                    price(self.bars.high, self.row),
                    price(self.bars.low, self.row),
                );
                let before = self
                    .row
                    .checked_sub(1)
                    .and_then(|row| price(self.bars.close, row));
                let ranges = high.zip(low).map(|(top, bottom)| {
                    let gaps = before.map(|close| (top - close).abs().max((bottom - close).abs()));
                    gaps.map_or(top - bottom, |gap| gap.max(top - bottom))
                });
                Value::Num(ranges.map_or(f64::NAN, finite))
            }
            _ if described(name).is_some() => self.indicator((name, call), args, at, frame),
            "min" | "max" => Value::Num(least_or_most(name, &nums(&args))),
            "round" => {
                let given = nums(&args);
                Value::Num(round(given[0], given.get(1).copied().unwrap_or(0.0)))
            }
            "abs" => Value::Num(nums(&args)[0].abs()),
            "sqrt" => Value::Num(finite(nums(&args)[0].sqrt())),
            "log" => Value::Num(log(nums(&args)[0])),
            "exp" => Value::Num(exp(nums(&args)[0])),
            "pow" => {
                let given = nums(&args);
                Value::Num(pow(given[0], given[1]))
            }
            "floor" => Value::Num(nums(&args)[0].floor()),
            "ceil" => Value::Num(nums(&args)[0].ceil()),
            _ => {
                let values = args.into_iter().map(|(_, value)| value).collect();
                let path = format!("{}>{}", frame.pass_path, call.syntax().id().get());
                self.calls.push((name.to_owned(), at));
                let value = self.function(name, values, path);
                self.calls.pop();
                // The name of a function that gives a list ends with what the list holds.
                let (_, kind) = name.split_once('_').unwrap_or((name, name));
                value.named(kind)
            }
        }
    }

    /// Draws the output `postfix` calls, or fires its alert or its order.
    fn output(&mut self, postfix: PostfixExpr<'a>, frame: &mut Frame) {
        let (Some(Expr::Name(called)), Some(Suffix::Call(call))) =
            (postfix.base(), postfix.suffixes().next())
        else {
            panic!("a call");
        };
        let name = called.name().unwrap().text();
        if matches!(name, "alert" | "enter" | "exit" | "cancel") {
            self.effect(name, call, up_to(postfix, call), frame);
            return;
        }
        let mut in_order = Vec::new();
        let mut named = BTreeMap::new();
        for arg in call.args() {
            let written = arg.value().unwrap();
            if arg.name().is_some_and(|found| found.text() == "text")
                || matches!(written, Expr::Text(_))
            {
                continue;
            }
            let value = self.eval(written, frame);
            match arg.name() {
                Some(found) => drop(named.insert(found.text(), value)),
                None => in_order.push(value),
            }
        }
        let written = u32::try_from(call.args().count()).unwrap();
        self.pay(written.strict_add(1), up_to(postfix, call));
        let defaults: &[(&str, &str)] = match name {
            "plot" => &[
                ("value", ""),
                ("color", "accent"),
                ("width", "1"),
                ("kind", "line"),
                ("dash", "solid"),
                ("offset", "0"),
            ],
            "hline" => &[("price", ""), ("color", "muted"), ("dash", "dashed")],
            "marker" => &[
                ("cond", ""),
                ("shape", "circle"),
                ("place", "above"),
                ("at", "na"),
                ("color", "accent"),
                ("offset", "0"),
            ],
            "fill" => &[
                ("a", ""),
                ("b", ""),
                ("color", "accent"),
                ("opacity", "0.1"),
            ],
            "paint_candles" => &[("color", "")],
            "paint_background" => &[("color", ""), ("opacity", "0.08")],
            "show" => &[("value", ""), ("color", "none")],
            _ => panic!("the generator doesn't call `{name}`"),
        };
        let mut given = in_order.into_iter();
        let values = defaults.iter().map(|(param, default)| {
            let value = match *default {
                "" => given.next().unwrap(),
                _ if *param == "width" && named.contains_key(param) => {
                    let width = named[param].num();
                    Value::Num(if width > 0.0 { width } else { 0.0 })
                }
                _ if *param == "opacity" && named.contains_key(param) => {
                    let opacity = named[param].num();
                    // `na` draws nothing, as 0% does.
                    let drawn = if opacity.is_nan() { 0.0 } else { opacity };
                    Value::Num(drawn.clamp(0.0, 1.0))
                }
                _ if named.contains_key(param) => named[param].clone(),
                "none" => Value::Color(None),
                "na" => Value::Num(f64::NAN),
                number if number.parse::<f64>().is_ok() => Value::Num(number.parse().unwrap()),
                constant => self.builtin(constant, 0),
            };
            ((*param).to_owned(), value)
        });
        let drawn = (name.to_owned(), values.collect());
        self.drawn.push(drawn);
    }

    /// Runs the function `name`, called at `path`.
    fn function(&mut self, name: &str, args: Vec<Value>, path: Path) -> Value {
        let script = Script::cast(self.tree.root()).unwrap();
        let mut names = self.inputs();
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
        let mut frame = Frame::new(path, names);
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

/// The name that `postfix` starts with, if it holds a list in `frame`.
fn holds_list<'a>(postfix: PostfixExpr<'a>, frame: &Frame) -> Option<&'a str> {
    let Some(Expr::Name(name)) = postfix.base() else {
        return None;
    };
    let text = name.name().unwrap().text();
    matches!(frame.names.get(text), Some(Value::List(_))).then_some(text)
}

/// `number`, unless it's `na`.
fn known(number: f64) -> Option<f64> {
    Some(number).filter(|found| found.is_finite())
}

/// Whether the pass `pass` of a loop from `from` to `to` runs: whether `from + pass` comes before the
/// end, in exact arithmetic (ADR 0014, "Instructions").
fn is_in_range(from: f64, pass: u32, to: f64, is_included: bool) -> bool {
    let step = f64::from(pass);
    let sum = from + step;
    match sum.partial_cmp(&to) {
        None | Some(Ordering::Greater) => false,
        Some(Ordering::Less) => true,
        // The exact sum may be on either side of the number it's rounded to. `error` is how far above
        // it is, which is always a number itself (Knuth, "The Art of Computer Programming", 4.2.2).
        Some(Ordering::Equal) => {
            let part = sum - from;
            let error = (from - (sum - part)) + (step - part);
            error < 0.0 || (is_included && error <= 0.0)
        }
    }
}

/// The part of `postfix` from its start to the end of `suffix`.
fn up_to<'a>(postfix: PostfixExpr<'a>, suffix: impl AstNode<'a>) -> Span {
    Span::new(postfix.syntax().span().start, suffix.syntax().span().end)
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
    if let (Value::Color(left), Value::Color(right)) = (a, b) {
        // `na` equals nothing.
        let are_same = left.is_some() && left == right;
        return match op {
            BinaryOp::Coalesce => Value::Color(left.clone().or_else(|| right.clone())),
            _ => Value::Bool(are_same == (op == BinaryOp::Equal)),
        };
    }
    let same = match (a, b) {
        (Value::Bool(left), Value::Bool(right)) => Some(left == right),
        (Value::Side(left), Value::Side(right)) => Some(left == right),
        _ => None,
    };
    if let Some(are_same) = same {
        return Value::Bool(are_same == (op == BinaryOp::Equal));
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
