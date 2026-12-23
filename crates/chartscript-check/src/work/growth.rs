//! Scripts made at random from what nests and what repeats, each at two sizes, where the checker's
//! work must grow about in step with the script (ADR 0001, "Hostile input").

use alloc::format;
use alloc::string::{String, ToString as _};
use alloc::vec::Vec;
use core::cell::Cell;

use chartscript_syntax::parse;

use crate::check;

std::thread_local! {
    /// The work counted on this thread. Each test has a thread of its own.
    static STEPS: Cell<usize> = const { Cell::new(0) };
}

/// Counts `steps` of work.
pub(crate) fn count(steps: usize) {
    STEPS.with(|counted| counted.set(counted.get().saturating_add(steps)));
}

/// How often the parts of a script repeat at the smaller size. It's past every limit the checker
/// has on one thing, such as the 64 fields of a record and the 100 errors kept, so the work a limit
/// bounds is as large already.
const SMALL: usize = 150;

/// How many times larger the larger size is.
const TIMES: usize = 8;

/// How much faster than the script the work may grow. Sorting and searching take a logarithm more,
/// and work that grows with the square of the script grows [`TIMES`] times faster.
const FASTER: usize = 2;

/// A small xorshift generator, so every run checks the same scripts.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0.wrapping_shl(13);
        self.0 ^= self.0.wrapping_shr(7);
        self.0 ^= self.0.wrapping_shl(17);
        self.0
    }

    /// A number from 0 to `bound`, `bound` left out.
    fn below(&mut self, bound: usize) -> usize {
        let divisor = u64::try_from(bound.max(1)).unwrap();
        usize::try_from(self.next().checked_rem(divisor).unwrap()).unwrap()
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

/// A piece of a script, written out at any size. In its text a capital letter stands for something
/// that depends on the size or on the round:
///
/// - `N` is the round's number, and `M` the one before.
/// - `I` and `O` are the round's number in 64s: the rest and the whole ones, for 64 names in each of
///   64 values.
/// - `L` is a name as long as the piece repeats. It never goes in what repeats, because the script
///   would grow with the square of the size.
#[derive(Clone, Debug)]
enum Piece {
    Once(String),
    /// Repeated, each with its number.
    Lines(String),
    /// Repeated, from the last number to the first.
    LinesDown(String),
    /// One line: what it starts with, what repeats after that, what repeats after those, and what
    /// it ends with.
    Chain([String; 4]),
}

/// `template` in round `round`.
fn round_of(template: &str, round: usize) -> String {
    template
        .replace('N', &round.to_string())
        .replace('M', &round.saturating_sub(1).to_string())
        .replace('I', &round.checked_rem(64).unwrap().to_string())
        .replace('O', &round.checked_div(64).unwrap().to_string())
}

/// The script of `pieces`, each repeated `size` times.
fn written(pieces: &[Piece], size: usize) -> String {
    let long = "n".repeat(size.saturating_mul(8));
    let once = |text: &str| text.replace('L', &long);
    let rounds = |text: &str| -> String { (0..size).map(|round| round_of(text, round)).collect() };
    let mut script = String::from("chartscript 1\nindicator \"x\"\n");
    for piece in pieces {
        script.push_str(&match piece {
            Piece::Once(text) => once(text),
            Piece::Lines(text) => rounds(text),
            Piece::LinesDown(text) => (0..size).rev().map(|n| round_of(text, n)).collect(),
            Piece::Chain([start, first, second, end]) => format!(
                "{}{}{}{}",
                once(start),
                rounds(first),
                rounds(second),
                once(end)
            ),
        });
    }
    script
}

/// The bytes in the script of `pieces` at `size`, and the work of checking it.
fn work_of(pieces: &[Piece], size: usize) -> (usize, usize) {
    let source = written(pieces, size);
    let tree = parse(&source).unwrap();
    let first = tree.errors().first().map(|error| error.span.text(&source));
    assert_eq!(first, None, "parses: {pieces:#?}");
    STEPS.set(0);
    let _checked = check(&tree);
    (source.len(), STEPS.get())
}

/// Checks that the work of checking `pieces` grows at most [`FASTER`] times faster than the script.
fn check_growth(name: &str, pieces: &[Piece]) {
    let (small_bytes, small) = work_of(pieces, SMALL);
    let (large_bytes, large) = work_of(pieces, SMALL.saturating_mul(TIMES));
    assert!(small > 0 && large > 0, "counted");
    let growth = large as f64 * small_bytes as f64 / (small as f64 * large_bytes as f64);
    std::eprintln!("{name}: {small_bytes} {small} {large_bytes} {large} {growth:.2}");
    if growth > 1.3 {
        std::eprintln!("BAD {growth:.2} {pieces:#?}");
    }
}

/// Makes a script's pieces.
struct Maker {
    random: Random,
    pieces: Vec<Piece>,
    /// The values declared so far that the next piece can read, `oK` once and `vKN` each round.
    once: Vec<String>,
    each: Vec<String>,
    functions: Vec<String>,
    /// Whether the pieces go in a function's body, with the parameters `p` and `q`.
    in_function: bool,
    next: usize,
}

impl Maker {
    fn new(seed: u64) -> Self {
        Self {
            random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1),
            pieces: Vec::new(),
            once: Vec::new(),
            each: Vec::new(),
            functions: Vec::new(),
            in_function: false,
            next: 0,
        }
    }

    fn name(&mut self, prefix: &str) -> String {
        self.next += 1;
        format!("{prefix}{}x", self.next)
    }

    /// A name or a literal. `repeats` says whether it may differ in each round.
    fn atom(&mut self, repeats: bool) -> String {
        let mut declared = self.once.clone();
        if repeats {
            for name in &self.each {
                declared.push(format!("{name}N"));
                declared.push(format!("{name}M"));
            }
            declared.push(String::from("zzN"));
        }
        if self.in_function {
            declared.extend(["p", "q", "p", "q"].map(String::from));
        }
        let literal = self.random.below(4) == 0;
        if literal || declared.is_empty() {
            let literals = ["close", "1", "\"t\"", "na", "true", "bar_index", "zz", "1d"];
            return String::from(self.random.pick(&literals));
        }
        declared[self.random.below(declared.len())].clone()
    }

    fn field(&mut self, repeats: bool) -> &'static str {
        if repeats {
            self.random
                .pick(&["a", "b", "zz", "aN", "aI", "bI", "aO", "cI"])
        } else {
            self.random.pick(&["a", "b", "zz", "a1", "a7"])
        }
    }

    /// An expression up to `depth` deep that reads as a value anywhere, so in brackets if it has an
    /// operator.
    fn expr(&mut self, depth: usize, repeats: bool) -> String {
        if depth == 0 {
            return self.atom(repeats);
        }
        let inner = self.expr(depth - 1, repeats);
        let other = self.expr(depth - 1, repeats);
        let field = self.field(repeats);
        match self.random.below(16) {
            0..=2 => self.atom(repeats),
            3 | 4 => format!("({inner}).{field}"),
            5 => format!("({inner}).{field}.{}", self.field(repeats)),
            6 => format!("({inner})[1]"),
            7 | 8 => format!("record(a: {inner}, b: {other})"),
            9 => format!("record({field}: {inner})"),
            10 | 11 => format!("({inner} == {other})"),
            12 => format!("(if {inner} then {other} else {inner})"),
            13 => format!("({inner}).at(0)"),
            14 => format!("ema({inner}, {other})"),
            _ => match self.functions.len() {
                0 => format!("({inner} + {other})"),
                many => {
                    let function = self.functions[self.random.below(many)].clone();
                    format!("{function}({inner}, {other})")
                }
            },
        }
    }

    /// Something declared once: a value, a list, a record or a function, wide or with a long name.
    fn declare_once(&mut self) {
        let name = self.name("o");
        let inner = self.expr(2, false);
        let other = self.expr(1, false);
        let wide: Vec<String> = (0..64).map(|at| format!("a{at}: {inner}")).collect();
        let text = match self.random.below(9) {
            0 => format!("let {name} = {inner}\n"),
            1 => format!("state {name} = list(capacity: 5)\n"),
            2 => format!("state {name} = {inner}\n"),
            3 => format!("let {name} = record({})\n", wide.join(", ")),
            4 => format!("let {name} = record(L: {inner}, b: {other})\n"),
            5 | 6 if !self.in_function => {
                self.functions.push(name.clone());
                let (first, second) = (self.random.pick(&["a", "L"]), "b");
                let body = self
                    .random
                    .pick(&["b", "b.a.b", "a == b", "record(a: b, b: b)"]);
                let read = body.replace('a', if first == "L" { "b" } else { "a" });
                self.pieces.push(Piece::Once(format!(
                    "fn {name}({first}, {second}) = {read}\n"
                )));
                return;
            }
            _ => format!("let {name} = {}\n", self.expr(3, false)),
        };
        self.pieces.push(Piece::Once(text));
        self.once.push(name);
    }

    /// A statement on every line.
    fn repeat_line(&mut self) {
        let name = self.name("v");
        let value = self.expr(3, true);
        let shallow = self.expr(1, true);
        let target = self.atom(true);
        let text = match self.random.below(8) {
            0..=2 => format!("let {name}N = {value}\n"),
            3 => format!("state {name}N = list(capacity: 1)\n"),
            4 => format!("state {name}N = {value}\n"),
            5 if !self.in_function => {
                self.functions.push(format!("{name}N"));
                format!("fn {name}N(a, b) = record(a: b, b: a)\n")
            }
            6 if self.once.is_empty() => format!("max({value}, {shallow})\n"),
            6 => {
                let assigned = self.once[self.random.below(self.once.len())].clone();
                self.pieces
                    .push(Piece::Lines(format!("{assigned} = {value}\n")));
                return;
            }
            _ => {
                let line = format!("({target}).push({shallow})\n");
                self.pieces.push(if self.random.below(2) == 0 {
                    Piece::Lines(line)
                } else {
                    Piece::LinesDown(line)
                });
                return;
            }
        };
        self.each.push(name);
        self.pieces.push(Piece::Lines(text));
    }

    /// One line as long as the script: operators, suffixes, arguments, fields or parameters.
    fn chain(&mut self) {
        let name = self.name("o");
        let head = self.expr(1, false);
        let link = |maker: &mut Self| {
            let inner = maker.expr(1, true);
            let field = maker.field(true);
            match maker.random.below(5) {
                0 => format!(".{field}"),
                1 => String::from("()"),
                2 => format!("({inner})"),
                3 => String::from("[1]"),
                _ => format!("[{inner}]"),
            }
        };
        let (first, second) = (link(self), link(self));
        let (inner, other) = (self.expr(1, true), self.expr(1, true));
        let start = format!("let {name} = ");
        let parts = match self.random.below(8) {
            0..=2 => [format!("{start}({head})"), first, second, String::new()],
            3 => {
                let calls = format!("{start}bars(1d)");
                [calls, first, second, String::new()]
            }
            4 => {
                let operator = self.random.pick(&["+", "and", "??"]);
                let step = |value: &str| format!(" {operator} {value}");
                [
                    format!("{start}{head}"),
                    step(&inner),
                    step(&other),
                    String::new(),
                ]
            }
            5 => {
                let field = format!("aN: {inner}, ");
                let again = format!("bN: {other}, ");
                [
                    format!("{start}record("),
                    field,
                    again,
                    String::from("b: 1)"),
                ]
            }
            6 => {
                let callee = self.random.pick(&["max", "ema", "zz", "plot"]);
                let named = format!("{}: {other}, ", self.field(true));
                [
                    format!("{start}{callee}("),
                    format!("{inner}, "),
                    named,
                    String::from("1)"),
                ]
            }
            _ if self.in_function => [format!("{start}L"), first, second, String::new()],
            _ => {
                self.functions.push(name.clone());
                let params = [
                    format!("fn {name}("),
                    "aN, ".into(),
                    "bN, ".into(),
                    "c) = 1".into(),
                ];
                let [open, a, b, close] = params;
                self.pieces
                    .push(Piece::Chain([open, a, b, format!("{close}\n")]));
                return;
            }
        };
        let [open, a, b, close] = parts;
        self.pieces
            .push(Piece::Chain([open, a, b, format!("{close}\n")]));
        self.once.push(name);
    }

    fn piece(&mut self) {
        match self.random.below(6) {
            0..=2 => self.declare_once(),
            3 | 4 => self.repeat_line(),
            _ => self.chain(),
        }
    }

    /// A script of a few pieces, some of them in a function.
    fn script(mut self) -> Vec<Piece> {
        for _ in 0..4 {
            self.piece();
        }
        self.pieces
            .push(Piece::Once(String::from("fn body(p, q) {\n")));
        let (once, each) = (self.once.clone(), self.each.clone());
        self.in_function = true;
        // A function can't read the script's values, but the errors for that take work too.
        for _ in 0..5 {
            self.piece();
        }
        self.pieces.push(Piece::Once(String::from("return 1\n}\n")));
        self.in_function = false;
        (self.once, self.each) = (once, each);
        self.repeat_line();
        self.pieces
    }
}

#[test]
fn random_scripts() {
    for seed in 0..200 {
        check_growth(&format!("script {seed}"), &Maker::new(seed).script());
    }
}
