//! Scripts that make the lexer, the parser and the tree's builder do the most work: broken syntax that
//! repeats, and long runs of comments. They give the checker little to do, so only this crate runs them.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::growth::random::Random;
use super::growth::{Piece, SIZES, chain, check_growth, check_steps, measured, once, script, up};
use crate::{SyntaxError, SyntaxErrorKind, SyntaxKind, SyntaxNode, parse};

/// Checks the growth of the work on the script of `pieces`, which has syntax errors, but none that says
/// the parser gave up: after that it does almost no work.
fn check_growth_of_wrong(name: &str, pieces: &[Piece]) {
    let runs = SIZES.map(|size| measured(pieces, size));
    assert!(
        runs[0].errors > 0,
        "{name}: no syntax error, in {pieces:#?}"
    );
    let tree = parse(&script(pieces, SIZES[2])).unwrap();
    let internal = |error: &SyntaxError| error.kind == SyntaxErrorKind::Internal;
    assert!(
        !tree.errors().iter().any(internal),
        "{name}: the parser gave up, in {pieces:#?}"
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
        (
            "a `{` on the next line each time",
            Vec::from([up("if a\n{\nb = 1\n}\n")]),
        ),
    ] {
        check_growth_of_wrong(name, &pieces);
    }
}

/// The most `if`s without braces that open a block inside each other: each takes two of the 256 levels a
/// script may nest, one for the `if` and one for its block.
const DEEPEST: usize = 128;

/// `count` lines of `if a`, each indented one space more than the one before.
fn staircase(count: usize) -> String {
    let lines = (0..count).map(|depth| format!("{}if a\n", " ".repeat(depth)));
    lines.collect()
}

#[test]
fn lines_in_the_deepest_block_without_braces() {
    let line = format!("{}d = 1\n", " ".repeat(DEEPEST));
    let pieces = [Piece::Once(staircase(DEEPEST)), up(&line)];
    check_growth_of_wrong("lines in the deepest block", &pieces);
    // The lines are in that block, and one `if` more opens none.
    for count in [DEEPEST, DEEPEST.strict_add(1)] {
        let inside = format!("{}d = 1\n", " ".repeat(count));
        let source = script(&[Piece::Once(staircase(count)), once(&inside)], 1);
        let tree = parse(&source).unwrap();
        assert_eq!(blocks_deep(tree.root()), DEEPEST, "{count} `if`s");
    }
}

/// How many blocks deep the deepest block under `node` is.
fn blocks_deep(node: SyntaxNode<'_>) -> usize {
    let inside = node.children().map(blocks_deep).max().unwrap_or(0);
    inside.strict_add(usize::from(node.kind() == SyntaxKind::Block))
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
    for (open, close) in [("[", ")"), ("(", "}"), ("{", "]"), ("([", "}")] {
        check_growth_of_wrong(
            &format!("many `{open}`, then many `{close}`"),
            &[chain("let y = ", &[open, close], "\n")],
        );
    }
    for (name, pieces) in [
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
    check_growth_of_wrong("an open text on each line", &[up("let y = \"{a\n")]);
}

#[test]
fn characters_the_lexer_rejects() {
    check_wrong_lines([
        ("single quotes", "'"),
        ("quotes", "\" "),
        ("symbols that aren't in the language", "@"),
        ("colours that are too short", "#1 "),
    ]);
}

#[test]
fn tokens_in_the_wrong_place() {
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
        let mut random = Random::new(seed);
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
