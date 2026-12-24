//! The scripts that once took far longer than their size, one or more for each limit that bounds
//! the checker's work, and two costs that have to be exact.

use alloc::format;
use alloc::vec::Vec;

use super::{Piece, SIZES, chain, check_growth, down, measured, once, up, wide};

/// The end of a function's body.
const END: &str = "return 1\n}\n";

/// Checks each of `cases`, a name and the pieces of its script.
fn check_all<const COUNT: usize>(cases: [(&str, Vec<Piece>); COUNT]) {
    for (name, pieces) in cases {
        check_growth(name, &pieces);
    }
}

#[test]
fn long_names() {
    check_all([
        (
            "reads beside a long field name",
            Vec::from([once("let p = record(b: 1, L: 2)\n"), up("let yN = p.b\n")]),
        ),
        (
            "a call of a call of a long name",
            Vec::from([chain("let y = L", &["()"], "\n")]),
        ),
        (
            "arguments after a long name",
            Vec::from([chain("let y = max(L: 1", &[", 1"], ")\n")]),
        ),
        (
            "arguments of a function with a long name",
            Vec::from([once("fn L() = 1\n"), chain("let y = L(1", &[", 1"], ")\n")]),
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
            "a long field of a value that doesn't fit",
            Vec::from([
                once("fn f(p) = p.L + 1\nlet r = record(L: \"t\")\n"),
                up("f(r)\n"),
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
            Vec::from([chain(
                "let r = record(",
                &["aN: 1, "],
                "a5: 1, z: 1 + \"a\")\n",
            )]),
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
                chain("let y = r3", &[" and r3"], "\n"),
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
            Vec::from([chain("fn f(", &["aN, "], "b) = 1\n"), up("f()\nf(zz: 1)\n")]),
        ),
        (
            "a long call of a long signature",
            Vec::from([
                chain("fn f(", &["aN, "], "b) = 1\n"),
                chain("let y = f(", &["aN: 1, ", "1, "], "1)\n"),
                chain("let z = f(", &["1, "], "1)\n"),
            ]),
        ),
        (
            "a length that reads many parameters",
            Vec::from([
                chain("fn f(", &["aN, "], "b) {\n"),
                chain("let m = 0", &[" + aN"], "\n"),
                up("let tN = ema(close, m)\n"),
                once(END),
                chain("let a = f(", &["1, "], "1)\n"),
                chain("let b = f(", &["1, "], "close)\n"),
            ]),
        ),
        (
            "a loop's bound that reads many parameters",
            Vec::from([
                chain("fn f(", &["aN, "], "b) {\n"),
                chain("for i in 0..0", &[" + aN"], " {\n"),
                up("let tN = ema(close, 3)\n"),
                once("}\n"),
                once(END),
                chain("let a = f(", &["1, "], "1)\n"),
                chain("let b = f(", &["close, "], "1)\n"),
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
                chain("for i in 0..n", &[" + n"], " {\n"),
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
fn choices_of_inputs() {
    check_all([
        (
            "an input with many choices",
            Vec::from([
                chain("input n = 1 from [", &["N, "], "1] \"n\"\n"),
                up("let aN = sma(close, n)\n"),
            ]),
        ),
        (
            "an input whose default isn't one of its choices",
            Vec::from([
                chain("input s = \"L\" from [", &["\"tN\", "], "\"t\"] \"s\"\n"),
                chain("input n = 14.Z from [", &["N, "], "1] \"n\"\n"),
                up("let aN = sma(close, n)\n"),
            ]),
        ),
    ]);
}

#[test]
fn inputs_passed_on() {
    check_all([
        (
            "an input passed as many lengths",
            Vec::from([
                once("input n = 14 from 1 to 20_000 \"n\"\n"),
                up("let aN = sma(close, n)\n"),
            ]),
        ),
        (
            "an input passed as many lengths it suits",
            Vec::from([
                once("input n = 14.Z from 2.Z to 200.Z step 1.Z \"n\"\n"),
                up("let aN = sma(close, n)\n"),
            ]),
        ),
        (
            "an input passed as many shares it suits",
            Vec::from([
                once("input s = 50.Z% \"s\"\n"),
                up("plot(1, \"p\", color: mix(down, up, s))\n"),
            ]),
        ),
        (
            "an input passed as many shares",
            Vec::from([
                once("input s = 150% \"s\"\n"),
                up("plot(1, \"p\", color: mix(down, up, s))\n"),
            ]),
        ),
    ]);
}

#[test]
fn history_errors_and_warnings() {
    check_all([
        (
            "fields of `bars(…)`, then history",
            Vec::from([chain("let y = bars(1d)", &[".a", "[1]"], "\n")]),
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
            "stateful calls after many early returns",
            Vec::from([
                once("fn f(a) {\n"),
                up("if a > N {\nreturn N\n}\n"),
                up("let bN = ema(close, 3) + close[1]\nstate sN = 0\n"),
                once(END),
                up("fn gN(a) {\nif a {\nreturn 1\n}\nreturn ema(close, 3)\n}\n"),
            ]),
        ),
        (
            "strategy values in an indicator",
            Vec::from([up("let eN = equity\n")]),
        ),
        (
            "a syntax error and an error from each pass",
            Vec::from([up(
                "let bN = zz\nlet cN = 1 + \"t\"\nlet dN = close[-1]\nalert(\"x\")\n\
                 let eN = ema(close, 0)\nlet zN = 1_\n",
            )]),
        ),
        (
            "titles that match",
            Vec::from([
                once("plot(close, \"L\")\n"),
                up("plot(close, \"t\")\nplot(close, \"tN\")\n"),
            ]),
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
fn steps_for_each(before: &str, line: &str) -> u64 {
    let pieces = [once(before), up(line)];
    let [_, fewer, more] = SIZES;
    let total = |size| -> u64 { measured(line, &pieces, size).steps.values().sum() };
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
    assert!(steps < 5_000, "{steps} steps for each line");
}
