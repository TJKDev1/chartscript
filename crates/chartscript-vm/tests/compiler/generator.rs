//! Scripts whose types fit, generated from the constructs the compiler has, so the checker takes
//! them all.

use core::fmt::Write as _;

/// A small xorshift generator, so every run checks the same cases.
#[derive(Debug)]
pub(crate) struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0.wrapping_shl(13);
        self.0 ^= self.0.wrapping_shr(7);
        self.0 ^= self.0.wrapping_shl(17);
        self.0
    }

    /// A number from 0 to `bound`, `bound` left out.
    fn below(&mut self, bound: usize) -> usize {
        let divisor = u64::try_from(bound).unwrap();
        usize::try_from(self.next().strict_rem(divisor)).unwrap()
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// Names of each type.
#[derive(Clone, Debug, Default)]
struct Names {
    numbers: Vec<String>,
    bools: Vec<String>,
    sides: Vec<String>,
    colors: Vec<String>,
    texts: Vec<String>,
    /// Records of a text `t`, a number `n` and a text `u`. They have no history yet (#25).
    notes: Vec<String>,
    /// Records of a number `x`, a bool `y` and a colour `z`.
    records: Vec<String>,
    /// Lists. A name starts with `ln` for one of numbers, `lb` for bools, `ls` for sides, `lc` for colours and `lr`
    /// for such records.
    lists: Vec<String>,
}

impl Names {
    fn new(numbers: &[&str], bools: &[&str], colors: &[&str], records: &[&str]) -> Self {
        let owned = |names: &[&str]| names.iter().copied().map(String::from).collect();
        Self {
            numbers: owned(numbers),
            bools: owned(bools),
            sides: owned(&SIDES),
            colors: owned(colors),
            texts: owned(&["word", "none"]),
            notes: Vec::new(),
            records: owned(records),
            lists: Vec::new(),
        }
    }
}

/// What the function being written gives.
#[derive(Clone, Copy, Debug)]
enum Gives {
    Number,
    Color,
    Record,
    Text,
}

/// Writes scripts whose types fit, so the checker takes nearly all of them.
#[derive(Debug)]
pub(crate) struct Writer {
    random: Random,
    /// The names in scope.
    known: Names,
    /// What can be read with history here: names outside every block, and the built-in values.
    historic: Names,
    /// The lists that the `for`s around the code go over, which can't change there.
    looped_over: Vec<String>,
    /// Names made so far.
    made: usize,
    /// Levels of nesting left.
    room: usize,
    /// Whether the code is in a function, which can't read the bar's names of the script.
    in_function: bool,
    /// Whether the code is in a `when`, which can fire alerts.
    in_when: bool,
    /// Whether the script is a strategy, which can place orders and read its account.
    is_strategy: bool,
    gives: Gives,
    /// How often a part that's missing is written, out of 1,000.
    missing: usize,
}

/// The sides, which every script has.
const SIDES: [&str; 3] = ["long", "short", "flat"];

/// Declares the texts that all code can read.
const TEXTS: &str = "let word = \"é bar\"\nlet none = \"\"\n";

/// Colours that a `mix` can always take, because none of them is a name that's assigned again.
const COLORS: [&str; 5] = ["up", "down", "tint", "#7c5cff", "#7c5cff80"];

/// What the name of a list starts with, which says what it holds ([`Names::lists`]).
const LIST_KINDS: [&str; 5] = ["ln", "lb", "ls", "lc", "lr"];

/// A function that gives a text it was given, or one it makes, and one that gives a whole record with texts.
const JOIN: &str = "\
fn join(p: bool, a, b) {
let both = \"{a}{b}\"
if p { return both }
return a
}
fn note(p: bool, a, b) {
if p { return a }
return record(t: b.u, n: b.n, u: a.t)
}
";

/// The functions that take and give lists of this kind: one gives one of two, one gives what a call or an `if`
/// expression gives, one gives a list of its own that it fills, and one a list that it keeps.
fn list_functions(kind: &str) -> String {
    format!(
        "\
fn pick_{kind}(p: bool, a, b) {{
if p {{ return a }}
return b
}}
fn swap_{kind}(p: bool, a, b) {{
return if p then pick_{kind}(p, b, a) else if a.size() > 1 then a else b
}}
fn again_{kind}(p: bool, a, b) {{
if p {{ return swap_{kind}(p, a, b) }}
return pick_{kind}(p, a, b)
}}
fn fill_{kind}(p: bool, v, a) {{
let {kind}own = list(capacity: 2)
{kind}own.push(v)
if p {{ return {kind}own }}
for i in a {{ {kind}own.push(i) }}
return {kind}own
}}
fn keep_{kind}(p: bool, v) {{
state {kind}kept = list(capacity: 3)
if p {{ {kind}kept.push(v) }}
return {kind}kept
}}
"
    )
}

impl Writer {
    /// A writer of scripts that differ by `seed`. `missing` in 1,000 numbers use a built-in that's
    /// missing.
    pub(crate) fn new(seed: u64, missing: usize) -> Self {
        Self {
            random: Random(seed),
            known: Names::default(),
            historic: Names::default(),
            looped_over: Vec::new(),
            made: 0,
            room: 3,
            in_function: false,
            in_when: false,
            is_strategy: false,
            gives: Gives::Number,
            missing,
        }
    }

    pub(crate) fn script(&mut self) -> String {
        self.is_strategy = self.random.below(3) == 0;
        let header = if self.is_strategy {
            "strategy \"g\", capital: 1_000"
        } else {
            "indicator \"g\""
        };
        let mut out = format!("chartscript 1\n{header}\n");
        out.push_str(
            "input n = 5 from 1 to 9 \"N\"\ninput flag = true \"F\"\ninput src = close \"S\"\n\
             input tint = accent \"T\"\n",
        );
        if self.is_strategy {
            out.push_str("input reward = 3R from 1R to 9R \"R\"\n");
        }
        for kind in LIST_KINDS {
            out.push_str(&list_functions(kind));
        }
        out.push_str(JOIN);
        out.push_str(&self.functions());
        for function in 0..2 {
            out.push_str(&self.stateful_function(function));
        }
        self.known = Names::new(
            &["n", "src", "bar_index"],
            &["flag", "is_closed"],
            &["tint", "paper"],
            &[],
        );
        self.historic = Names::new(
            &["close", "hl2", "src", "n", "bar_index"],
            &["is_closed", "flag"],
            &["tint", "muted"],
            &[],
        );
        if self.is_strategy {
            for names in [&mut self.known, &mut self.historic] {
                let numbers = ["equity", "position.size", "position.pnl"];
                names.numbers.extend(numbers.map(String::from));
                names.sides.push(String::from("position.side"));
                names.sides.push(String::from("whole.side"));
                names.numbers.push(String::from("whole.size"));
            }
            out.push_str("let whole = position[1]\n");
        }
        out.push_str(TEXTS);
        for _ in 0..7 {
            let statement = match self.random.below(7) {
                6 => self.when(),
                0 | 1 => self.keeping(3),
                2 => self.stateful_call(2),
                _ => self.statement(3),
            };
            out.push_str(&statement);
            if self.random.below(2) == 0 {
                out.push_str(&self.output());
            }
        }
        out.push_str(&self.output());
        out
    }

    /// A `when` of any form.
    fn when(&mut self) -> String {
        let condition = self.bool();
        let timing = self.random.pick(&[
            "",
            " on close",
            " on tick",
            " on every bar",
            " on every tick",
        ]);
        self.in_when = true;
        let block: String = (0..3).map(|_| self.block(3)).collect();
        self.in_when = false;
        format!("when {condition}{timing} {{\n{block}}}\n")
    }

    /// An alert, or an order in a strategy.
    fn effect(&mut self, name: &str) -> String {
        if self.is_strategy && self.random.below(3) > 0 {
            self.order()
        } else {
            match self.random.below(3) {
                0 => format!("alert({})\n", self.text(0)),
                _ => format!("alert(\"{}\")\n", self.message(name)),
            }
        }
    }

    /// The message of an alert, which can have values in it.
    fn message(&mut self, name: &str) -> String {
        match self.random.below(4) {
            0 => format!("{name} at {{{}}}", self.number(0)),
            1 => format!(
                "{{{}:0_2}}{{{}}}{{{}:1_0}} {name}",
                self.number(0),
                self.bool(),
                self.number(0)
            ),
            2 => format!(
                "{{{}:20}}{{{}}}",
                self.number_name(),
                self.choose(|writer| &writer.known.texts)
            ),
            _ => name.to_owned(),
        }
    }

    /// An order, with some of what it can leave out.
    fn order(&mut self) -> String {
        let (toward, amount, other) = (self.side(), self.number(0), self.number_name());
        let call = match self.random.below(10) {
            6 => format!(
                "enter({toward}, size: 1, stop_price: {other}, take: reward, limit: {amount})"
            ),
            7 => format!("enter({toward}, size: ({amount}), stop: 2%, take: {other})"),
            8 => String::from("exit(short, 50%)"),
            9 => format!("exit(long, size: {other})"),
            0 => format!("enter({toward}, size: {amount})"),
            1 => format!("enter({toward}, stop: {other}, take: 2R, size: 25%)"),
            2 => format!(
                "enter({toward}, size: {other}, take_price: {amount}, trail: 5%, limit: na)"
            ),
            3 => format!("exit(all, size: {amount})"),
            4 => String::from("exit(long)"),
            _ => String::from("cancel()"),
        };
        format!("{call}\n")
    }

    /// The functions that keep nothing: three that give a number, one a colour, one a record and one a text.
    fn functions(&mut self) -> String {
        let mut out = String::new();
        self.in_function = true;
        let functions = [
            ("f0", Gives::Number),
            ("f1", Gives::Number),
            ("f2", Gives::Number),
            ("c0", Gives::Color),
            ("p0", Gives::Record),
            ("t0", Gives::Text),
        ];
        for (function, (name, gives)) in functions.into_iter().enumerate() {
            self.gives = gives;
            self.known = Names::new(
                &["a", "n", "src"],
                &["b", "flag"],
                &["r.z", "muted"],
                &["r"],
            );
            // Any other history would make the function stateful, and it's called in branches.
            self.historic = Names::new(
                &["close", "src", "n"],
                &["is_closed", "flag"],
                &["tint", "warning"],
                &[],
            );
            // Each can call the numbered ones before it.
            let body = self.block(function.min(3));
            let result = self.given(function.min(3));
            writeln!(
                out,
                "fn {name}(a: number, b: bool, r) {{\n{TEXTS}{body}let last = r.y\nreturn {result}\n}}"
            )
            .unwrap();
        }
        self.in_function = false;
        out
    }

    /// A function that keeps `state` and reads the history of its parameters. The second one calls the
    /// first.
    fn stateful_function(&mut self, function: usize) -> String {
        self.known = Names::new(&["a", "n"], &["b", "flag"], &["r.z", "tint"], &["r"]);
        self.historic = Names::new(
            &["a", "r.x", "n", "low"],
            &["b", "r.y"],
            &["r.z", "tint"],
            &["r"],
        );
        let mut body: String = (0..3).map(|_| self.keeping(3)).collect();
        if function > 0 {
            body.push_str(&self.stateful_call(function));
        }
        let result = self.number(3);
        // Nothing after a `return` runs, or keeps anything.
        let unused = self
            .random
            .pick(&["", "state unused = 0\n", "let unused = (a + 1)[1]\n"]);
        format!(
            "fn g{function}(a: number, b: bool, r) {{\n{TEXTS}{body}let last = r.y\nreturn {result}\n{unused}}}\n"
        )
    }

    /// An indicator that gives a bool: an event of BUILTINS.md §10, or whether `supertrend` is long.
    fn bool_indicator(&mut self, a: &str, b: &str, length: &str) -> String {
        match self.random.below(8) {
            0 => format!("crossover({a}, {b})"),
            1 => format!("crossunder({a}, {b})"),
            2 => format!("cross({a}, {b})"),
            3 => format!("rising({a}, {length})"),
            4 => format!("falling({a}, {length})"),
            5 => format!("pivot_high({a}, left: 2, right: {length})"),
            6 => format!("pivot_low({a}, left: {length}, right: 1)"),
            _ => String::from("(supertrend(factor: 0.2, atr_length: 1).side == long)"),
        }
    }

    /// A call of a built-in of BUILTINS.md §4 and §6 to §9, or of a field of its record.
    fn indicator_number(&mut self, a: &str, length: &str) -> String {
        let averages = ["sma", "ema", "rma", "wma", "vwma", "rsi", "roc", "stdev"];
        let windows = ["highest", "lowest", "sum", "change"];
        match self.random.below(15) {
            0..=2 => format!("{}({a}, {length})", self.random.pick(&averages)),
            3 | 4 => format!("{}({a}, {length})", self.random.pick(&windows)),
            5 => format!("hma({a}, {length} + 1)"),
            6 => format!("linreg({a}, {length} + 1, offset: 2)"),
            7 => format!("bars_since({})", self.bool_name()),
            8 => format!(
                "macd({a}, fast: 1, slow: {length}, signal: 2).{}",
                self.random.pick(&["macd", "signal", "hist"])
            ),
            9 => format!(
                "stoch(length: {length}, d: 2).{}",
                self.random.pick(&["k", "d"])
            ),
            10 => format!(
                "adx(length: {length}, smoothing: 2).{}",
                self.random.pick(&["adx", "plus", "minus"])
            ),
            11 => format!(
                "ichimoku(conversion: 1, base: {length}, span_b: 3).{}",
                self.random.pick(&["base", "span_a", "span_b", "lagging"])
            ),
            12 => {
                let band = self.random.pick(&["upper", "mid", "lower"]);
                format!("bbands({a}, length: {length}, mult: n / 4).{band}")
            }
            13 => {
                let band = self.random.pick(&["upper", "mid", "lower"]);
                format!("keltner({a}, length: {length}, mult: 0.5, atr_length: 2).{band}")
            }
            _ => String::from(self.random.pick(&[
                "supertrend(factor: 0.2, atr_length: 1).line",
                "atr(3)",
                "tr()",
                "mfi(length: 2)",
                "donchian(length: 3).mid",
                "heikin_ashi().open",
                "heikin_ashi().low",
                "cci(length: 3)",
                "cci(src: close, length: 2)",
            ])),
        }
    }

    /// An indicator, which gives a number or a bool.
    fn indicator(&mut self) -> String {
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        // One in another, and one in a condition.
        let a = if self.random.below(4) == 0 {
            format!("ema({}, 2)", self.number(0))
        } else {
            self.number(0)
        };
        let b = self.number_name();
        let length = self.random.pick(&["1", "2", "3", "n", "n * 2 - 1"]);
        let is_bool = self.random.below(3) == 0;
        let call = if is_bool {
            let holds = self.bool_indicator(&a, &b, length);
            if self.random.below(3) == 0 {
                format!("{holds} and {}", self.bool_name())
            } else {
                holds
            }
        } else {
            self.indicator_number(&a, length)
        };
        let names = |of: &mut Names| {
            if is_bool {
                of.bools.push(name.clone());
            } else {
                of.numbers.push(name.clone());
            }
        };
        names(&mut self.known);
        names(&mut self.historic);
        if is_bool && self.random.below(3) == 0 {
            return format!("let {name} = false\nif {call} {{ {name} = true }}\n");
        }
        format!("let {name} = {call}\n")
    }

    /// Statements outside every block that keep something from bar to bar.
    fn keeping(&mut self, functions: usize) -> String {
        if self.random.below(4) == 0 {
            return self.indicator();
        }
        match self.random.below(8) {
            0 => return self.new_list("state", functions),
            1 => return self.item_history(),
            2 if self.random.below(2) == 0 => return self.kept_list(functions),
            _ => {}
        }
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        if self.random.below(6) == 0 {
            return self.value_when(&name, functions);
        }
        let back = self.index();
        match self.random.below(5) {
            2 => {
                let out = self.kept_color(&name, back);
                self.known.colors.push(name.clone());
                self.historic.colors.push(name);
                out
            }
            0 => {
                let out = self.kept_bool(&name, back);
                self.known.bools.push(name.clone());
                self.historic.bools.push(name);
                out
            }
            1 if self.random.below(2) == 0 => {
                let out = self.kept_side(&name, back);
                self.known.sides.push(name.clone());
                self.historic.sides.push(name);
                out
            }
            1 => {
                let out = self.kept_record(&name, back, functions);
                self.known.records.push(name.clone());
                self.add_record_fields(&name);
                self.historic.records.push(name);
                out
            }
            _ => {
                let out = self.kept_number(&name, back, functions);
                self.known.numbers.push(name.clone());
                self.historic.numbers.push(name);
                out
            }
        }
    }

    /// A `let` or a `state` of a list, a new one or a copy, and something for it to hold, which says what type its
    /// items have.
    fn new_list(&mut self, keyword: &str, functions: usize) -> String {
        let copied = if self.random.below(3) == 0 {
            self.list_value("l")
        } else {
            None
        };
        let (kind, value) = copied.unwrap_or_else(|| {
            let kind = self.random.pick(&LIST_KINDS);
            let capacity = self.random.pick(&["1", "2", "3", "n", "n * 2", "40"]);
            (kind.to_owned(), format!("list(capacity: {capacity})"))
        });
        self.made = self.made.strict_add(1);
        let name = format!("{kind}{}", self.made);
        let first = self.item(&kind, functions);
        let test = self.bool();
        self.known.lists.push(name.clone());
        format!("{keyword} {name} = {value}\nif {test} {{ {name}.push({first}) }}\n")
    }

    /// A copy of the list that a function keeps.
    fn kept_list(&mut self, functions: usize) -> String {
        self.made = self.made.strict_add(1);
        let kind = self.random.pick(&LIST_KINDS);
        let name = format!("{kind}{}", self.made);
        let (test, item) = (self.bool(), self.item(kind, functions));
        self.known.lists.push(name.clone());
        format!("let {name} = keep_{kind}({test}, {item})\n")
    }

    /// A list whose kind starts with `wanted`: its kind, and the code for it, which is a name or an expression that
    /// gives a list. `None` if no such list is in scope.
    fn list_value(&mut self, wanted: &str) -> Option<(String, String)> {
        let name = self.list_of(wanted, |_, _| true)?;
        let kind = name.split_at(2).0.to_owned();
        if self.room == 0 || self.random.below(4) > 0 {
            return Some((kind, name));
        }
        self.room = self.room.strict_sub(1);
        let (_, other) = self.list_value(&kind)?;
        let test = self.bool_name();
        let value = match self.random.below(7) {
            5 => format!("swap_{kind}({test}, {name}, {other})"),
            6 => format!("again_{kind}({test}, {name}, {other})"),
            0 | 1 => format!("(if {test} then {name} else {other})"),
            2 => format!("pick_{kind}({test}, list(capacity: 2), {other})"),
            3 => format!("fill_{kind}({test}, {}, {other})", self.item(&kind, 0)),
            _ => format!("pick_{kind}({test}, {name}, {other})"),
        };
        self.room = self.room.strict_add(1);
        Some((kind, value))
    }

    /// An item for a list of this kind.
    fn item(&mut self, kind: &str, functions: usize) -> String {
        match kind {
            "ln" => format!("{} + 0", self.number(functions)),
            "lb" => self.bool(),
            "ls" => self.side(),
            "lc" => self.color(),
            _ => self.record(functions),
        }
    }

    /// A list of this kind, if there's one that `suits`.
    fn list_of(&mut self, kind: &str, suits: impl Fn(&Self, &String) -> bool) -> Option<String> {
        let lists = self.known.lists.iter();
        let found: Vec<String> = lists
            .filter(|name| name.starts_with(kind) && suits(self, name))
            .cloned()
            .collect();
        (!found.is_empty()).then(|| found[self.random.below(found.len())].clone())
    }

    /// A place in a list, which may be outside it.
    fn place(&mut self) -> &'static str {
        self.random.pick(&[
            "0",
            "0",
            "1",
            "2",
            "n - 3",
            "bar_index",
            "close",
            "-close",
            "na + close",
            "1e300",
        ])
    }

    /// An item of a list of this kind, or `None` if there's no such list.
    fn item_of_list(&mut self, kind: &str) -> Option<String> {
        let (_, list) = self.list_value(kind)?;
        let place = if self.in_function {
            "round(a)"
        } else {
            self.place()
        };
        Some(format!("{list}.at({place})"))
    }

    /// A statement that changes a list, or nothing if there's none that can change here.
    fn list_change(&mut self, functions: usize) -> String {
        let can_change = |writer: &Self, name: &String| !writer.looped_over.contains(name);
        let Some(list) = self.list_of("l", can_change) else {
            return String::new();
        };
        let kind = list.split_at(2).0.to_owned();
        let place = if self.in_function {
            "round(a)"
        } else {
            self.place()
        };
        let call = match self.random.below(8) {
            0..=3 => format!("push({})", self.item(&kind, functions)),
            4 | 5 => format!("set({place}, {})", self.item(&kind, functions)),
            6 => format!("remove({place})"),
            _ => String::from("clear()"),
        };
        format!("{list}.{call}\n")
    }

    /// A new list, a change to one or a loop over one, whose variable gets its name from `name`.
    fn list_statement(&mut self, name: &str, functions: usize) -> String {
        match self.random.below(6) {
            0 => self.new_list("let", functions),
            1 | 2 if self.room > 0 => {
                self.room = self.room.strict_sub(1);
                let out = self.list_loop(name, functions);
                self.room = self.room.strict_add(1);
                out
            }
            _ => self.list_change(functions),
        }
    }

    /// A `for` over a list, or nothing if there's none.
    fn list_loop(&mut self, name: &str, functions: usize) -> String {
        let Some((kind, list)) = self.list_value("l") else {
            return String::new();
        };
        let kept = self.known.clone();
        // Nothing assigns a name that starts with an `i`.
        let variable = format!("i{name}");
        match kind.as_str() {
            "ln" => self.known.numbers.push(variable.clone()),
            "lb" => self.known.bools.push(variable.clone()),
            "ls" => self.known.sides.push(variable.clone()),
            "lc" => self.known.colors.push(variable.clone()),
            _ => self.known.records.push(variable.clone()),
        }
        // The body can change a list that's named in an `if` or a call, because the loop goes over a copy.
        self.looped_over.push(list.clone());
        let body = self.block(functions);
        self.looped_over.pop();
        self.known = kept;
        format!("for {variable} in {list} {{\n{body}}}\n")
    }

    /// The history of an item of a list, which is a value worked out for the read.
    fn item_history(&mut self) -> String {
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        let back = self.index();
        let Some((kind, list)) = self.list_value("l") else {
            return String::new();
        };
        let read = match kind.as_str() {
            "ln" => format!("{list}.at(0)[{back}]"),
            "lr" if self.random.below(2) == 0 => format!("({list}.at(1)).x[{back}]"),
            "lr" => format!("{list}.at(1).x[{back}]"),
            _ => format!("{list}.size()[{back}]"),
        };
        self.known.numbers.push(name.clone());
        self.historic.numbers.push(name.clone());
        format!("let {name} = {read}\n")
    }

    /// Adds the fields of the record `name` to what has a history.
    fn add_record_fields(&mut self, name: &str) {
        self.historic.numbers.push(format!("{name}.x"));
        self.historic.bools.push(format!("{name}.y"));
        self.historic.colors.push(format!("{name}.z"));
    }

    /// The name `name` with what `value_when` gives, which can be of any type.
    fn value_when(&mut self, name: &str, functions: usize) -> String {
        let test = self.bool();
        let (names, src): (fn(&mut Names) -> &mut Vec<String>, String) = match self.random.below(5)
        {
            0 => (|of| &mut of.numbers, self.number(functions)),
            1 => (|of| &mut of.bools, self.bool()),
            2 => (|of| &mut of.sides, self.side()),
            3 => (|of| &mut of.colors, self.color()),
            _ => {
                let src = self.record(functions);
                self.add_record_fields(name);
                (|of| &mut of.records, src)
            }
        };
        names(&mut self.known).push(name.to_owned());
        names(&mut self.historic).push(name.to_owned());
        let occurrence = self
            .random
            .pick(&["", ", occurrence: 1", ", occurrence: n - 1"]);
        format!("let {name} = value_when({test}, {src}{occurrence})\n")
    }

    fn kept_number(&mut self, name: &str, back: &str, functions: usize) -> String {
        let value = self.number(functions);
        let read = self.choose(|writer| &writer.historic.numbers);
        match self.random.below(6) {
            0 => {
                let next = self.number(functions);
                format!("state {name} = {value}\n{name} = ({name}[1] ?? 0) + {next}\n")
            }
            1 => {
                let (test, next) = (self.bool(), self.number(functions));
                format!("state {name} = {value}\nif {test} {{ {name} = {next} }}\n")
            }
            2 => format!("let {name} = ({value} + 1)[{back}]\n"),
            3 => {
                let test = self.bool();
                format!("let {name} = {value}\nif {test} {{ {name} = {read}[{back}] }}\n")
            }
            4 => {
                let end = self.random.pick(&["3", "n", "n - 2", "0"]);
                format!(
                    "let {name} = 0\nfor i{name} in 0..{end} {{ {name} += {read}[i{name}] ?? {value} }}\n"
                )
            }
            _ => match self.historic.records.last().cloned() {
                Some(record) if self.random.below(2) == 0 => {
                    format!("let {name} = ({record}[{back}]).x ?? {value}\n")
                }
                _ => format!("let {name} = {read}[{back}] ?? {value}\n"),
            },
        }
    }

    fn kept_bool(&mut self, name: &str, back: &str) -> String {
        let value = self.bool();
        match self.random.below(3) {
            0 => {
                let (test, before) = (self.bool(), self.bars_before());
                format!("state {name} = {value}\nif {test} {{ {name} = not {name}[{before}] }}\n")
            }
            1 => format!("let {name} = ({value})[{back}]\n"),
            _ => {
                let read = self.choose(|writer| &writer.historic.bools);
                format!("let {name} = {read}[{back}]\n")
            }
        }
    }

    fn kept_side(&mut self, name: &str, back: &str) -> String {
        let (value, other) = (self.side(), self.side());
        if self.random.below(2) == 0 {
            let test = self.bool();
            format!("state {name} = {value}\nif {test} {{ {name} = {other} }}\n")
        } else {
            let read = self.choose(|writer| &writer.historic.sides);
            format!("let {name} = {read}[{back}]\n")
        }
    }

    fn kept_color(&mut self, name: &str, back: &str) -> String {
        let (value, other, test) = (self.color(), self.color(), self.bool());
        match self.random.below(4) {
            0 => {
                let before = self.bars_before();
                format!(
                    "state {name} = {value}\nif {test} {{ {name} = fade({name}[{before}], 25%) }}\n"
                )
            }
            1 => format!("state {name} = {value}\nif {test} {{ {name} = {other} }}\n"),
            2 => format!("let {name} = ({value})[{back}]\n"),
            _ => {
                let read = self.choose(|writer| &writer.historic.colors);
                format!(
                    "let {name} = {value}\nif {test} {{ {name} = {read}[{back}] ?? {other} }}\n"
                )
            }
        }
    }

    fn kept_record(&mut self, name: &str, back: &str, functions: usize) -> String {
        let value = self.record(functions);
        if self.random.below(2) == 0 || self.historic.records.is_empty() {
            let (x, y, z) = (self.number(functions), self.bool(), self.color());
            let before = self.bars_before();
            format!(
                "state {name} = {value}\n{name} = record(x: ({name}[{before}].x ?? 0) + {x}, y: {y}, z: {z})\n"
            )
        } else {
            let read = self.choose(|writer| &writer.historic.records);
            format!("let {name} = {read}[{back}]\n")
        }
    }

    /// How many bars back to read: a constant, or a number that changes.
    fn index(&mut self) -> &'static str {
        self.random.pick(&[
            "0",
            "1",
            "2",
            "3",
            "n",
            "n - 1",
            "bar_index",
            "close",
            "na + close",
        ])
    }

    /// How many bars back a `state` can be read before it's assigned.
    fn bars_before(&mut self) -> &'static str {
        self.random.pick(&["1", "2", "3"])
    }

    /// Calls of one of the first `functions` functions that keep state, alone or in a loop that's
    /// unrolled.
    fn stateful_call(&mut self, functions: usize) -> String {
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        let function = self.random.below(functions);
        let (a, b) = (self.number_name(), self.bool_name());
        let z = self.color();
        let call = format!("g{function}({a}, {b}, record(x: {a} + 0, y: {b}, z: {z}))");
        let out = if self.random.below(2) == 0 {
            format!("let {name} = {call}\n")
        } else {
            format!("let {name} = 0\nfor i{name} in 0..n - 2 {{\n{name} += {call} + i{name}\n}}\n")
        };
        self.known.numbers.push(name.clone());
        self.historic.numbers.push(name);
        out
    }

    /// A value of the type the function being written gives.
    fn given(&mut self, functions: usize) -> String {
        match self.gives {
            Gives::Number => self.number(functions),
            Gives::Color => self.color(),
            // One that `r` isn't, so that the type of `r` doesn't depend on what this gives.
            Gives::Record => {
                let (x, y, z) = (self.number(functions), self.bool(), self.color());
                format!("record(x: {x} + 0, y: {y}, z: {z})")
            }
            Gives::Text => self.text(functions),
        }
    }

    /// Statements whose names end with them.
    fn block(&mut self, functions: usize) -> String {
        let kept = self.known.clone();
        let count = self.random.below(4);
        let mut out: String = (0..count).map(|_| self.statement(functions)).collect();
        if self.in_function && self.room < 3 && self.random.below(4) == 0 {
            let value = self.given(functions);
            writeln!(out, "return {value}").unwrap();
            if self.random.below(3) == 0 {
                out.push_str("let unused = intrabar_delta(1m)\n");
            }
        }
        self.known = kept;
        out
    }

    fn statement(&mut self, functions: usize) -> String {
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        if self.random.below(17) > 10 {
            return self.list_statement(&name, functions);
        }
        match self.random.below(13) {
            11 | 12 => self.text_statement(&name, functions),
            9 => {
                let value = self.color();
                self.known.colors.push(name.clone());
                format!("let {name} = {value}\n")
            }
            10 => self.color_assignment(),
            0 | 1 => {
                let value = self.number(functions);
                self.known.numbers.push(name.clone());
                format!("let {name} = {value}\n")
            }
            2 => {
                let value = self.bool();
                self.known.bools.push(name.clone());
                format!("let {name} = {value}\n")
            }
            3 => {
                let value = self.record(functions);
                self.known.records.push(name.clone());
                format!("let {name} = {value}\n")
            }
            4 => self.number_assignment(functions),
            5 | 6 if self.room > 0 => {
                self.room = self.room.strict_sub(1);
                let (first, second) = (self.bool(), self.bool());
                let blocks = [(); 3].map(|()| self.block(functions));
                self.room = self.room.strict_add(1);
                format!(
                    "if {first} {{\n{}}} else if {second} {{\n{}}} else {{\n{}}}\n",
                    blocks[0], blocks[1], blocks[2]
                )
            }
            7 if self.room > 0 => {
                self.room = self.room.strict_sub(1);
                let (from, to) = (self.number(functions), self.number(functions));
                let dots = self.random.pick(&["..", "..="]);
                let body = self.block(functions);
                self.room = self.room.strict_add(1);
                format!("for {name} in {from}{dots}{to} {{\n{body}}}\n")
            }
            _ if self.in_when => self.effect(&name),
            _ if self.in_function => {
                let (test, value) = (self.bool(), self.given(functions));
                format!("if {test} {{ return {value} }}\n")
            }
            _ => String::new(),
        }
    }

    /// Changes the last number declared, if the script has one of its own.
    fn number_assignment(&mut self, functions: usize) -> String {
        let value = self.number(functions);
        let op = self.random.pick(&["=", "+=", "-=", "*=", "/="]);
        let last = self.known.numbers.last();
        last.filter(|name| name.starts_with('v'))
            .map_or_else(String::new, |found| format!("{found} {op} {value}\n"))
    }

    /// Gives a new value to one of the last colours declared, if there's one.
    fn color_assignment(&mut self) -> String {
        let value = self.color();
        let targets = self.known.colors.iter().rev();
        let own: Vec<String> = targets
            .filter(|known| known.starts_with('v'))
            .take(3)
            .cloned()
            .collect();
        if own.is_empty() {
            return String::new();
        }
        let target = &own[self.random.below(own.len())];
        format!("{target} = {value}\n")
    }

    /// A statement that declares or assigns a text or a record with texts, called `name` if it's new.
    fn text_statement(&mut self, name: &str, functions: usize) -> String {
        match self.random.below(6) {
            0 | 1 => {
                let value = self.text(functions);
                self.known.texts.push(name.to_owned());
                format!("let {name} = {value}\n")
            }
            2 => self.text_assignment(functions),
            3 => {
                let value = self.note(functions);
                self.known.notes.push(name.to_owned());
                format!("let {name} = {value}\n")
            }
            4 => {
                let value = self.note(functions);
                let last = self.known.notes.last();
                last.map_or_else(String::new, |found| format!("{found} = {value}\n"))
            }
            // Twice as long on each pass, so it can get too long.
            _ => {
                let (value, passes) = (self.text(0), self.random.pick(&["2", "n", "n * 2"]));
                self.known.texts.push(name.to_owned());
                format!(
                    "let {name} = {value}\nfor i{name} in 0..{passes} {{ {name} = \"{{{name}}}{{{name}}}\" }}\n"
                )
            }
        }
    }

    /// Gives a new value to the last text declared, or adds one to it with `+=`, if the script has one of its own.
    fn text_assignment(&mut self, functions: usize) -> String {
        let value = self.text(functions);
        let op = self.random.pick(&["=", "+="]);
        let last = self.known.texts.last();
        last.filter(|name| name.starts_with('v'))
            .map_or_else(String::new, |found| format!("{found} {op} {value}\n"))
    }

    /// A record with texts.
    fn note(&mut self, functions: usize) -> String {
        let made = format!(
            "record(t: {}, n: {} + 0, u: {})",
            self.text(functions),
            self.number_name(),
            self.choose(|writer| &writer.known.texts)
        );
        if self.known.notes.is_empty() {
            return made;
        }
        let (a, b) = [(); 2]
            .map(|()| self.choose(|writer| &writer.known.notes))
            .into();
        let test = self.bool_name();
        match self.random.below(4) {
            0 => made,
            1 => format!("(if {test} then {a} else {made})"),
            2 => format!("note({test}, {a}, {b})"),
            _ => a,
        }
    }

    /// A text. What's in braces can't have a text written out in it (GRAMMAR.md §2).
    fn text(&mut self, functions: usize) -> String {
        let name = self.choose(|writer| &writer.known.texts);
        if self.room == 0 {
            return name;
        }
        self.room = self.room.strict_sub(1);
        let out = match self.random.below(13) {
            12 => {
                let other = self.choose(|writer| &writer.known.texts);
                format!("\"{{{name} + {other}}}{{{other}}}\"")
            }
            10 => format!("({name} + {})", self.text(functions)),
            11 => format!(
                "({} + {name} + {})",
                self.text(functions),
                self.text(functions)
            ),
            9 => {
                let field = self.random.pick(&["t", "u"]);
                format!("({}).{field}", self.note(functions))
            }
            0 => format!("\"{{{name}}} at {{{}}}\"", self.number(functions)),
            1 => format!(
                "\"{{{}:1}}{{{name}}}{{{}}}{{{name}}}\"",
                self.number_name(),
                self.bool_name()
            ),
            2 => format!(
                "(if {} then {} else {})",
                self.bool(),
                self.text(functions),
                self.text(functions)
            ),
            3 => format!("record(t: {}, x: 1, s: {name}).t", self.text(functions)),
            4 if !self.in_function => {
                let (a, b) = (self.number_name(), self.bool_name());
                format!("t0({a}, {b}, {})", self.record(0))
            }
            5 => format!(
                "join({}, {name}, {})",
                self.bool_name(),
                self.text(functions)
            ),
            6 => String::from(self.random.pick(&["\"\"", "\"up\"", "\"16 characters é\""])),
            _ => name,
        };
        self.room = self.room.strict_add(1);
        out
    }

    fn number(&mut self, functions: usize) -> String {
        if self.random.below(1_000) < self.missing {
            return String::from(
                self.random
                    .pick(&["intrabar_delta(1m)", "intrabar_high_time(1m)"]),
            );
        }
        if self.room == 0 {
            return match self.random.below(3) {
                0 => String::from(
                    self.random
                        .pick(&["1", "2.5", "1e300", "na", "close", "hl2"]),
                ),
                _ => self.number_name(),
            };
        }
        self.room = self.room.strict_sub(1);
        let (a, b) = (self.number(functions), self.number(functions));
        let out = match self.random.below(13) {
            11 => match self.list_value("l") {
                Some((_, list)) => format!("{list}.size()"),
                None => a,
            },
            12 => {
                let item = self.item_of_list("ln");
                // Brackets around the item change nothing.
                let (open, close) = [("", ""), ("(", ")")][self.random.below(2)];
                let record = self.item_of_list("lr");
                let field = record.map(|found| format!("{open}{found}{close}.x"));
                item.or(field).unwrap_or(a)
            }
            0..=2 => {
                let op = self.random.pick(&["+", "-", "*", "/", "mod", "??"]);
                format!("({a} {op} {b})")
            }
            3 => format!("-({a})"),
            4 => format!(
                "{}({a}, {b})",
                self.random.pick(&["min", "max", "round", "pow"])
            ),
            5 => format!(
                "{}({a})",
                self.random
                    .pick(&["abs", "sqrt", "floor", "ceil", "exp", "log"])
            ),
            6 => format!("(if {} then {a} else {b})", self.bool()),
            7 => format!("{}.x", self.record(functions)),
            8 => format!("{}({a}, {b}, n)", self.random.pick(&["min", "max"])),
            9 => {
                let read = self.choose(|writer| &writer.historic.numbers);
                format!("{read}[{}]", self.index())
            }
            _ if functions > 0 => {
                let function = self.random.below(functions);
                let (test, record) = (self.bool(), self.record(functions));
                format!("f{function}({a}, {test}, {record})")
            }
            _ => a,
        };
        self.room = self.room.strict_add(1);
        out
    }

    fn bool(&mut self) -> String {
        if self.room == 0 {
            return self.bool_name();
        }
        self.room = self.room.strict_sub(1);
        let out = match self.random.below(13) {
            12 => {
                let op = self.random.pick(&["==", "!="]);
                // Names alone, because this bool can end up in a `{…}`, where no text can be written out (GRAMMAR.md §2).
                let [a, b, c] = [(); 3].map(|()| self.choose(|writer| &writer.known.texts));
                match self.random.below(2) {
                    0 => format!("({a} {op} {b})"),
                    _ => format!("({a} + {b} {op} {c} + {a})"),
                }
            }
            11 => {
                let field = self.item_of_list("lr").map(|record| format!("{record}.y"));
                let item = self.item_of_list("lb").or(field);
                item.unwrap_or_else(|| self.bool_name())
            }
            9 => format!(
                "(({}) is {}na)",
                self.color(),
                self.random.pick(&["", "not "])
            ),
            10 => {
                let op = self.random.pick(&["==", "!="]);
                format!("({} {op} {})", self.color(), self.color())
            }
            0 => format!("({} and {})", self.bool(), self.bool()),
            1 => format!("({} or {})", self.bool(), self.bool()),
            2 => format!("not ({})", self.bool()),
            3 => format!("(({}) is not na)", self.number_name()),
            4 => format!("(({}) is na)", self.number_name()),
            5 => {
                let op = self.random.pick(&["==", "!="]);
                format!("({} {op} {})", self.bool(), self.bool_name())
            }
            6 => {
                let op = self.random.pick(&["==", "!="]);
                format!("({} {op} {})", self.side(), self.side())
            }
            7 => {
                let read = self.choose(|writer| &writer.historic.bools);
                format!("{read}[{}]", self.index())
            }
            _ => {
                let op = self.random.pick(&["<", "<=", ">", ">=", "==", "!="]);
                format!("({} {op} {})", self.number_name(), self.number_name())
            }
        };
        self.room = self.room.strict_add(1);
        out
    }

    /// A number that isn't written as a bare `na`, which can't be compared.
    fn number_name(&mut self) -> String {
        self.choose(|writer| &writer.known.numbers)
    }

    fn bool_name(&mut self) -> String {
        self.choose(|writer| &writer.known.bools)
    }

    fn side(&mut self) -> String {
        let (a, b) = [(); 2]
            .map(|()| self.choose(|writer| &writer.known.sides))
            .into();
        if self.random.below(4) == 0
            && let Some(item) = self.item_of_list("ls")
        {
            return item;
        }
        if self.room > 0 && self.random.below(3) == 0 {
            format!("(if {} then {a} else {b})", self.bool_name())
        } else {
            a
        }
    }

    fn color(&mut self) -> String {
        let name = self.choose(|writer| &writer.known.colors);
        if self.room == 0 {
            return name;
        }
        self.room = self.room.strict_sub(1);
        let out = match self.random.below(10) {
            9 => {
                let field = self.item_of_list("lr").map(|record| format!("{record}.z"));
                self.item_of_list("lc").or(field).unwrap_or(name)
            }
            8 if !self.in_function => {
                let (a, b) = (self.number_name(), self.bool_name());
                format!("c0({a}, {b}, {})", self.record(0))
            }
            0 => format!(
                "fade({}, {})",
                self.color(),
                self.random.pick(&["25%", "100%"])
            ),
            1 => {
                let (a, b) = (self.random.pick(&COLORS), self.random.pick(&COLORS));
                format!("mix({a}, {b}, {})", self.random.pick(&["0%", "50%"]))
            }
            2 => format!("({} ?? {})", self.color(), self.color()),
            3 => {
                let test = self.bool_name();
                format!("(if {test} then {} else {})", self.color(), self.color())
            }
            4 => format!("(if {} then up else na)", self.bool_name()),
            5 => format!("{}.z", self.record(0)),
            6 => {
                let read = self.choose(|writer| &writer.historic.colors);
                format!("{read}[{}]", self.index())
            }
            _ => name,
        };
        self.room = self.room.strict_add(1);
        out
    }

    /// A call that draws, with some of what it can leave out.
    fn output(&mut self) -> String {
        self.made = self.made.strict_add(1);
        let title = format!("\"O{}\"", self.made);
        let (a, b) = (self.number(3), self.number_name());
        let (test, color) = (self.bool(), self.color());
        let call = match self.random.below(10) {
            0 => format!("plot({a}, {title})"),
            1 => format!(
                "plot({a}, {title}, dash: if {test} then dashed else dotted, color: {color}, width: {b})"
            ),
            2 => format!("plot({a}, {title}, kind: if {test} then steps else line, offset: n - 9)"),
            3 => format!("hline(n / 2, {title}, color: {color})"),
            4 => format!("marker({test}, {title}, text: \"m\", color: {color})"),
            5 => format!(
                "marker({test}, {title}, at: {b}, place: if {test} then below else above, shape: square)"
            ),
            6 => format!("fill({a}, {b}, color: {color}, opacity: if {test} then -25% else 150%)"),
            7 => format!("paint_candles({color})"),
            8 => format!("paint_background({color})"),
            _ if self.random.below(2) == 0 => format!("show(\"r\", {title}, {a})"),
            _ => format!("show(\"r\", {title}, {test}, color: {color})"),
        };
        format!("{call}\n")
    }

    fn record(&mut self, functions: usize) -> String {
        if !self.known.records.is_empty() && (self.room == 0 || self.random.below(2) == 0) {
            return self.choose(|writer| &writer.known.records);
        }
        if !self.in_function && self.room > 0 && self.random.below(4) == 0 {
            self.room = self.room.strict_sub(1);
            let (a, b) = (self.number_name(), self.bool_name());
            let call = format!("p0({a}, {b}, {})", self.record(0));
            self.room = self.room.strict_add(1);
            return call;
        }
        if self.random.below(4) == 0
            && let Some(item) = self.item_of_list("lr")
        {
            return item;
        }
        let z = self.color();
        let (x, y) = if self.room == 0 {
            (self.number_name(), self.bool_name())
        } else {
            (self.number(functions), self.bool())
        };
        if self.random.below(2) == 0 {
            format!("record(x: {x} + 0, y: {y}, z: {z})")
        } else {
            format!("record(y: {y}, z: {z}, x: {x} + 0)")
        }
    }

    fn choose(&mut self, names: impl Fn(&Self) -> &Vec<String>) -> String {
        let count = names(self).len();
        let index = self.random.below(count);
        names(self)[index].clone()
    }
}
