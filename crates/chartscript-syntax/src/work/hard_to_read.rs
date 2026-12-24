//! Scripts that are hard for the lexer, the parser or the tree's builder, most of them with a syntax error
//! on each line or at each step of a long one. The checker skips them, so only this crate runs them.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::growth::random::Random;
use super::growth::{Piece, SIZES, chain, check_growth, check_steps, measured, once, up};

/// Checks the growth of the work on the script of `pieces`, which has syntax errors of any kind.
fn check_growth_of_wrong(name: &str, pieces: &[Piece]) {
    let runs = SIZES.map(|size| measured(pieces, size));
    assert!(
        runs[0].errors > 0,
        "{name}: no syntax error, in {pieces:#?}"
    );
    check_steps(name, pieces, &runs);
}

/// Checks each of `lines`, a name and what repeats on one long line after `let y = 1 `.
fn check_wrong_lines<const COUNT: usize>(lines: [(&str, &str); COUNT]) {
    for (name, link) in lines {
        check_growth_of_wrong(name, &[chain("let y = 1 ", &[link], "\n")]);
    }
}

#[test]
fn blocks_without_braces() {
    for (name, pieces) in [
        (
            "a long `else if` without braces",
            Vec::from([chain("if a", &[" else if a"], "\n")]),
        ),
        (
            "an `if` without braces on each line",
            Vec::from([up("if a\n  if b\n    c = 1\n")]),
        ),
        ("an `if` deeper on each line", {
            let lines = (0..300).map(|depth| format!("{}if a\n", " ".repeat(depth)));
            Vec::from([Piece::Once(lines.collect()), up("  d = 1\n")])
        }),
        (
            "a `{` on the next line each time",
            Vec::from([up("if a\n{\nb = 1\n}\n")]),
        ),
    ] {
        check_growth_of_wrong(name, &pieces);
    }
}

#[test]
fn brackets_that_do_not_match() {
    check_wrong_lines([
        ("open brackets", "("),
        ("open brackets of two kinds", "(["),
        ("open braces", "{"),
        ("closing brackets", ")"),
        ("closing braces", "}"),
        ("brackets that cross", "(]"),
        ("open brackets with a value between", "a(b, "),
    ]);
    for (name, pieces) in [
        (
            "open brackets, then closing ones that match none",
            Vec::from([chain("let y = ", &["(", "]"], "\n")]),
        ),
        (
            "an open bracket on each line",
            Vec::from([up("let y = (\n")]),
        ),
        ("an open brace on each line", Vec::from([up("if a {\n")])),
    ] {
        check_growth_of_wrong(name, &pieces);
    }
}

#[test]
fn text_that_is_not_closed() {
    for (name, link) in [
        ("a `{` in text", "{ "),
        ("a `}` in text", "} "),
        ("an open interpolation", "{a"),
        ("an escape that isn't one", "\\q"),
        ("an open escape", "\\u{"),
        ("an interpolation with decimals", "{a:2}"),
    ] {
        check_growth_of_wrong(name, &[chain("let y = \"", &[link], "\n")]);
    }
    check_wrong_lines([
        ("single quotes", "'"),
        ("quotes", "\" "),
        ("symbols that aren't in the language", "@"),
        ("colours that are too short", "#1 "),
    ]);
    check_growth_of_wrong("an open text on each line", &[up("let y = \"{a\n")]);
}

#[test]
fn what_no_statement_holds() {
    check_wrong_lines([
        ("values side by side", "a "),
        ("a word from another language", "&& "),
        ("operators without a value", "+ * "),
        ("commas", ", "),
        ("comparisons in a row", "< 1 "),
        ("`else` in a row", "else "),
        ("`not` in a row", "+ not "),
        ("`-` in a row", "+ -"),
        ("numbers with a wrong `_`", "+ 1_ "),
    ]);
    for (name, pieces) in [
        ("nothing after `let`", Vec::from([up("let\n")])),
        (
            "a long name where nothing goes",
            Vec::from([
                once("let L L\nlet y = 1Z.L\nlet Zn = 1\n"),
                up("let y yN\n"),
            ]),
        ),
        ("a keyword as a name", Vec::from([up("let in = 3\n")])),
        (
            "comments and blank lines, then an error",
            Vec::from([up("// aN\n\n  // bN\nlet // c\n")]),
        ),
    ] {
        check_growth_of_wrong(name, &pieces);
    }
}

#[test]
fn comments_and_blank_lines() {
    for (name, pieces) in [
        (
            "comments before one statement",
            Vec::from([up("// aN\n"), once("let y = 1\n")]),
        ),
        (
            "comments inside brackets",
            Vec::from([once("let y = max(1,\n"), up("// aN\n\n"), once("2)\n")]),
        ),
        (
            "comments after each statement",
            Vec::from([up("let yN = 1 // a\n  \n\n// b\n")]),
        ),
        (
            "a long comment",
            Vec::from([once("// L\n"), up("let yN = 1\n")]),
        ),
    ] {
        check_growth(name, &pieces);
    }
}

/// What the lines of [`random_words`] are made of.
const WORDS: [&str; 44] = [
    "a",
    "aN",
    "1",
    "1_",
    "1d",
    "25%",
    "#1",
    "\"t\"",
    "\"{a:1} \"",
    "\"",
    "'",
    "@",
    "\\",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    ",",
    ":",
    ".",
    "=",
    "+=",
    "+",
    "-",
    "==",
    "<",
    "??",
    "..",
    "&&",
    "!",
    "let",
    "if",
    "then",
    "else",
    "else if",
    "for",
    "in",
    "fn",
    "input",
    "return",
    "\n",
    "// c\n",
];

// Words in any order: most rules of the parser meet something they don't expect.
#[test]
fn random_words() {
    for seed in 1..41_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut words = |most: usize| -> String {
            let count = random.below(most).strict_add(1);
            let chosen: Vec<&str> = (0..count).map(|_| random.pick(&WORDS)).collect();
            format!(" {} ", chosen.join(" "))
        };
        let pieces = [
            up(&format!("{}\n", words(6))),
            chain(&words(4), &[&words(5), &words(5)], "\n"),
            up(&format!("let yN = {}\n", words(6))),
        ];
        check_growth_of_wrong(&format!("words {seed}"), &pieces);
    }
}
