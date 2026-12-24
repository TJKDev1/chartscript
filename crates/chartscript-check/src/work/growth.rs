//! Scripts at two sizes, where the checker's work must grow about in step with the script (ADR
//! 0001, "Hostile input"): those that once took far longer than their size, and scripts made at
//! random from what nests and what repeats.
//!
//! It counts steps instead of taking the time, so the result is the same on every machine.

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
    STEPS.set(STEPS.get().saturating_add(steps));
}

/// How often the parts of a script repeat at the smaller size. It's past every limit the checker
/// has on one thing, such as the 64 fields of a record and the 100 errors kept, so work that a
/// limit bounds is at its most already.
const SMALL: usize = 150;

/// How many times more often they repeat at the larger size.
const TIMES: usize = 8;

/// A piece of a script, written out at any size. A capital letter in its text stands for something
/// that depends on the size or on the round:
///
/// - `N` is the round's number, and `M` the one before. `B` is the one before too, but `base` in
///   round 0, for a chain that starts at a declaration of its own.
/// - `I` and `O` are the round's number in 64s, the rest and the whole ones, for 64 fields in each
///   of several values.
/// - `L` is a name that's longer the larger the size. It never goes in what repeats, because the
///   script would then grow with the square of the size.
#[derive(Clone, Debug)]
enum Piece {
    Once(String),
    /// Repeated, from round 0 up.
    Up(String),
    /// Repeated, from the last round down to 0.
    Down(String),
    /// A start, two texts that each repeat, one after the other, and an end.
    Chain([String; 4]),
}

fn once(text: &str) -> Piece {
    Piece::Once(String::from(text))
}

fn up(text: &str) -> Piece {
    Piece::Up(String::from(text))
}

fn down(text: &str) -> Piece {
    Piece::Down(String::from(text))
}

fn chain(texts: [&str; 4]) -> Piece {
    Piece::Chain(texts.map(String::from))
}

/// `text` in round `round`.
fn in_round(text: &str, round: usize) -> String {
    text.replace('N', &round.to_string())
        .replace('M', &round.saturating_sub(1).to_string())
        .replace(
            'B',
            &round
                .checked_sub(1)
                .map_or_else(|| String::from("base"), |before| before.to_string()),
        )
        .replace('I', &round.checked_rem(64).unwrap().to_string())
        .replace('O', &round.checked_div(64).unwrap().to_string())
}

/// `piece` at `size`.
fn written(piece: &Piece, size: usize) -> String {
    let single = |text: &str| text.replace('L', &"n".repeat(size.saturating_mul(8)));
    let rounds = |text: &str| -> String { (0..size).map(|at| in_round(text, at)).collect() };
    match piece {
        Piece::Once(text) => single(text),
        Piece::Up(text) => rounds(text),
        Piece::Down(text) => (0..size).rev().map(|at| in_round(text, at)).collect(),
        Piece::Chain([start, first, second, end]) => {
            [single(start), rounds(first), rounds(second), single(end)].concat()
        }
    }
}

/// How many bytes the script of `pieces` has at `size`, and how many steps checking it takes.
fn measured(pieces: &[Piece], size: usize) -> (usize, usize) {
    let body: String = pieces.iter().map(|piece| written(piece, size)).collect();
    let source = format!("chartscript 1\nindicator \"x\"\n{body}");
    let tree = parse(&source).unwrap();
    let wrong = tree.errors().first().map(|error| error.message(&source));
    assert!(wrong.is_none(), "{} in {pieces:#?}", wrong.unwrap());
    STEPS.set(0);
    let _checked = check(&tree);
    (source.len(), STEPS.get())
}

/// Checks that from the smaller size to the larger, the work of checking `pieces` grows at most
/// half as much again as the script. Sorting and searching take a logarithm more, and work that
/// grows with the square of the script grows [`TIMES`] times as much.
fn check_growth(name: &str, pieces: &[Piece]) {
    let (small_bytes, small) = measured(pieces, SMALL);
    let (large_bytes, large) = measured(pieces, SMALL.saturating_mul(TIMES));
    assert!(small > SMALL, "{name}: {small} steps counted");
    assert!(
        large.saturating_mul(small_bytes).saturating_mul(2)
            <= small.saturating_mul(large_bytes).saturating_mul(3),
        "{name}: from {small} steps for {small_bytes} bytes to {large} for {large_bytes}, in \
         {pieces:#?}"
    );
}

/// A record of 64 fields, `a0` to `a63`, each `value`.
fn wide(value: &str) -> String {
    let fields: Vec<String> = (0..64).map(|at| format!("a{at}: {value}")).collect();
    format!("record({})", fields.join(", "))
}

/// The end of a function's body.
const END: &str = "return 1\n}\n";

/// Checks each of `cases`, a name and the pieces of its script.
fn check_all<const COUNT: usize>(cases: [(&str, Vec<Piece>); COUNT]) {
    for (name, pieces) in cases {
        check_growth(name, &pieces);
    }
}

// The scripts that once took far longer than their size, and one or more for each limit that bounds
// the checker's work.

#[test]
fn long_names() {
    check_all([
        (
            "reads beside a long field name",
            Vec::from([once("let p = record(b: 1, L: 2)\n"), up("let yN = p.b\n")]),
        ),
        (
            "a call of a call of a long name",
            Vec::from([chain(["let y = L", "()", "", "\n"])]),
        ),
        (
            "arguments after a long name",
            Vec::from([chain(["let y = max(L: 1", ", 1", "", ")\n"])]),
        ),
        (
            "arguments of a function with a long name",
            Vec::from([
                once("fn L() = 1\n"),
                chain(["let y = L(1", ", 1", "", ")\n"]),
            ]),
        ),
    ]);
}

#[test]
fn fields_of_what_is_not_known_yet() {
    check_all([
        (
            "fields of an unknown parameter, compared with another",
            Vec::from([once("fn f(p, q) {\n"), up("let bN = q == p.a\n"), once(END)]),
        ),
        (
            "fields of an unknown parameter, compared with `na`",
            Vec::from([
                once("fn f(p) {\n"),
                up("let bN = p.a\nlet cN = p is na\n"),
                once(END),
            ]),
        ),
        (
            "many fields of an unknown parameter",
            Vec::from([once("fn f(p) {\n"), up("let xN = p.aN\n"), once(END)]),
        ),
        (
            "two parameters with too many fields to merge",
            Vec::from([
                once("fn f(p, q) {\n"),
                up("let xN = p.aO.bI\nlet yN = q.aO.bI\n"),
                up("let zN = p == q\n"),
                once(END),
            ]),
        ),
        (
            "two parameters that differ in the last of many fields",
            Vec::from([
                once("fn f(p, q) {\n"),
                up("let xN = p.aO.bI\nlet yN = q.aO.bI\n"),
                up("let vN = p.z.bI\nlet wN = q.z.cI\n"),
                up("let zN = p == q\n"),
                once(END),
            ]),
        ),
    ]);
}

#[test]
fn large_records() {
    let deep = |inside: &str| format!("{}{inside}{}", "record(a: ".repeat(60), ")".repeat(60));
    check_all([
        (
            "a record of many fields",
            Vec::from([chain([
                "let r = record(",
                "aN: 1, ",
                "",
                "a5: 1, z: 1 + \"a\")\n",
            ])]),
        ),
        (
            "records that double through lists",
            Vec::from([
                up("state lN = list(capacity: 1)\n"),
                up("let rN = record(a: lM.at(0), b: lM.at(0))\n"),
                down("lN.push(rN)\n"),
                up("let hN = rN[1]\n"),
            ]),
        ),
        (
            "a deep record that doesn't fit",
            Vec::from([
                Piece::Once(format!("fn f(p) = p{} + 1\n", ".a".repeat(60))),
                Piece::Once(format!("let r = {}\n", deep("\"x\""))),
                up("f(r)\nf(record(a: r))\n"),
            ]),
        ),
        (
            "list items linked in a row",
            Vec::from([
                up("state lN = list(capacity: 1)\n"),
                up("lN.push(lM.at(0))\n"),
                down("lN.push(lM.at(0))\n"),
            ]),
        ),
    ]);
}

#[test]
fn errors_and_assignments_of_large_types() {
    check_all([
        (
            "errors about a large type",
            Vec::from([
                once("state l1 = list(capacity: 1)\nstate l2 = list(capacity: 1)\n"),
                Piece::Once(format!("let r3 = {}\n", wide("l2.at(0)"))),
                Piece::Once(format!("let r2 = {}\n", wide("l1.at(0)"))),
                Piece::Once(format!("let r1 = {}\n", wide("1"))),
                once("l2.push(r2)\nl1.push(r1)\n"),
                once("let r4 = r1\n"),
                chain(["let y = r3", " and r3", "", "\n"]),
                up("let xN = r3 and r3\nlet hN = r3[1]\nr3 = r4\n"),
            ]),
        ),
        (
            "assignments of a large type that doesn't fit",
            Vec::from([
                once("state l1 = list(capacity: 1)\nstate m1 = list(capacity: 1)\n"),
                Piece::Once(format!("state r2 = {}\n", wide("l1.at(0)"))),
                Piece::Once(format!("let s2 = {}\n", wide("m1.at(0)"))),
                Piece::Once(format!("let r1 = {}\n", wide("1"))),
                Piece::Once(format!("let s1 = {}\n", wide("\"t\""))),
                once("l1.push(r1)\nm1.push(s1)\n"),
                up("r2 = s2\n"),
            ]),
        ),
        (
            "assignments of a record to one of its fields",
            Vec::from([
                Piece::Once(format!("state r = {}\n", wide("1"))),
                Piece::Once(format!("let s = {}\n", wide("r"))),
                up("r = s\n"),
            ]),
        ),
    ]);
}

#[test]
fn long_signatures() {
    check_all([
        (
            "a long signature",
            Vec::from([
                chain(["fn f(", "aN, ", "", "b) = 1\n"]),
                up("f()\nf(zz: 1)\n"),
            ]),
        ),
        (
            "a long call of a long signature",
            Vec::from([
                chain(["fn f(", "aN, ", "", "b) = 1\n"]),
                chain(["let y = f(", "aN: 1, ", "1, ", "1)\n"]),
                chain(["let z = f(", "1, ", "", "1)\n"]),
            ]),
        ),
        (
            "a length that reads many parameters",
            Vec::from([
                chain(["fn f(", "aN, ", "", "b) {\n"]),
                chain(["let m = 0", " + aN", "", "\n"]),
                up("let tN = ema(close, m)\n"),
                once(END),
            ]),
        ),
        (
            "a loop's bound that reads many parameters",
            Vec::from([
                chain(["fn f(", "aN, ", "", "b) {\n"]),
                chain(["for i in 0..0", " + aN", "", " {\n"]),
                up("let tN = ema(close, 3)\n"),
                once("}\n"),
                once(END),
            ]),
        ),
    ]);
}

#[test]
fn constants_passed_on() {
    check_all([
        (
            "a loop's bound that reads one parameter many times",
            Vec::from([
                once("fn f(n) {\n"),
                chain(["for i in 0..n", " + n", "", " {\n"]),
                up("let tN = ema(close, 3)\n"),
                once("}\n"),
                once(END),
                once("let a = f(2)\nlet b = f(bar_index)\n"),
            ]),
        ),
        (
            "functions that each pass a loop's bound to the one before",
            Vec::from([
                once("fn fbase(n) {\nfor i in 0..n {\nlet t = ema(close, 3)\n}\nreturn 1\n}\n"),
                up("fn fN(n) = fB(n + 1)\n"),
                up("let yN = fN(close)\n"),
            ]),
        ),
        (
            "lengths that each add 1 to the one before",
            Vec::from([
                once("let abase = 1\n"),
                up("let aN = aB + 1\n"),
                up("let sN = sma(close, aN)\n"),
            ]),
        ),
        (
            "an input passed as many lengths",
            Vec::from([
                once("input n = 14 from 1 to 20_000 \"n\"\n"),
                up("let aN = sma(close, n)\n"),
            ]),
        ),
        (
            "an input passed as many shares",
            Vec::from([
                once("input s = 150% \"s\"\n"),
                up("plot(1, \"p\", color: mix(down, up, s))\n"),
            ]),
        ),
        (
            "a parameter passed on as many lengths",
            Vec::from([
                once("fn f0(n) {\n"),
                up("let tN = ema(close, n) + sma(close, n)\n"),
                once(END),
                up("let yN = f0(N)\n"),
            ]),
        ),
    ]);
}

#[test]
fn history_errors_and_warnings() {
    check_all([
        (
            "fields of `bars(…)`, then history",
            Vec::from([chain(["let y = bars(1d)", ".a", "[1]", "\n"])]),
        ),
        (
            "reads of history",
            Vec::from([once("let a = close\n"), up("let bN = a[N] + close[1]\n")]),
        ),
        (
            "stateful calls in blocks",
            Vec::from([up("if true {\nlet aN = ema(close, 3)\n}\n")]),
        ),
        (
            "strategy values in an indicator",
            Vec::from([up("let eN = equity\n")]),
        ),
        (
            "an error from each pass",
            Vec::from([up(
                "let bN = zz\nlet cN = 1 + \"t\"\nlet dN = close[-1]\nalert(\"x\")\n\
                 let eN = ema(close, 0)\n",
            )]),
        ),
        (
            "warnings",
            Vec::from([
                once("let line = hl2\n"),
                up("plot(line, \"lN\", kind: line)\n"),
            ]),
        ),
    ]);
}

/// How many steps each line more of `line` takes, after `before`.
fn steps_for_each(before: &str, line: &str) -> usize {
    let pieces = [once(before), up(line)];
    let (_, small) = measured(&pieces, SMALL);
    let (_, large) = measured(&pieces, SMALL.saturating_mul(TIMES));
    large
        .checked_sub(small)
        .unwrap()
        .checked_div(SMALL.saturating_mul(TIMES.saturating_sub(1)))
        .unwrap()
}

// ADR 0001, "Hostile input": a record's fields are checked once, not on every read of its history.
#[test]
fn a_read_of_a_large_record_takes_no_longer() {
    let large = format!("let p = {}\n", wide("close"));
    let line = "let qN = p[1]\n";
    let small = steps_for_each("let p = record(a: close)\n", line);
    assert_eq!(steps_for_each(&large, line), small);
}

// ADR 0001, "Hostile input": two types of 64 records of 64 records of 64 fields are compared as
// far as the step limit, and not all through.
#[test]
fn comparing_large_types_stops_at_a_limit() {
    let [first, second] = ["r", "s"].map(|name| {
        let item = |list: usize| wide(&format!("{name}{list}.at(0)"));
        let (inner, middle, outer) = (wide("1"), item(1), item(2));
        format!(
            "state {name}1 = list(capacity: 1)\nstate {name}2 = list(capacity: 1)\n\
             let {name}3 = {outer}\n{name}2.push({middle})\n{name}1.push({inner})\n"
        )
    });
    let before = [first, second].concat();
    let steps = steps_for_each(&before, "let eN = if true then r3 else s3\n");
    assert!(steps < 5_000, "{steps} steps for each line");
}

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
        let divisor = u64::try_from(bound).unwrap();
        usize::try_from(self.next().checked_rem(divisor).unwrap()).unwrap()
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

// The texts a random script is made of. In them, `$e` stands for an expression, `$v` for a name or
// a literal, `$f` for a field, `$w` for 64 fields, and `$x` for a new name, which what comes after
// may read.

/// Expressions, in brackets where an operator could join what's beside them.
const EXPRESSIONS: [&str; 18] = [
    "$v",
    "$v",
    "($e).$f",
    "($e).$f.$f",
    "($e)[1]",
    "($e)[$e]",
    "($e).at(0)",
    "$v($e, $e)",
    "$v($f: $e)",
    "record(a: $e, b: $e)",
    "record($f: $e, a: $e)",
    "($e == $e)",
    "($e + $e)",
    "($e is na)",
    "(if $e then $e else $e)",
    "ema($e, $e)",
    "max($e, $e)",
    "fade($e, $e)",
];

const LITERALS: [&str; 9] = ["close", "1", "0.5", "\"t\"", "na", "true", "up", "1d", "zz"];

/// What's declared once.
const DECLARATIONS: [&str; 7] = [
    "let $x = $e\n",
    "let $x = record($w)\n",
    "let $x = record(L: $e, b: $e)\n",
    "state $x = $e\n",
    "state $x = list(capacity: 5)\n",
    "let $x = L.a\n",
    "let $x = L($e, L: $e)\n",
];

/// Functions, which only go at the top level.
const FUNCTIONS: [&str; 5] = [
    "fn $x(a, b) = a\n",
    "fn $x(a, b) = a.b.a == b\n",
    "fn $x(a, b) = record(a: b, b: a)\n",
    "fn $x(L, b) = ema(close, b)\n",
    "fn $x(a, b) {\nif a { return b }\nreturn a.b\n}\n",
];

/// Lines that repeat.
const LINES: [&str; 11] = [
    "let $x = $e\n",
    "let $x = $e\n",
    "let $x = $v.$f.$f\n",
    "let $x = $v == $v\n",
    "state $x = list(capacity: 1)\n",
    "state $x = $e\n",
    "($v).push($e)\n",
    "$v($e, $e)\n",
    "plot($e, \"P\", color: $e)\n",
    "for iN in 0..$v {\nlet $x = ema(close, $v)\n}\n",
    "if $e {\nlet $x = $e\n}\n",
];

/// Lines as long as the script: how each starts, what repeats and how it ends.
const LONG_LINES: [[&str; 3]; 10] = [
    ["let $x = $e", "$s", "\n"],
    ["let $x = bars(1d)", "$s", "\n"],
    ["let $x = L", "$s", "\n"],
    ["let $x = 0", " + $e", "\n"],
    ["let $x = true", " and $e", "\n"],
    ["let $x = $v", " ?? $e", "\n"],
    ["let $x = record(", "aN: $e, ", "b: 1)\n"],
    ["let $x = $v(", "$e, ", "1)\n"],
    ["let $x = $v(", "$f: $e, ", "1)\n"],
    ["plot(", "$e, ", "1)\n"],
];

/// What `$s` stands for in them.
const SUFFIXES: [&str; 6] = [".$f", "()", "($e)", "[1]", "[$e]", "(1, a: $e)"];

/// Makes the pieces of a random script.
struct Maker {
    random: Random,
    pieces: Vec<Piece>,
    /// The names the next piece can read, with an `N` if each round has its own.
    names: Vec<String>,
    /// How many names there have been.
    named: usize,
}

impl Maker {
    /// `text` with a random choice for each `$`, for a piece that repeats or not. An expression
    /// holds others up to `depth` deep.
    fn filled(&mut self, text: &str, repeats: bool, depth: usize) -> String {
        let mut filled = String::new();
        let mut parts = text.split('$');
        filled.push_str(parts.next().unwrap());
        for part in parts {
            let (kind, rest) = part.split_at(1);
            filled.push_str(&match kind {
                "e" if depth == 0 => self.name(repeats),
                "e" => {
                    let chosen = self.random.pick(&EXPRESSIONS);
                    self.filled(chosen, repeats, depth.saturating_sub(1))
                }
                "s" => {
                    let chosen = self.random.pick(&SUFFIXES);
                    self.filled(chosen, repeats, depth.saturating_sub(1))
                }
                "v" => self.name(repeats),
                "f" if repeats => String::from(self.random.pick(&["a", "b", "aN", "aI", "bO"])),
                "f" => String::from(self.random.pick(&["a", "b", "a1", "zz"])),
                "w" => {
                    let value = self.filled("$e", repeats, 1);
                    let fields: Vec<String> = (0..64).map(|at| format!("a{at}: {value}")).collect();
                    fields.join(", ")
                }
                _ => String::from("$x"),
            });
            filled.push_str(rest);
        }
        filled
    }

    /// A name declared above or a literal.
    fn name(&mut self, repeats: bool) -> String {
        let known: Vec<&String> = self
            .names
            .iter()
            .filter(|name| repeats || !name.contains('N'))
            .collect();
        if known.is_empty() || self.random.below(4) == 0 {
            return String::from(self.random.pick(&LITERALS));
        }
        let chosen = known[self.random.below(known.len())].clone();
        if self.random.below(4) == 0 {
            return chosen.replace('N', "M");
        }
        chosen
    }

    /// Declares the new name of a piece, if `text` has one, and puts it in the text.
    fn declared(&mut self, text: &str, repeats: bool) -> String {
        self.named = self.named.saturating_add(1);
        let name = format!("v{}{}", self.named, if repeats { "xN" } else { "x" });
        if text.contains("$x") {
            self.names.push(name.clone());
        }
        text.replace("$x", &name)
    }

    fn single(&mut self, texts: &[&str]) {
        let chosen = self.random.pick(texts);
        let text = self.filled(chosen, false, 2);
        let declared = self.declared(&text, false);
        self.pieces.push(Piece::Once(declared));
    }

    fn line(&mut self) {
        let chosen = self.random.pick(&LINES);
        let text = self.filled(chosen, true, 2);
        let declared = self.declared(&text, true);
        self.pieces.push(if self.random.below(3) == 0 {
            Piece::Down(declared)
        } else {
            Piece::Up(declared)
        });
    }

    fn long_line(&mut self) {
        let [start, link, end] = LONG_LINES[self.random.below(LONG_LINES.len())];
        let started = self.filled(start, false, 1);
        let links = [self.filled(link, true, 1), self.filled(link, true, 1)];
        let declared = self.declared(&started, false);
        let [first, second] = links;
        self.pieces
            .push(Piece::Chain([declared, first, second, String::from(end)]));
    }

    fn piece(&mut self) {
        match self.random.below(6) {
            0 | 1 => self.single(&DECLARATIONS),
            2..=4 => self.line(),
            _ => self.long_line(),
        }
    }

    /// The pieces of the script of `seed`: some at the top level and some in a function.
    fn script(seed: u64) -> Vec<Piece> {
        let mut maker = Self {
            random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
            pieces: Vec::new(),
            names: Vec::new(),
            named: 0,
        };
        maker.single(&FUNCTIONS);
        for _ in 0..3 {
            maker.piece();
        }
        // A function can't read the script's values, but the errors for that take work too.
        let outside = maker.names.clone();
        maker.names.extend(["p", "q", "aN"].map(String::from));
        maker
            .pieces
            .push(chain(["fn body(p, q", ", aN", "", ") {\n"]));
        for _ in 0..5 {
            maker.piece();
        }
        maker.pieces.push(once("return 1\n}\n"));
        maker.names = outside;
        maker.names.push(String::from("body"));
        maker.line();
        maker.pieces
    }
}

/// Checks the random scripts of `seeds`.
fn check_random(seeds: core::ops::Range<u64>) {
    for seed in seeds {
        check_growth(&format!("script {seed}"), &Maker::script(seed));
    }
}

// Two tests, so they run at the same time.
#[test]
fn random_scripts() {
    check_random(1..13);
}

#[test]
fn more_random_scripts() {
    check_random(13..25);
}
