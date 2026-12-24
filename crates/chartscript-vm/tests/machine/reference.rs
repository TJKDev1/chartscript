//! A script worked out straight from its syntax tree, one bar after another, to compare the VM with.
//!
//! It's written from LANGUAGE.md, and has its own code for everything but three things that are tested
//! elsewhere: the parser, the indicators' kernels (in the engine), and `round` (in `chartscript-maths`,
//! against exact decimals). It keeps every value of every bar, looks names up by their text, and counts
//! units as it goes (LANGUAGE.md §8). It covers what the generator writes, and panics on anything else.

#![expect(
    clippy::wildcard_enum_match_arm,
    clippy::too_many_lines,
    reason = "it covers what the generator writes, one arm for each construct, and panics on the rest"
)]

extern crate alloc;

use alloc::collections::{BTreeMap, BTreeSet};
use core::cmp::Ordering;

use achart_indicator_maths::{
    Adx, Atr, BandsOutput, Bar, BarsSince, Bbands, Cci, Change, Cross, CrossInput, Crossover,
    Crossunder, Donchian, Ema, Falling, HeikinAshi, Highest, Hma, Ichimoku, Indicator, Keltner,
    KeltnerInput, Linreg, Lowest, MAX_LENGTH, Macd, Mfi, PivotHigh, PivotLow, Rising, Rma, Roc,
    Rsi, Side as TrendSide, Sma, Stdev, Stoch, Sum, Supertrend, Vwma, VwmaInput, Wma,
};
use chartscript_maths::round;
use chartscript_syntax::ast::{
    AssignOp, AstNode, BinaryExpr, BinaryOp, Block, CallSuffix, Expr, FnBody, FnDecl, ForStmt,
    IfStmt, Item, PostfixExpr, Script, Stmt, Suffix, UnaryOp, WhenStmt,
};
use chartscript_syntax::{Span, SyntaxKind, SyntaxTree};
use chartscript_vm::{Account, Bars, Pass, Side, UNITS_PER_RUN};

/// A value. `na` is NaN.
#[derive(Clone, Debug)]
pub(crate) enum Value {
    Num(f64),
    Bool(bool),
    Side(Side),
    /// `None` is `na`.
    Color(Option<Color>),
    /// A constant such as `dashed`.
    Name(String),
    Record(BTreeMap<String, Value>),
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
            Self::Num(_) | Self::Bool(_) | Self::Side(_) | Self::Color(_) | Self::Name(_) => 1,
            Self::Record(fields) => fields.values().map(Self::size).sum(),
        }
    }

    /// The value of its type before the data (ADR 0005).
    fn empty(&self) -> Self {
        match self {
            Self::Num(_) => Self::Num(f64::NAN),
            Self::Bool(_) => Self::Bool(false),
            Self::Side(_) => Self::Side(Side::Flat),
            Self::Color(_) => Self::Color(None),
            Self::Name(_) => panic!("the generator reads no history of {self:?}"),
            Self::Record(fields) => {
                let empty = |(name, value): (&String, &Self)| (name.clone(), value.empty());
                Self::Record(fields.iter().map(empty).collect())
            }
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

/// The operation a run had no fuel left for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stop {
    pub(crate) at: Span,
    /// The calls that led there, the innermost first.
    pub(crate) calls: Vec<Caller>,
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
            self.stopped = Some(Stop {
                at,
                calls: self.calls.iter().rev().cloned().collect(),
            });
        }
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
                frame.names.insert(name, value);
            }
            Stmt::State(declaration) => {
                let first = self.eval(declaration.value().unwrap(), frame);
                self.pay_for(&first, at);
                let name = declaration.name().unwrap().text().to_owned();
                let path = format!("{}/{name}", frame.path);
                if let Some(paths) = &mut self.looking {
                    first.add_paths(&format!("state {path}"), paths);
                }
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
                self.pay_for(&value, at);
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
            Stmt::For(repeated) => return self.for_statement(repeated, frame),
            Stmt::When(event) => self.when(event, frame),
            Stmt::Return(returned) => {
                let value = self.eval(returned.value().unwrap(), frame);
                self.pay_for(&value, at);
                return Flow::Return(value);
            }
            Stmt::Expr(call) => {
                let Some(Expr::Postfix(postfix)) = call.expr() else {
                    panic!("the generator writes calls");
                };
                self.output(postfix, frame);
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

    /// Fires the alert or the order `call` of `name`, at `at`, unless it has fired on this bar.
    fn effect(&mut self, name: &str, call: CallSuffix<'a>, at: Span, frame: &mut Frame) {
        let mut fired = name.to_owned();
        let mut in_order = Vec::new();
        let mut named = BTreeMap::new();
        for arg in call.args() {
            let written = arg.value().unwrap();
            match (written, arg.name()) {
                (Expr::Text(text), _) => {
                    fired = format!("alert {}", text.syntax().text().trim_matches('"'));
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

    /// Runs the body of `repeated` once, with its variable at `value`.
    fn loop_pass(&mut self, repeated: ForStmt<'a>, value: f64, frame: &mut Frame) -> Flow {
        let name = repeated.variable().unwrap().text().to_owned();
        frame.names.insert(name, Value::Num(value));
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
                left = operator(op, &left, &value);
            }
        }
        left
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
        // `(x)[1]` is `x[1]`: brackets change nothing about what's kept.
        let mut base = postfix.base().unwrap();
        while let Expr::Paren(inner) = base {
            base = inner.expr().unwrap();
        }
        let mut suffixes = postfix.suffixes().peekable();
        // The name the next index reads: `x[1][2]` reads the history of `x`, and then of `x[1]`.
        let mut named = match base {
            Expr::Name(name) => Some(name.name().unwrap().text()),
            _ => None,
        };
        let mut value = if let (Some(name), Some(Suffix::Call(_))) = (named, suffixes.peek()) {
            suffixes.next();
            named = None;
            self.call(name, postfix, frame)
        } else {
            self.eval(base, frame)
        };
        // The fields read since the base or the last index. The next index reads their history.
        let mut fields: Vec<String> = Vec::new();
        let mut place = 0_usize;
        while let Some(suffix) = suffixes.next() {
            match suffix {
                Suffix::Field(field) => {
                    let name = field.name().unwrap().text();
                    value = value.field(name).clone();
                    fields.push(name.to_owned());
                }
                Suffix::Index(index) => {
                    // `p[1].price` is `p.price[1]`, and copies only that field (ADR 0023).
                    while let Some(Suffix::Field(field)) = suffixes.peek() {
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
                    self.pay_for(&value, up_to(postfix, index));
                }
                _ => panic!("the generator doesn't write {:?}", postfix.syntax().text()),
            }
            place = place.strict_add(1);
        }
        value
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
        self.pay(written.strict_add(1).strict_add(copied.strict_div(8)), at);
        let nums = |given: &[(Option<String>, Value)]| -> Vec<f64> {
            given.iter().map(|(_, value)| value.num()).collect()
        };
        match name {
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
            _ if lengths_of(name).is_some() => self.indicator((name, call), args, at, frame),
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
                let path = format!("{}>{}", frame.pass_path, call.syntax().id().get());
                self.calls.push((name.to_owned(), at));
                let value = self.function(name, values, path);
                self.calls.pop();
                value
            }
        }
    }

    /// The value of the indicator `name` on this bar, from its arguments on every bar so far. A new kernel of
    /// the engine goes through all of them, so nothing here depends on what the last run left.
    fn indicator(
        &mut self,
        (name, call): (&str, CallSuffix<'a>),
        args: Vec<(Option<String>, Value)>,
        at: Span,
        frame: &Frame,
    ) -> Value {
        let path = format!("{}>{}", frame.pass_path, call.syntax().id().get());
        let bar = |column: &[f64], row: usize| column.get(row).copied().and_then(known);
        let bars = (0..=self.row).map(|row| Bar {
            open: bar(self.bars.open, row),
            high: bar(self.bars.high, row),
            low: bar(self.bars.low, row),
            close: bar(self.bars.close, row),
            volume: bar(self.bars.volume, row),
        });
        let (mut values, lengths, multiple) = split_lengths(name, args);
        if name == "cci" && values.is_empty() {
            let sum =
                [self.bars.high, self.bars.low, self.bars.close].map(|column| column[self.row]);
            values.push(Value::Num(finite(sum.iter().sum::<f64>() / 3.0)));
        }
        let mut given = self.arguments.get(&path).cloned().unwrap_or_default();
        given.push(values.clone());
        if self.looking.is_none() {
            self.arguments_now.insert(path, values);
        }
        let paid = match name {
            "stoch" | "ichimoku" => 3,
            "pivot_high" | "pivot_low" => 2,
            "ema" | "rma" | "rsi" | "macd" | "atr" | "keltner" | "adx" | "supertrend" => 0,
            _ => 1,
        };
        self.pay(lengths.iter().take(paid).sum(), at);
        let number_at = |place: usize| {
            let on_bars = given.iter();
            on_bars.map(move |on_bar| on_bar.get(place).and_then(|value| known(value.num())))
        };
        let first = || number_at(0);
        let pairs = || {
            number_at(0)
                .zip(number_at(1))
                .map(|(a, b)| CrossInput { a, b })
        };
        let number = |found: Option<f64>| Value::Num(found.unwrap_or(f64::NAN));
        let record = |fields: &[(&str, Option<f64>)]| {
            let named = fields
                .iter()
                .map(|(field, value)| ((*field).to_owned(), number(*value)));
            Value::Record(named.collect())
        };
        let bands = |found: BandsOutput| {
            record(&[
                ("upper", found.upper),
                ("mid", found.mid),
                ("lower", found.lower),
            ])
        };
        let length = |place: usize| lengths[place];
        match name {
            "sma" => number(last_of(Sma::new(length(0)).unwrap(), first())),
            "ema" => number(last_of(Ema::new(length(0)).unwrap(), first())),
            "rma" => number(last_of(Rma::new(length(0)).unwrap(), first())),
            "wma" => number(last_of(Wma::new(length(0)).unwrap(), first())),
            "hma" => number(last_of(Hma::new(length(0)).unwrap(), first())),
            "vwma" => {
                let weighted = first().zip(bars).map(|(src, on_bar)| VwmaInput {
                    src,
                    volume: on_bar.volume,
                });
                number(last_of(Vwma::new(length(0)).unwrap(), weighted))
            }
            "rsi" => number(last_of(Rsi::new(length(0)).unwrap(), first())),
            "stoch" => {
                let new = Stoch::new(length(0), length(1), length(2)).unwrap();
                let found = last_of(new, bars);
                record(&[("k", found.k), ("d", found.d)])
            }
            "macd" => {
                let new = Macd::new(length(0), length(1), length(2)).unwrap();
                let found = last_of(new, first());
                record(&[
                    ("macd", found.macd),
                    ("signal", found.signal),
                    ("hist", found.hist),
                ])
            }
            "cci" => number(last_of(Cci::new(length(0)).unwrap(), first())),
            "mfi" => number(last_of(Mfi::new(length(0)).unwrap(), bars)),
            "roc" => number(last_of(Roc::new(length(0)).unwrap(), first())),
            "atr" => number(last_of(Atr::new(length(0)).unwrap(), bars)),
            "stdev" => number(last_of(Stdev::new(length(0)).unwrap(), first())),
            "bbands" => bands(last_of(Bbands::new(length(0), multiple).unwrap(), first())),
            "keltner" => {
                let new = Keltner::new(length(0), multiple, length(1)).unwrap();
                let inputs = first().zip(bars).map(|(src, whole_bar)| KeltnerInput {
                    src,
                    bar: whole_bar,
                });
                bands(last_of(new, inputs))
            }
            "supertrend" => {
                let found = last_of(Supertrend::new(multiple, length(0)).unwrap(), bars);
                let side = match found.side {
                    TrendSide::Flat => Side::Flat,
                    TrendSide::Long => Side::Long,
                    TrendSide::Short => Side::Short,
                };
                let line = (String::from("line"), number(found.line));
                Value::Record(BTreeMap::from([
                    line,
                    (String::from("side"), Value::Side(side)),
                ]))
            }
            "donchian" => bands(last_of(Donchian::new(length(0)).unwrap(), bars)),
            "adx" => {
                let found = last_of(Adx::new(length(0), length(1)).unwrap(), bars);
                record(&[
                    ("adx", found.adx),
                    ("plus", found.plus),
                    ("minus", found.minus),
                ])
            }
            "ichimoku" => {
                let new = Ichimoku::new(length(0), length(1), length(2)).unwrap();
                let found = last_of(new, bars);
                record(&[
                    ("conversion", found.conversion),
                    ("base", found.base),
                    ("span_a", found.span_a),
                    ("span_b", found.span_b),
                    ("lagging", found.lagging),
                ])
            }
            "heikin_ashi" => {
                let found = last_of(HeikinAshi::new(), bars);
                record(&[
                    ("open", found.open),
                    ("high", found.high),
                    ("low", found.low),
                    ("close", found.close),
                ])
            }
            "highest" => number(last_of(Highest::new(length(0)).unwrap(), first())),
            "lowest" => number(last_of(Lowest::new(length(0)).unwrap(), first())),
            "sum" => number(last_of(Sum::new(length(0)).unwrap(), first())),
            "change" => number(last_of(Change::new(length(0)).unwrap(), first())),
            "linreg" => number(last_of(Linreg::new(length(0), length(1)).unwrap(), first())),
            "bars_since" => {
                let holds = given.iter().map(|on_bar| on_bar[0].bool());
                number(last_of(BarsSince::new(), holds))
            }
            "crossover" => Value::Bool(last_of(Crossover::new(), pairs())),
            "crossunder" => Value::Bool(last_of(Crossunder::new(), pairs())),
            "cross" => Value::Bool(last_of(Cross::new(), pairs())),
            "rising" => Value::Bool(last_of(Rising::new(length(0)).unwrap(), first())),
            "falling" => Value::Bool(last_of(Falling::new(length(0)).unwrap(), first())),
            "pivot_high" => Value::Bool(last_of(
                PivotHigh::new(length(0), length(1)).unwrap(),
                first(),
            )),
            "pivot_low" => Value::Bool(last_of(
                PivotLow::new(length(0), length(1)).unwrap(),
                first(),
            )),
            _ => panic!("the reference doesn't know the indicator `{name}`"),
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

/// The lengths of the indicator `name`, each with its default, or `None` if it isn't one. BUILTINS.md §6 to §10.
fn lengths_of(name: &str) -> Option<&'static [(&'static str, u32)]> {
    Some(match name {
        "sma" | "ema" | "rma" | "wma" | "vwma" | "hma" | "rsi" | "roc" | "atr" | "stdev"
        | "highest" | "lowest" | "sum" | "rising" | "falling" => &[("length", 0)],
        "stoch" => &[("length", 14), ("k", 1), ("d", 3)],
        "macd" => &[("fast", 12), ("slow", 26), ("signal", 9)],
        "cci" | "bbands" | "donchian" => &[("length", 20)],
        "keltner" => &[("length", 20), ("atr_length", 10)],
        "supertrend" => &[("atr_length", 10)],
        "mfi" => &[("length", 14)],
        "change" => &[("length", 1)],
        "linreg" => &[("length", 0), ("offset", 0)],
        "adx" => &[("length", 14), ("smoothing", 14)],
        "ichimoku" => &[
            ("conversion", 9),
            ("base", 26),
            ("span_b", 52),
            ("shift", 26),
        ],
        "pivot_high" | "pivot_low" => &[("left", 5), ("right", 5)],
        "heikin_ashi" | "bars_since" | "crossover" | "crossunder" | "cross" => &[],
        _ => return None,
    })
}

/// The arguments `args` of the indicator `name` that can change from bar to bar, all its lengths, and its
/// `mult` or `factor`.
fn split_lengths(name: &str, args: Vec<(Option<String>, Value)>) -> (Vec<Value>, Vec<u32>, f64) {
    let params = lengths_of(name).unwrap();
    // The lengths come last, and the values before them have no names in what the generator writes.
    let values = match name {
        "crossover" | "crossunder" | "cross" => 2,
        "stoch" | "mfi" | "atr" | "donchian" | "adx" | "supertrend" | "ichimoku"
        | "heikin_ashi" => 0,
        _ => 1,
    };
    let mut varying = Vec::new();
    let mut multiple = if name == "supertrend" { 3.0 } else { 2.0 };
    let mut lengths: Vec<u32> = params.iter().map(|(_, default)| *default).collect();
    for (place, (param, value)) in args.into_iter().enumerate() {
        let by_name = |known: String| params.iter().position(|(own, _)| *own == known).unwrap();
        let is_length = param.as_ref().is_some_and(|known| known != "src");
        let is_multiple = param
            .as_deref()
            .is_some_and(|known| known == "mult" || known == "factor");
        if is_multiple {
            multiple = value.num();
        } else if place < values && !is_length {
            varying.push(value);
        } else {
            let length = param.map_or_else(|| place.strict_sub(values), by_name);
            lengths[length] = whole(value.num());
        }
    }
    (varying, lengths, multiple)
}

/// What `kernel` gives for the last of `inputs`, after all of those before it.
fn last_of<K: Indicator>(mut kernel: K, inputs: impl Iterator<Item = K::Input>) -> K::Output {
    inputs.map(|input| kernel.push(input)).last().unwrap()
}

/// `number`, unless it's `na`.
fn known(number: f64) -> Option<f64> {
    Some(number).filter(|found| found.is_finite())
}

/// The length `number`.
fn whole(number: f64) -> u32 {
    (0..=MAX_LENGTH)
        .find(|length| same_number(f64::from(*length), number))
        .unwrap()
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
