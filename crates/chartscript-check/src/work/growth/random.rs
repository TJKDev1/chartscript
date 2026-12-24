//! Scripts put together at random from tables of texts.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use chartscript_syntax::ast::{AstNode as _, Expr};
use chartscript_syntax::parse;

use super::{BROKEN, Piece, check_growth, once, script};
use crate::check;
use crate::types::TypeKind;

// Two tests, so they run at the same time.
#[test]
fn random_scripts() {
    check_random(1..9);
}

#[test]
fn more_random_scripts() {
    check_random(9..17);
}

/// Checks the random scripts of `seeds`.
fn check_random(seeds: core::ops::Range<u64>) {
    for seed in seeds {
        check_growth(&format!("script {seed}"), &Maker::script(seed));
    }
}

/// What the checker finds in the scripts. An expression of an unknown type, for one, is left alone
/// by every later pass, so scripts with little else would check little.
#[test]
fn random_scripts_reach_every_pass() {
    let (mut expressions, mut known) = (0_usize, 0_usize);
    let (mut reads, mut calls, mut constants) = (0_usize, 0_usize, 0_usize);
    let mut broken = 0_usize;
    for seed in 1..17 {
        let source = script(&Maker::script(seed), 20);
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        let types = checked.types();
        let mut nodes = Vec::from([tree.root()]);
        while let Some(node) = nodes.pop() {
            nodes.extend(node.children());
            let Some(expr) = Expr::cast(node) else {
                continue;
            };
            expressions = expressions.strict_add(1);
            let ty = types.of_expression(expr.syntax().id());
            if ty.is_some_and(|found| types.kind(found) != TypeKind::Unknown) {
                known = known.strict_add(1);
            }
        }
        reads = reads.strict_add(checked.history().reads().len());
        calls = calls.strict_add(checked.placement().stateful_calls().len());
        constants = constants.strict_add(checked.constants().values().len());
        broken = broken.strict_add(source.matches(BROKEN).count());
    }
    assert!(
        known > expressions.strict_div(2),
        "{known} of {expressions} expressions have a known type"
    );
    assert!(reads > 200, "{reads} reads of history");
    assert!(calls > 300, "{calls} stateful calls");
    assert!(constants > 100, "{constants} constants");
    assert!(broken > 30, "{broken} statements with a syntax error");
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
        usize::try_from(self.next().strict_rem(divisor)).unwrap()
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
}

// The texts a random script is made of. In them:
//
// - `$e` stands for an expression, `$v` for a name or a literal, and `$n` for a name.
// - `$c` stands for what's called, mostly a function.
// - `$f` stands for a field, and `$w` for 64 fields.
// - `$s` stands for one of the suffixes.
// - `$x` stands for a new name, which what comes after may read.

/// Expressions, in brackets where an operator could join what's beside them.
const EXPRESSIONS: [&str; 20] = [
    "$v",
    "$v",
    "($e).$f",
    "($e).$f.$f",
    "($e)[1]",
    "$n[2]",
    "($e)[$e]",
    "($e).at(0)",
    "$c($e, $e)",
    "$c($f: $e)",
    "record(a: $e, b: $e)",
    "record($f: $e, a: $e)",
    "($e == $e)",
    "($e + $e)",
    "($e is na)",
    "(if $e then $e else if $e then $e else $e)",
    "\"text {$n} and {$n:2}\"",
    "ema($e, $e)",
    "max($e, $e)",
    "fade($e, $e)",
];

const LITERALS: [&str; 10] = [
    "close", "close", "1", "0.5", "\"t\"", "na", "true", "up", "1d", "equity",
];

/// What's declared once.
const DECLARATIONS: [&str; 9] = [
    "let $x = $e\n",
    "let $x = record($w)\n",
    "let $x = record(L: $e, b: $e)\n",
    "state $x = $e\n",
    "state $x = list(capacity: 5)\n",
    "let $x = L.a\n",
    "let $x = L.L\n",
    "let $x = L($e, L: $e)\n",
    "let $x = L\n",
];

/// What's declared once, and only at the top level.
const TOP_LEVEL: [&str; 10] = [
    "input $x = 14.Z from 2 to 200.Z step 1 \"t\"\n",
    "input $x = 50.Z% \"t\"\n",
    "input $x = \"a\" from [\"a\", \"b\"] \"t\"\n",
    "input $x = 5 from 10 to 20.Z \"t\"\n",
    "input $x = close \"t\"\n",
    "fn $x(a, b) = a\n",
    "fn $x(a, b) = a.b.a == b\n",
    "fn $x(a, b) = record(a: b, b: a)\n",
    "fn $x(L, b) = ema(close, b) + L\n",
    "fn $x(a, b) {\nif a { return b }\nreturn a.b\n}\n",
];

/// Lines that repeat.
const LINES: [&str; 18] = [
    "let $x = $e\n",
    "let $x = $e\n",
    "let $x = $v.$f.$f\n",
    "let $x = $v == $v\n",
    "let $x = $n[1]\n",
    "let $x = ema(close, $n)\n",
    "state $x = list(capacity: 1)\n",
    "state $x = $e\n",
    "$n = $e\n",
    "$n += $e\n",
    "($v).push($e)\n",
    "$c($e, $e)\n",
    "plot($e, \"P\", color: $e)\n",
    "for iN in 0..$v {\nlet $x = ema(close, $v)\n}\n",
    "if $e {\nlet $x = $e\n} else if $e {\n$n = $e\n} else {\nlet $x = $e\n}\n",
    "if $e {\nreturn $e\n}\n",
    "when $e {\nalert(\"x\")\n}\n",
    "let $x = 1_\n",
];

/// Lines as long as the script: how each starts, what repeats and how it ends.
const LONG_LINES: [[&str; 3]; 12] = [
    ["let $x = $e", "$s", "\n"],
    ["let $x = bars(1d)", ".$f", "[1]\n"],
    ["let $x = bars(1d).a", "$s", "\n"],
    ["let $x = L", "$s", "\n"],
    ["let $x = 0", " + $e", "\n"],
    ["let $x = true", " and $e", "\n"],
    ["let $x = $v", " ?? $e", "\n"],
    ["let $x = record(", "aN: $e, ", "b: 1)\n"],
    ["let $x = $c(", "$e, ", "1)\n"],
    ["let $x = $c(", "$f: $e, ", "1)\n"],
    ["let $x = \"", "{$n} ", "\"\n"],
    ["plot(", "$e, ", "1)\n"],
];

/// What `$s` stands for in them.
const SUFFIXES: [&str; 7] = [".$f", ".$f", "()", "($e)", "[1]", "[$e]", "(1, a: $e)"];

/// Makes the pieces of a random script.
struct Maker {
    random: Random,
    pieces: Vec<Piece>,
    /// The names of values the next piece can read, with an `N` if each round has its own.
    values: Vec<String>,
    /// The names of functions.
    functions: Vec<String>,
    /// How many names there have been.
    named: usize,
}

impl Maker {
    /// The pieces of the script of `seed`: some at the top level and some in a function.
    fn script(seed: u64) -> Vec<Piece> {
        let mut maker = Self {
            random: Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)),
            pieces: Vec::new(),
            values: Vec::new(),
            functions: Vec::new(),
            named: 0,
        };
        if seed.is_multiple_of(4) {
            maker.pieces.push(once("strategy \"x\"\n"));
        }
        maker
            .pieces
            .push(once("let L = record(a: close, L: record(a: 1), b: true)\n"));
        for _ in 0..3 {
            maker.single(&TOP_LEVEL);
        }
        for _ in 0..3 {
            maker.piece();
        }
        // A function can't read the script's values, but the errors for that take work too.
        let outside = maker.values.clone();
        maker
            .values
            .extend(["p", "q", "aN", "aN"].map(String::from));
        maker
            .pieces
            .push(super::chain("fn body(p, q, L", &[", aN"], ") {\n"));
        for _ in 0..5 {
            maker.piece();
        }
        maker.pieces.push(once("return 1\n}\n"));
        maker.values = outside;
        maker.functions.push(String::from("body"));
        maker.line();
        maker.pieces
    }

    fn piece(&mut self) {
        match self.random.below(6) {
            0 | 1 => self.single(&DECLARATIONS),
            2..=4 => self.line(),
            _ => self.long_line(),
        }
    }

    fn single(&mut self, texts: &[&str]) {
        let chosen = self.random.pick(texts);
        let text = self.filled(chosen, false, 2);
        let declared = self.declared(&text, false);
        self.pieces.push(Piece::Once(declared));
    }

    fn line(&mut self) {
        let chosen = self.random.pick(&LINES);
        let depth = self.random.below(3);
        let text = self.filled(chosen, true, depth);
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
        self.pieces.push(Piece::Chain {
            start: declared,
            links: Vec::from(links),
            end: String::from(end),
        });
    }

    /// Declares the new name of a piece, if `text` has one, and puts it in the text.
    fn declared(&mut self, text: &str, repeats: bool) -> String {
        self.named = self.named.strict_add(1);
        let name = format!("v{}{}", self.named, if repeats { "xN" } else { "x" });
        if text.starts_with("fn ") {
            self.functions.push(name.clone());
        } else if text.contains("$x") {
            self.values.push(name.clone());
        }
        text.replace("$x", &name)
    }

    /// `text` with a random choice for each `$`, for a piece that repeats or not. An expression
    /// holds others up to `depth` deep.
    fn filled(&mut self, text: &str, repeats: bool, depth: usize) -> String {
        let mut filled = String::new();
        let mut parts = text.split('$');
        filled.push_str(parts.next().unwrap());
        for part in parts {
            let (kind, rest) = part.split_at(1);
            filled.push_str(&self.choice(kind, repeats, depth));
            filled.push_str(rest);
        }
        filled
    }

    /// What the `$` before `kind` stands for this time.
    fn choice(&mut self, kind: &str, repeats: bool, depth: usize) -> String {
        match kind {
            "e" if depth == 0 => self.value(repeats),
            "e" => {
                let chosen = self.random.pick(&EXPRESSIONS);
                self.filled(chosen, repeats, depth.strict_sub(1))
            }
            "s" => {
                let chosen = self.random.pick(&SUFFIXES);
                self.filled(chosen, repeats, depth.saturating_sub(1))
            }
            "v" => self.value(repeats),
            "n" => self.name(repeats).unwrap_or_else(|| String::from("zz")),
            "c" => self.callee(),
            "f" if repeats => String::from(self.random.pick(&["a", "b", "aN", "aI", "bO"])),
            "f" => String::from(self.random.pick(&["a", "b", "a1", "zz"])),
            "w" => {
                let value = self.filled("$e", repeats, 1);
                let fields: Vec<String> = (0..64).map(|at| format!("a{at}: {value}")).collect();
                fields.join(", ")
            }
            _ => String::from("$x"),
        }
    }

    /// A name declared above or a literal.
    fn value(&mut self, repeats: bool) -> String {
        let name = self.name(repeats);
        match name {
            Some(found) if self.random.below(4) > 0 => found,
            _ => String::from(self.random.pick(&LITERALS)),
        }
    }

    /// The name of a value declared above, if there is one.
    fn name(&mut self, repeats: bool) -> Option<String> {
        let known: Vec<&String> = self
            .values
            .iter()
            .filter(|name| repeats || !name.contains('N'))
            .collect();
        if known.is_empty() {
            return None;
        }
        let chosen = known[self.random.below(known.len())].clone();
        if self.random.below(4) == 0 {
            return Some(chosen.replace('N', "M"));
        }
        Some(chosen)
    }

    /// The name of a function, a built-in one if there's no other, or now and then of no function.
    fn callee(&mut self) -> String {
        if self.functions.is_empty() || self.random.below(8) == 0 {
            return String::from(self.random.pick(&["max", "ema", "close", "zz"]));
        }
        self.functions[self.random.below(self.functions.len())].clone()
    }
}
