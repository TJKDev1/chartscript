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

/// Writes scripts whose types fit, so the checker takes nearly all of them.
#[derive(Debug)]
pub(crate) struct Writer {
    random: Random,
    /// The `let`s in scope, by type.
    numbers: Vec<String>,
    bools: Vec<String>,
    records: Vec<String>,
    /// The numbers whose history can be read here: names outside every block, and the bar's.
    historic: Vec<String>,
    /// Names made so far.
    made: usize,
    /// Levels of nesting left.
    room: usize,
    /// Whether the code is in a function, which can't read the bar's names of the script.
    in_function: bool,
    /// How often a part that's missing is written, out of 1,000.
    missing: usize,
}

impl Writer {
    /// A writer of scripts that differ by `seed`. `missing` in 1,000 numbers use a built-in that's
    /// missing.
    pub(crate) const fn new(seed: u64, missing: usize) -> Self {
        Self {
            random: Random(seed),
            numbers: Vec::new(),
            bools: Vec::new(),
            records: Vec::new(),
            historic: Vec::new(),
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
            self.numbers = vec![String::from("a"), String::from("n"), String::from("src")];
            self.bools = vec![String::from("b"), String::from("flag")];
            self.records = vec![String::from("r")];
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
        self.numbers = vec![
            String::from("n"),
            String::from("src"),
            String::from("bar_index"),
        ];
        self.bools = vec![String::from("flag"), String::from("is_closed")];
        self.records.clear();
        self.historic = ["close", "hl2", "src", "n", "bar_index"]
            .map(String::from)
            .to_vec();
        for _ in 0..6 {
            let statement = match self.random.below(4) {
                0 => self.keeping(3),
                1 => self.stateful_call(),
                _ => self.statement(3),
            };
            out.push_str(&statement);
        }
        out
    }

    /// A function that keeps `state` and reads the history of its parameters.
    fn stateful_function(&mut self, function: usize) -> String {
        self.numbers = vec![String::from("a"), String::from("n")];
        self.bools = vec![String::from("b"), String::from("flag")];
        self.records = vec![String::from("r")];
        self.historic = ["a", "r.x", "n", "low"].map(String::from).to_vec();
        let body: String = (0..3).map(|_| self.keeping(3)).collect();
        let result = self.number(3);
        format!(
            "fn g{function}(a: number, b: bool, r) {{\n{body}let last = r.y\nreturn {result}\n}}\n"
        )
    }

    /// A statement outside every block that keeps something from bar to bar.
    fn keeping(&mut self, functions: usize) -> String {
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        let value = self.number(functions);
        let out = match self.random.below(4) {
            0 => {
                let next = self.number(functions);
                format!("state {name} = {value}\n{name} = ({name}[1] ?? 0) + {next}\n")
            }
            1 => {
                let test = self.bool();
                let next = self.number(functions);
                format!("state {name} = {value}\nif {test} {{ {name} = {next} }}\n")
            }
            2 => {
                let back = self.index();
                format!("let {name} = ({value} + 1)[{back}]\n")
            }
            _ => {
                let read = self.known(|writer| &writer.historic);
                let back = self.index();
                format!("let {name} = {read}[{back}] ?? {value}\n")
            }
        };
        self.numbers.push(name.clone());
        self.historic.push(name);
        out
    }

    /// How many bars back to read: a constant, or a number that changes.
    fn index(&mut self) -> String {
        String::from(self.random.pick(&[
            "0",
            "1",
            "2",
            "3",
            "n",
            "n - 1",
            "bar_index",
            "close",
            "na + close",
        ]))
    }

    /// Calls of a function that keeps state, alone or in a loop that's unrolled.
    fn stateful_call(&mut self) -> String {
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        let function = self.random.below(2);
        let (a, b) = (self.number_name(), self.known(|writer| &writer.bools));
        let call = format!("g{function}({a}, {b}, record(x: {a} + 0, y: {b}))");
        let out = if self.random.below(2) == 0 {
            format!("let {name} = {call}\n")
        } else {
            format!("let {name} = 0\nfor i{name} in 0..n - 2 {{\n{name} += {call} + i{name}\n}}\n")
        };
        self.numbers.push(name.clone());
        self.historic.push(name);
        out
    }

    /// Statements whose names end with them.
    fn block(&mut self, functions: usize) -> String {
        let kept = (self.numbers.len(), self.bools.len(), self.records.len());
        let count = self.random.below(4);
        let mut out: String = (0..count).map(|_| self.statement(functions)).collect();
        if self.in_function && self.room < 3 && self.random.below(4) == 0 {
            let value = self.number(functions);
            writeln!(out, "return {value}").unwrap();
        }
        self.numbers.truncate(kept.0);
        self.bools.truncate(kept.1);
        self.records.truncate(kept.2);
        out
    }

    fn statement(&mut self, functions: usize) -> String {
        self.made = self.made.strict_add(1);
        let name = format!("v{}", self.made);
        match self.random.below(9) {
            0 | 1 => {
                let value = self.number(functions);
                self.numbers.push(name.clone());
                format!("let {name} = {value}\n")
            }
            2 => {
                let value = self.bool();
                self.bools.push(name.clone());
                format!("let {name} = {value}\n")
            }
            3 => {
                let value = self.record(functions);
                self.records.push(name.clone());
                format!("let {name} = {value}\n")
            }
            4 => {
                let value = self.number(functions);
                let op = self.random.pick(&["=", "+=", "-=", "*=", "/="]);
                let target = self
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
            return String::from(
                self.random
                    .pick(&["close[1]", "ema(close, n)", "exp(close)"]),
            );
        }
        if self.room == 0 {
            return match self.random.below(3) {
                0 => String::from(
                    self.random
                        .pick(&["1", "2.5", "1e300", "na", "close", "hl2"]),
                ),
                _ => self.known(|writer| &writer.numbers),
            };
        }
        self.room = self.room.strict_sub(1);
        let (a, b) = (self.number(functions), self.number(functions));
        let out = match self.random.below(9) {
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
            return self.known(|writer| &writer.bools);
        }
        self.room = self.room.strict_sub(1);
        let out = match self.random.below(5) {
            0 => format!("({} and {})", self.bool(), self.bool()),
            1 => format!("({} or {})", self.bool(), self.bool()),
            2 => format!("not ({})", self.bool()),
            3 => format!("(({}) is not na)", self.number_name()),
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
        self.known(|writer| &writer.numbers)
    }

    fn record(&mut self, functions: usize) -> String {
        if !self.records.is_empty() && (self.room == 0 || self.random.below(2) == 0) {
            return self.known(|writer| &writer.records);
        }
        let (x, y) = if self.room == 0 {
            (self.number_name(), self.known(|writer| &writer.bools))
        } else {
            (self.number(functions), self.bool())
        };
        if self.random.below(2) == 0 {
            format!("record(x: {x} + 0, y: {y})")
        } else {
            format!("record(y: {y}, x: {x} + 0)")
        }
    }

    fn known(&mut self, names: impl Fn(&Self) -> &Vec<String>) -> String {
        let count = names(self).len();
        let index = self.random.below(count);
        names(self)[index].clone()
    }
}
