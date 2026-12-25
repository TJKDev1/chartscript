//! What each operation costs, against the table in LANGUAGE.md §8 (ADR 0023).

use crate::scripts::{compile_code, script};

/// The units `code` costs beyond the `let`s, functions and names before it.
fn units(before: &str, code: &str) -> u32 {
    let whole = compile_code(&format!("{before}\n{code}")).operations();
    whole
        .checked_sub(compile_code(before).operations())
        .unwrap()
}

/// A record with `fields` number fields, `f0` and so on.
fn record(fields: usize) -> String {
    let written: Vec<String> = (0..fields).map(|index| format!("f{index}: 1")).collect();
    format!("record({})", written.join(", "))
}

// LANGUAGE.md §8: an operator costs 1, a leading `-` included, and an assignment 1.
#[test]
fn operators_cost_one() {
    let before = "let a = close\nlet b = open\nlet c = true\nlet d = false";
    for (value, operators) in [
        ("a", 0),
        ("(a)", 0),
        ("1", 0),
        ("na", 0),
        ("a + b", 1),
        ("a - b * a / b mod a", 4),
        ("-a", 1),
        ("-5", 1),
        ("--a", 2),
        ("a ?? b ?? 0", 2),
        ("a < b", 1),
        ("a <= b", 1),
        ("a > b", 1),
        ("a >= b", 1),
        ("a == b", 1),
        ("a != b", 1),
        ("c == d", 1),
        ("a is na", 1),
        ("a is not na", 1),
        ("not c", 1),
        ("c and d", 1),
        ("c or d or c", 2),
        ("if c then a else b", 1),
        ("if c then a else if d then b else 0", 2),
    ] {
        let declared = units(before, &format!("let x = {value}"));
        assert_eq!(declared, operators + 1, "`let x = {value}`");
    }
}

// LANGUAGE.md §8: a condition costs 1 besides its operations, and so does an assignment.
#[test]
fn statements_cost_one() {
    let before = "let a = close\nlet x = 0\nlet c = true";
    for (code, expected) in [
        ("x = a", 1),
        ("x += a", 1),
        ("x -= a", 1),
        ("x *= a", 1),
        ("x /= a", 1),
        ("x += a * 2", 2),
        ("if c { }", 1),
        ("if a > 1 { }", 2),
        ("if c { x = 1 }", 2),
        ("if c { x = 1 } else { x = 2 }", 3),
        ("if c { } else if c { } else { }", 2),
    ] {
        assert_eq!(units(before, code), expected, "`{code}`");
    }
}

// LANGUAGE.md §8: a loop costs 1 to start, and 1 and its body for each pass. ADR 0023: before the
// first bar, a loop that isn't unrolled counts one pass.
#[test]
fn a_loop_counts_its_start_and_one_pass() {
    let before = "let x = 0";
    assert_eq!(units(before, "for i in 0..5 { }"), 2, "an empty loop");
    assert_eq!(units(before, "for i in 0..=5 { x += i }"), 3, "a body");
    assert_eq!(units(before, "for i in 0..close * 2 { }"), 3, "a bound");
    let nested = "for i in 0..5 { for j in 0..i { x += j } }";
    assert_eq!(units(before, nested), 5, "a loop in a loop");
}

// LANGUAGE.md §8: a call costs 1, 1 for each argument, and what a function's body runs, whose
// `return` or `= …` costs 1.
#[test]
fn calls_cost_their_arguments_and_body() {
    let before = "fn two() = 2\nfn twice(a) = a * 2\nfn mean(a, b) {\n    return (a + b) / 2\n}";
    for (value, expected) in [
        ("two()", 1 + 1),
        ("twice(close)", 2 + 2),
        ("mean(close, open)", 3 + 3),
        ("twice(twice(close))", 2 * (2 + 2)),
        ("abs(close)", 2),
        ("floor(close)", 2),
        ("ceil(close)", 2),
        ("sqrt(close)", 2),
        ("log(close)", 2),
        ("exp(close)", 2),
        // 2 more than its call (ADR 0023).
        ("pow(close, 2)", 5),
        ("round(close)", 2),
        ("round(close, 2)", 3),
        ("round(close, digits: 2)", 3),
        ("min(close, open)", 3),
        ("max(close, open, high, low)", 5),
        ("clamp(close, low, high)", 4),
        ("record(a: 1, b: 2).b", 3),
        ("fade(up, 40%)", 3),
        ("mix(up, down, 40%)", 4),
        ("fade(mix(up, down, 40%), 50%)", 4 + 3),
    ] {
        let declared = units(before, &format!("let x = {value}"));
        assert_eq!(declared, expected + 1, "`let x = {value}`");
    }
}

// ADR 0023, "Copies": an operation that copies a record adds 1 for every 8 values, rounded down.
#[test]
fn copying_a_record_costs_one_for_every_8_values() {
    for (fields, extra) in [(7, 0), (8, 1), (15, 1), (16, 2), (64, 8)] {
        let made = record(fields);
        let before = format!("let p = {made}\nlet q = p\nlet c = true\nfn same(r) = r");
        // Brackets around a read of history change nothing either: it copies one field.
        assert_eq!(units(&before, "let x = p[1].f0"), 2, "of {fields}");
        assert_eq!(units(&before, "let x = (p[1]).f0"), 2, "of {fields}");
        for (code, base) in [
            ("let x = p", 1),
            ("q = p", 1),
            ("let x = p.f0", 1),
            ("let x = p.f0 + p.f1", 2),
        ] {
            let copied = if code.contains('.') { 0 } else { extra };
            assert_eq!(units(&before, code), base + copied, "`{code}` of {fields}");
        }
        // The `if` gives a record, and the `let` copies it.
        let choice = units(&before, "let x = if c then p else q");
        assert_eq!(choice, 2 + 2 * extra, "an `if` of {fields}");
        // The call and its argument, the `= r` and the `let`.
        let call = units(&before, "let x = same(p)");
        assert_eq!(call, 2 + (1 + extra) + (1 + extra), "a call with {fields}");
    }
    // `record(…)` pays for each record given to it, rounded down once, and not for its other fields.
    assert_eq!(
        units("", &format!("let x = {}.f0", record(8))),
        1 + 8 + 1,
        "8 numbers"
    );
    let p = record(5);
    let before = format!("let p = {p}");
    let nested = units(&before, "let x = record(a: p, b: p, c: 1).c");
    assert_eq!(nested, 1 + 3 + 1 + 1, "10 values in two records");
}

// BUILTINS.md §12: a method costs what a call does, and 1 for every 8 values of the item it copies. What depends on
// how many items there are is paid while the script runs.
#[test]
fn a_list_method_is_a_call_that_copies_one_item() {
    for (fields, extra) in [(1, 0), (7, 0), (8, 1), (64, 8)] {
        let item = record(fields);
        let before = format!(
            "fn same(l) = l\nfn again(l) = same(l)\nfn choose(p, a, b) = if p then a else b\nlet r = {item}\nlet x = 0\nlet xs = list(capacity: 5)\nxs.push(r)\nstate ys = list(capacity: 5)\nys.push(r)"
        );
        for (code, expected) in [
            ("let a = list(capacity: 5)\na.push(1)", 2 + 1 + 2),
            (
                "let a = list(capacity: 5)\na.push(r)",
                2 + extra + 1 + 2 + extra,
            ),
            ("x = list(capacity: 5).size()", 2 + 1 + 1),
            ("state a = list(capacity: 5)\na.push(1)", 2 + 1 + 2),
            ("xs.push(r)", 2 + extra),
            ("ys.push(r)", 2 + extra),
            ("xs.set(0, r)", 3 + extra),
            ("xs.remove(0)", 2),
            ("xs.clear()", 1),
            ("x = xs.size()", 1 + 1),
            ("let a = xs.at(0)", 2 + extra + 1 + extra),
            ("x = xs.at(0).f0", 2 + 1),
            ("x = xs.at(1 + 1).f0", 2 + 1 + 1),
            // Brackets change nothing.
            ("x = (xs.at(0)).f0", 2 + 1),
            ("x = ((xs).at((0))).f0", 2 + 1),
            // Before the first bar, a loop that isn't unrolled counts one pass.
            ("for i in xs { }", 1 + 1 + extra),
            ("for i in xs { x += i.f0 }", 1 + 1 + extra + 1),
            ("for i in ys { for j in xs { } }", 2 * (1 + 1 + extra)),
            // An operation that gives a list counts one item, which a run doesn't pay for (ADR 0023).
            ("let a = xs", 1 + extra),
            ("state a = xs", 1 + extra),
            ("x = same(xs).size()", 2 + (1 + extra) + 1 + 1),
            ("x = same(same(xs)).size()", 2 * (2 + 1 + extra) + 1 + 1),
            // A `= …` whose value is a call or an `if` counts no item of its own.
            ("x = again(xs).size()", 2 + 2 + (1 + extra) + 1 + 1 + 1),
            (
                "x = choose(true, xs, ys).size()",
                4 + 1 + 1 + 2 * extra + 1 + 1,
            ),
            (
                "x = (if true then (if x > 1 then xs else ys) else xs).size()",
                1 + 1 + 1 + 3 * extra + 1 + 1,
            ),
            (
                "x = (if x > 1 then xs else ys).size()",
                2 + 2 * extra + 1 + 1,
            ),
            (
                "for i in same(xs) { }",
                2 + (1 + extra) + (1 + extra) + 1 + extra,
            ),
        ] {
            assert_eq!(units(&before, code), expected, "`{code}` of {fields}");
        }
    }
}

// LANGUAGE.md §8: a `state` list costs nothing as long as nothing changes it, so it isn't among what each run pays
// to keep.
#[test]
fn a_state_list_is_not_kept_for_a_price() {
    let lists: Vec<String> = (0..100)
        .map(|index| format!("state xs{index} = list(capacity: 5)\nxs{index}.push(1)\n"))
        .collect();
    assert_eq!(compile_code(&lists.concat()).units_for_keeping(), 1);
}

// ADR 0014, "Fuel": each unit is for an operation at a place, in the order a run gets to them.
#[test]
fn costs_name_their_operations() {
    let code = "\
fn mean(a, b) {
    return (a + b) / 2
}
let m = mean(close, open) + 1
if m > 2 and is_closed {
    m = -m
}";
    let source = script(code);
    let costs = compile_code(code).costs(&source).to_string();
    let expected = "\
Line 6, column 9: 3
Line 4, column 15 (in mean, called on line 6): 1
Line 4, column 20 (in mean, called on line 6): 1
Line 4, column 5 (in mean, called on line 6): 1
Line 6, column 27: 1
Line 6, column 1: 1
Line 7, column 6: 1
Line 7, column 10: 1
Line 7, column 1: 1
Line 8, column 9: 1
Line 8, column 5: 1
";
    assert_eq!(costs, expected, "each operation where it's written");
}

// LANGUAGE.md §8: an output is a call, so it costs 1 and 1 for each argument that's written.
#[test]
fn an_output_costs_what_a_call_does() {
    for (code, expected) in [
        ("plot(close, \"C\")", 3),
        ("plot(close, \"C\", color: up, width: 2, offset: 1)", 6),
        ("plot(close - open, \"C\")", 4),
        ("hline(50, \"H\")", 3),
        ("marker(close > open, \"M\")", 4),
        ("fill(open, close)", 3),
        ("paint_candles(fade(up, 40%))", 2 + 3),
        ("paint_background(up)", 2),
        ("show(\"r\", \"c\", close)", 4),
    ] {
        assert_eq!(units("", code), expected, "`{code}`");
    }
}

// LANGUAGE.md §8 and ADR 0023: the condition of a `when` costs 1 besides its operations, and an alert or an
// order is a call.
#[test]
fn a_when_costs_its_condition() {
    let strategy = |code: &str| {
        let source = format!("chartscript 1\nstrategy \"t\"\n{code}\n");
        crate::scripts::compile_source(&source, &[])
            .unwrap()
            .operations()
    };
    for (code, expected) in [
        ("when true { }", 1),
        ("when close > 1 on every tick { }", 2),
        ("when true { alert(\"a\") }", 3),
        ("when true { alert(\"a {close} {open}\") }", 5),
        ("when true { cancel() }", 2),
        ("when true { exit(all) }", 3),
        ("when true { enter(long, size: 1) }", 4),
        (
            "when true { enter(long, size: 1, stop: close * 2, take: 3R) }",
            7,
        ),
        ("let s = position.side", 1),
        ("let e = equity[1]", 2),
        ("let p = position[1]", 2),
    ] {
        assert_eq!(strategy(code), expected, "{code}");
    }
}

// ADR 0023, "Keeping state": one value for each `when`, and one for each value of the account that's read
// with history, however often.
#[test]
fn a_when_and_the_account_are_kept() {
    let keeping = |code: &str| {
        let source = format!("chartscript 1\nstrategy \"t\"\n{code}\n");
        crate::scripts::compile_source(&source, &[])
            .unwrap()
            .units_for_keeping()
    };
    assert_eq!(keeping(&"when true { }\n".repeat(7)), 1);
    assert_eq!(keeping(&"when true { }\n".repeat(8)), 2);
    let fields = "let a = equity[1]\nlet b = position[1]\nlet c = position.size[2]\n";
    let two = "when true { }\n".repeat(2);
    assert_eq!(keeping(&format!("{two}{fields}")), 1, "7 values");
    assert_eq!(
        keeping(&format!("{two}when true {{ }}\n{fields}")),
        2,
        "8 values"
    );
    assert_eq!(keeping("let a = equity + position.pnl"), 1, "no history");
}
