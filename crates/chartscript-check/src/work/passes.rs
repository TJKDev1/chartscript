//! Tests of the checker's work alone: the growth test's random scripts give every pass something to do,
//! and large types don't make a line cost more than a fixed amount.

use alloc::format;
use alloc::vec::Vec;

use chartscript_syntax::ast::{AstNode as _, Expr};
use chartscript_syntax::parse;

use super::growth::random::Maker;
use super::growth::{BROKEN, SIZES, measured, once, script, up, wide};
use crate::check;
use crate::types::TypeKind;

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

/// How many steps each line more of `line` takes, after `before`.
fn steps_for_each(before: &str, line: &str) -> u64 {
    let pieces = [once(before), up(line)];
    let [_, fewer, more] = SIZES;
    let total = |size| -> u64 {
        let run = measured(&pieces, size);
        assert_eq!(
            run.errors, 0,
            "the checker skips a line with a syntax error"
        );
        run.steps.values().sum()
    };
    let lines = u64::try_from(more.strict_sub(fewer)).unwrap();
    total(more).strict_sub(total(fewer)).strict_div(lines)
}

// ADR 0001, "Hostile input": a record's fields are checked once, not on every read of its history.
#[test]
fn a_read_of_a_large_record_takes_no_longer() {
    let large = format!("let p = {}\n", wide("close"));
    let line = "let qN = p[1]\n";
    let small = steps_for_each("let p = record(a: close)\n", line);
    assert_eq!(
        steps_for_each(&large, line),
        small,
        "steps for each read of a record of 64 fields, and of 1 field"
    );
}

// ADR 0001, "Hostile input": two types of 64 records of 64 records of 64 fields are compared as
// far as the step limit. That takes about 1,800 steps a line; comparing them all through takes
// 816,000.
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
    assert!(
        (1_000..5_000).contains(&steps),
        "{steps} steps for each line"
    );
}
