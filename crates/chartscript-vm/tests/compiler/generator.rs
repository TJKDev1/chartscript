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
    /// Records of a number `x` and a bool `y`.
    records: Vec<String>,
}

impl Names {
    fn new(numbers: &[&str], bools: &[&str], sides: &[&str], records: &[&str]) -> Self {
        let owned = |names: &[&str]| names.iter().copied().map(String::from).collect();
        Self {
            numbers: owned(numbers),
            bools: owned(bools),
            sides: owned(sides),
            records: owned(records),
        }
    }
}

/// Writes scripts whose types fit, so the checker takes nearly all of them.
#[derive(Debug)]
pub(crate) struct Writer {
    random: Random,
    /// The names in scope.
    known: Names,
    /// What can be read with history here: names outside every block, and the built-in values.
    historic: Names,
    /// Names made so far.
    made: usize,
    /// Levels of nesting left.
    room: usize,
    /// Whether the code is in a function, which can't read the bar's names of the script.
    in_function: bool,
    /// How often a part that's missing is written, out of 1,000.
    missing: usize,
}

/// The sides, which every script has.
const SIDES: [&str; 3] = ["long", "short", "flat"];

impl Writer {
    /// A writer of scripts that differ by `seed`. `missing` in 1,000 numbers use a built-in that's
    /// missing.
    pub(crate) fn new(seed: u64, missing: usize) -> Self {
        Self {
            random: Random(seed),
            known: Names::default(),
            historic: Names::default(),
            made: 0,
            room: 3,
            in_function: false,
            missing,
        }
    }

    pub(crate) fn script(&mut self) -> String {
        let mut out = String::from("chartscript 1\nindicator \"g\"\n");
        out.push_str(
            "input n = 5 from 1 to 9 \"N\"\ninput flag = true \"F\"\ninput src = close \"S\"\n",
        );
        self.in_function = true;
        for function in 0..3 {
            self.known = Names::new(&["a", "n", "src"], &["b", "flag"], &SIDES, &["r"]);
            // Any other history would make the function stateful, and it's called in branches.
            self.historic = Names::new(&["close", "src", "n"], &["is_closed", "flag"], &SIDES, &[]);
            let body = self.block(function);
            let result = self.number(function);
            writeln!(
                out,
                "fn f{function}(a: number, b: bool, r) {{\n{body}let last = r.y\nreturn {result}\n}}"
            )
            .unwrap();
        }
        self.in_function = false;
        for function in 0..2 {
            out.push_str(&self.stateful_function(function));
        }
        self.known = Names::new(
            &["n", "src", "bar_index"],
            &["flag", "is_closed"],
            &SIDES,
            &[],
        );
        self.historic = Names::new(
            &["close", "hl2", "src", "n", "bar_index"],
            &["is_closed", "flag"],
            &SIDES,
            &[],
        );
        for _ in 0..7 {
            let statement = match self.random.below(6) {
                0 | 1 => self.keeping(3),
                2 => self.stateful_call(2),
                _ => self.statement(3),
            };
            out.push_str(&statement);
        }
        out
    }

    /// A function that keeps `state` and reads the history of its parameters. The second one calls the
    /// first.
    fn stateful_function(&mut self, function: usize) -> String {
        self.known = Names::new(&["a", "n"], &["b", "flag"], &SIDES, &["r"]);
        self.historic = Names::new(&["a", "r.x", "n", "low"], &["b", "r.y"], &SIDES, &["r"]);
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
            "fn g{function}(a: number, b: bool, r) {{\n{body}let last = r.y\nreturn {result}\n{unused}}}\n"
        )
    }

    /// Statements outside every block that keep something from bar to bar.
    fn keeping(&mut self, functions: usize) -> String {
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        let back = self.index();
        match self.random.below(4) {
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
                self.historic.numbers.push(format!("{name}.x"));
                self.historic.bools.push(format!("{name}.y"));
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
            _ => format!("let {name} = {read}[{back}] ?? {value}\n"),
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

    fn kept_record(&mut self, name: &str, back: &str, functions: usize) -> String {
        let value = self.record(functions);
        if self.random.below(2) == 0 || self.historic.records.is_empty() {
            let (x, y) = (self.number(functions), self.bool());
            let before = self.bars_before();
            format!(
                "state {name} = {value}\n{name} = record(x: ({name}[{before}].x ?? 0) + {x}, y: {y})\n"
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
        let call = format!("g{function}({a}, {b}, record(x: {a} + 0, y: {b}))");
        let out = if self.random.below(2) == 0 {
            format!("let {name} = {call}\n")
        } else {
            format!("let {name} = 0\nfor i{name} in 0..n - 2 {{\n{name} += {call} + i{name}\n}}\n")
        };
        self.known.numbers.push(name.clone());
        self.historic.numbers.push(name);
        out
    }

    /// Statements whose names end with them.
    fn block(&mut self, functions: usize) -> String {
        let kept = self.known.clone();
        let count = self.random.below(4);
        let mut out: String = (0..count).map(|_| self.statement(functions)).collect();
        if self.in_function && self.room < 3 && self.random.below(4) == 0 {
            let value = self.number(functions);
            writeln!(out, "return {value}").unwrap();
            if self.random.below(3) == 0 {
                out.push_str("let unused = exp(close)\n");
            }
        }
        self.known = kept;
        out
    }

    fn statement(&mut self, functions: usize) -> String {
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        match self.random.below(9) {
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
            4 => {
                let value = self.number(functions);
                let op = self.random.pick(&["=", "+=", "-=", "*=", "/="]);
                let target = self
                    .known
                    .numbers
                    .last()
                    .cloned()
                    .filter(|last| last.starts_with('v'));
                target.map_or_else(String::new, |found| format!("{found} {op} {value}\n"))
            }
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
            _ if self.in_function => {
                let (test, value) = (self.bool(), self.number(functions));
                format!("if {test} {{ return {value} }}\n")
            }
            _ => String::new(),
        }
    }

    fn number(&mut self, functions: usize) -> String {
        if self.random.below(1_000) < self.missing {
            return String::from(self.random.pick(&[
                "exp(close)",
                "log(close)",
                "pow(close, 2)",
                "ema(close, 3)",
            ]));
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
        let out = match self.random.below(11) {
            0..=2 => {
                let op = self.random.pick(&["+", "-", "*", "/", "mod", "??"]);
                format!("({a} {op} {b})")
            }
            3 => format!("-({a})"),
            4 => format!("{}({a}, {b})", self.random.pick(&["min", "max", "round"])),
            5 => format!(
                "{}({a})",
                self.random.pick(&["abs", "sqrt", "floor", "ceil"])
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
        let out = match self.random.below(9) {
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
        if self.room > 0 && self.random.below(3) == 0 {
            format!("(if {} then {a} else {b})", self.bool_name())
        } else {
            a
        }
    }

    fn record(&mut self, functions: usize) -> String {
        if !self.known.records.is_empty() && (self.room == 0 || self.random.below(2) == 0) {
            return self.choose(|writer| &writer.known.records);
        }
        let (x, y) = if self.room == 0 {
            (self.number_name(), self.bool_name())
        } else {
            (self.number(functions), self.bool())
        };
        if self.random.below(2) == 0 {
            format!("record(x: {x} + 0, y: {y})")
        } else {
            format!("record(y: {y}, x: {x} + 0)")
        }
    }

    fn choose(&mut self, names: impl Fn(&Self) -> &Vec<String>) -> String {
        let count = names(self).len();
        let index = self.random.below(count);
        names(self)[index].clone()
    }
}
