//! The texts that runs make, worked out by hand (LANGUAGE.md §4 and §8; ADR 0013, "Printing"; ADR 0014, "Text").

use chartscript_vm::{Machine, Pass, RunErrorKind, UNITS_PER_RUN};

use crate::runs::{check_bars, machine_of, messages, run, script, value_of, written};

// LANGUAGE.md §4: `{x}` prints a number as short as it goes, `{x:2}` with that many decimals, and a bool as its
// name. The escapes and `{{` around them are read as in any text.
#[test]
fn a_value_in_braces_prints() {
    for (text, expected) in [
        ("{close}", "3.5"),
        ("C {close:2}, up {close > open}", "C 3.50, up true"),
        ("{-close:0} {close < open} {na} {na:2}", "-4 false na na"),
        (
            "\\\"{close * 2}\\\" {{x}}\\n{if close > open then 1 else 0}",
            "\"7\" {x}\n1",
        ),
        ("{open}{close}{open}", "23.52"),
        ("{close:0_2} {close:1_0}", "3.50 3.5000000000"),
    ] {
        let mut machine = machine_of(&script(&format!("when true {{ alert(\"{text}\") }}")));
        run(&mut machine, 3.5, Pass::Close).unwrap();
        assert_eq!(messages(&machine), [expected], "{text}");
    }
}

// LANGUAGE.md §8: an alert fires once a bar, with what it said then. Later passes of a loop and later ticks make
// their texts, and change nothing.
#[test]
fn an_alert_keeps_the_text_it_fired_with() {
    let code = "\
when close > 0 on every tick {
    for i in 0..3 {
        alert(\"{i} at {close}\")
        if i == 1 { alert(\"plain\") }
    }
    alert(\"last {close:1}\")
}";
    let mut machine = machine_of(&script(code));
    run(&mut machine, 5.0, Pass::Tick).unwrap();
    assert_eq!(messages(&machine), ["0 at 5", "plain", "last 5.0"]);
    run(&mut machine, 6.0, Pass::Tick).unwrap();
    assert_eq!(messages(&machine), Vec::<&str>::new(), "they have fired");
    run(&mut machine, 7.0, Pass::Close).unwrap();
    assert_eq!(messages(&machine), Vec::<&str>::new());
    run(&mut machine, 8.0, Pass::Close).unwrap();
    assert_eq!(messages(&machine), ["0 at 8", "plain", "last 8.0"]);
}

// ADR 0014, "Text": at most 1,024 bytes, not characters. A tick that makes a longer one is thrown away, and a
// final pass stops the script.
#[test]
fn a_text_is_at_most_1024_bytes_long() {
    let filler = "é".repeat(511);
    let code = format!("when true on every tick {{ alert(\"{filler}a{{close}}\") }}");
    let source = script(&code);
    let mut machine = machine_of(&source);
    let error = run(&mut machine, 10.0, Pass::Tick).unwrap_err();
    assert_eq!(error.kind, RunErrorKind::TextTooLong { bytes: 1_025 });
    assert_eq!(
        error.located(&source).to_string(),
        "Line 3, column 33: this text would be 1,025 bytes long; text can be at most 1,024 bytes"
    );
    // What's kept, the `when`, the `{…}` and 65 for the bytes.
    assert_eq!(machine.units_spent(), 68);
    assert_eq!(messages(&machine), Vec::<&str>::new());
    run(&mut machine, 9.0, Pass::Close).unwrap();
    assert_eq!(messages(&machine), [format!("{filler}a9")], "1,024 bytes");
    let last = run(&mut machine, 10.0, Pass::Close).unwrap_err();
    assert_eq!(last.kind, RunErrorKind::TextTooLong { bytes: 1_025 });
    assert_eq!(run(&mut machine, 9.0, Pass::Close), Err(last), "for good");
}

// The error says how long the whole text would be, and not where it passed the most. The filler is as long as the
// checker lets a text be (LANGUAGE.md §5), so the text is too long before its last value.
#[test]
fn a_text_that_is_too_long_says_its_whole_length() {
    let filler = "a".repeat(1_024);
    let source = script(&format!(
        "when true {{ alert(\"{{close}}{filler}{{open}}\") }}"
    ));
    let error = run(&mut machine_of(&source), 10.0, Pass::Close).unwrap_err();
    assert_eq!(
        error.located(&source).to_string(),
        "Line 3, column 19: this text would be 1,027 bytes long; text can be at most 1,024 bytes"
    );
}

// LANGUAGE.md §8: 1 for each `{…}`, and 1 for every 16 bytes, rounded up. Each run pays, also when the alert has
// fired already.
#[test]
fn a_text_costs_its_values_and_its_bytes() {
    for (text, close, units) in [
        // What's kept, the `when`, and the call with its argument.
        ("a text without a value costs nothing", 1.0, 4),
        ("{close}", 1.0, 6),
        ("15 characters: {close}", 1.0, 6),
        ("15 characters: {close}", 10.0, 7),
        ("{close}{open}", 1.0, 7),
        // An operator besides.
        ("{close + open}", 1.0, 7),
    ] {
        let code = format!("when true on every tick {{ alert(\"{text}\") }}");
        let mut machine = machine_of(&script(&code));
        for _ in 0..2 {
            run(&mut machine, close, Pass::Tick).unwrap();
            assert_eq!(machine.units_spent(), units, "{text} at {close}");
        }
    }
}

// ADR 0014, "Running out": a run that runs out while it makes a text stops there.
#[test]
fn fuel_can_run_out_in_a_text() {
    let filler = "a".repeat(1_000);
    let code = format!(
        "\
when true {{
    for i in 0..20_000 {{
        alert(\"{filler}{{i}}\")
    }}
}}"
    );
    let source = script(&code);
    let mut machine = machine_of(&source);
    // The run starts with 3 units, and each pass takes 67, of which 63 for the bytes. So 22 are left for the pass
    // after 14,925, and its text needs more.
    let error = run(&mut machine, 1.0, Pass::Close).unwrap_err();
    assert_eq!(
        error.located(&source).to_string(),
        "Line 5, column 15: the script ran out of fuel on bar 0; each run of a bar gets 1,000,000 units"
    );
    assert_eq!(machine.units_spent(), UNITS_PER_RUN);
    assert_eq!(messages(&machine), Vec::<&str>::new());
}

// LANGUAGE.md §5: a text is a value like any other. A name, a parameter, a `return`, an `if` expression and a field of
// a record can hold one.
#[test]
fn a_text_is_a_value() {
    check_bars(
        "\
fn twice(a) = \"{a}{a}\"
fn first(p: bool, a, b) {
    if p { return a }
    return b
}
let kind = if close > 2 then \"high\" else \"low\"
let empty = \"\"
let made = \"{kind} {close:1}{empty}\"
let before = made
made = \"<{made}>\"
let r = record(name: twice(kind), size: 2, other: before)
let given = first(close > 2, r.name, r.other)
let again = r
again = record(name: empty, size: 3, other: \"{r.size}\")
let parts = \"{again.name}|{again.other}|{r.other}\"
for i in 0..3 { empty = \"{empty}{i}\" }",
        &[1.0, 3.0],
        &[
            ("kind", "\"low\" \"high\""),
            ("before", "\"low 1.0\" \"high 3.0\""),
            ("made", "\"<low 1.0>\" \"<high 3.0>\""),
            ("given", "\"low 1.0\" \"highhigh\""),
            ("parts", "\"|2|low 1.0\" \"|2|high 3.0\""),
            ("empty", "\"012\" \"012\""),
        ],
    );
}

// LANGUAGE.md §5: a `let` starts again on every bar, so a branch that isn't taken leaves its first text.
#[test]
fn a_let_starts_again_with_its_first_text() {
    check_bars(
        "\
let seen = \"\"
if close > 1 { seen = \"at {close}\" }",
        &[2.0, 1.0, 3.0],
        &[("seen", "\"at 2\" \"\" \"at 3\"")],
    );
}

// ADR 0014, "Text": a run starts without the texts of the last one. So a run that fails leaves an empty text in a name
// it didn't get to, and not what the run before it put there.
#[test]
fn a_failed_run_leaves_no_text_of_the_run_before() {
    let source = script(
        "\
let first = \"first {close}\"
for i in 0..close * 1_000_000 { }
let t = \"last {close}\"",
    );
    let mut machine = machine_of(&source);
    let texts = |of: &Machine| ["first", "t"].map(|name| written(value_of(of, &source, name)));
    run(&mut machine, 0.0, Pass::Tick).unwrap();
    assert_eq!(texts(&machine), ["\"first 0\"", "\"last 0\""]);
    let error = run(&mut machine, 1.0, Pass::Tick).unwrap_err();
    assert_eq!(error.kind, RunErrorKind::OutOfFuel);
    assert_eq!(texts(&machine), ["\"first 1\"", "\"\""], "it got to one");
    run(&mut machine, 0.5e-6, Pass::Close).unwrap();
    assert_eq!(texts(&machine), ["\"first 5e-7\"", "\"last 5e-7\""]);
}

// LANGUAGE.md §5: a field of a record comes from its place, whatever the record's other fields hold.
#[test]
fn a_record_can_hold_texts_among_other_values() {
    check_bars(
        "\
fn second(p) = p.b
fn inner(p) = \"{p.whole.b}{p.whole.n}{p.z}\"
let r = record(a: \"a\", n: close, b: \"b{close}\", c: true, d: \"d\")
let b = second(r)
let deep = inner(record(z: \"z\", whole: r, y: \"y\"))
let before = r[1].n",
        &[1.0, 2.0],
        &[
            ("b", "\"b1\" \"b2\""),
            ("deep", "\"b11z\" \"b22z\""),
            ("before", "na 1"),
        ],
    );
}

// ADR 0014, "Running out": the error is at the text, with the calls that led there, for each copy of a function.
#[test]
fn a_text_in_a_function_says_where_it_was_too_long() {
    let source = script(
        "\
fn four(a) = \"{a}{a}{a}{a}\"
fn long(a) = four(four(four(a)))
let short = long(\"{close}\")
let x = long(\"{close:17}\")",
    );
    let error = run(&mut machine_of(&source), 1.0, Pass::Close).unwrap_err();
    assert_eq!(
        error.located(&source).to_string(),
        "Line 3, column 14 (in four, called on line 4, in long, called on line 6): this text would be 1,216 bytes \
         long; text can be at most 1,024 bytes"
    );
}

// LANGUAGE.md §8: a text costs its values and its bytes wherever it's made, and a copy of one costs as much as a copy
// of a number.
#[test]
fn a_text_that_is_a_value_costs_the_same() {
    for (code, units) in [
        ("let t = \"a text without a value costs nothing\"", 1),
        // The `let`, the value and the bytes.
        ("let t = \"{close}\"", 3),
        ("let t = \"15 characters: {close * 10}\"", 5),
        ("let t = \"{none}\"", 2),
        ("let t = none\nt = none", 2),
        // A call, 8 arguments, and the copy of 8 values.
        (
            "let t = record(a: none, b: none, c: none, d: none, e: none, f: none, g: none, h: none)",
            9 + 2,
        ),
    ] {
        let units_of = |added: &str| {
            let mut machine = machine_of(&script(&format!("let none = \"\"\n{added}")));
            run(&mut machine, 1.0, Pass::Tick).unwrap();
            machine.units_spent()
        };
        assert_eq!(units_of(code) - units_of(""), units, "`{code}`");
    }
}

// LANGUAGE.md §8: the message of an alert is any text. It keeps what it said when it fired, also when the name it came
// from gets another text later in the run.
#[test]
fn any_text_can_be_a_message() {
    let code = "\
fn told(a) = \"told {a}\"
let word = \"first {close}\"
when close > 0 on every bar {
    alert(word)
    word = \"second\"
    alert(word)
    alert(if close > 1 then \"high\" else word)
    alert(told(close))
    alert(record(a: word, b: \"field\").b)
    alert(\"\")
}";
    let mut machine = machine_of(&script(code));
    for (close, expected) in [
        (1.0, ["first 1", "second", "second", "told 1", "field", ""]),
        (2.0, ["first 2", "second", "high", "told 2", "field", ""]),
    ] {
        run(&mut machine, close, Pass::Close).unwrap();
        assert_eq!(messages(&machine), expected);
    }
}

// LANGUAGE.md §7: `+` joins texts from the left, and so does `+=`. `==` and `!=` compare their characters, whichever
// way they were made.
#[test]
fn texts_join_and_compare() {
    check_bars(
        "\
fn are_same(a, b) = a == b
fn tag(name) = name + \"!\"
let none = \"\"
let a = \"é{close}\"
let joined = a + \"-\" + a + none
let both = none + a
let added = a
added += \"!\"
added += added
let still = a
let same = joined == \"é{close}-é{close}\"
let other = joined != \"é1-é1\"
let empty = none + none == \"\"
let part = \"ab\" == \"abc\"
let upper = \"a\" == \"A\"
let accent = \"é\" == \"e\u{301}\"
let in_braces = \"{a + none + a}{a}\"
let after = \"{a}{a + a}{a == both}\"
let given = are_same(\"x\", \"x\")
let tagged = tag(a)",
        &[1.0, 2.0],
        &[
            ("joined", "\"é1-é1\" \"é2-é2\""),
            ("both", "\"é1\" \"é2\""),
            ("added", "\"é1!é1!\" \"é2!é2!\""),
            ("still", "\"é1\" \"é2\""),
            ("same", "true true"),
            ("other", "false true"),
            ("empty", "true true"),
            ("part", "false false"),
            ("upper", "false false"),
            ("accent", "false false"),
            ("in_braces", "\"é1é1é1\" \"é2é2é2\""),
            ("after", "\"é1é1é1true\" \"é2é2é2true\""),
            ("given", "true true"),
            ("tagged", "\"é1!\" \"é2!\""),
        ],
    );
}

// ADR 0014, "Text": a join is at most 1,024 bytes too. The error is at its `+`, with the calls that led there, and at
// the statement for a `+=`.
#[test]
fn a_join_that_is_too_long_says_where() {
    for (code, expected) in [
        (
            format!(
                "fn twice(a: text) = a + a\nlet x = twice(twice(twice(twice(\"{}\"))))",
                "a".repeat(64)
            ),
            None,
        ),
        (
            format!(
                "fn twice(a: text) = a + a\nlet fits = twice(\"{0}\")\nlet x = twice(\"{0}{{close}}\")",
                "a".repeat(512)
            ),
            Some(
                "Line 3, column 23 (in twice, called on line 5): this text would be 1,026 bytes long; text can be at \
                  most 1,024 bytes",
            ),
        ),
        (
            format!("let x = \"{}\"\nx += x + \"b\"", "a".repeat(512)),
            Some(
                "Line 4, column 1: this text would be 1,025 bytes long; text can be at most 1,024 bytes",
            ),
        ),
    ] {
        let source = script(&code);
        let result = run(&mut machine_of(&source), 1.0, Pass::Close);
        let found = result.err().map(|error| error.located(&source).to_string());
        assert_eq!(found.as_deref(), expected, "{code}");
    }
}

// LANGUAGE.md §8: a join costs its operator and 1 for every 16 bytes it makes, rounded up, for each `+` of a chain. A
// comparison costs 1 for every 16 bytes of the shorter text, rounded down, also of a text with itself. The terms are the
// `let` (none for a `+=`), each operator, and the bytes.
#[test]
fn joins_and_comparisons_cost_their_bytes() {
    for (code, units) in [
        ("let x = none + none", 1 + 1),
        ("let x = short + none", 1 + 1 + 1),
        ("let x = none + long", 1 + 1 + 3),
        ("let x = long + long", 1 + 1 + 5),
        // 40, 80 and 120 bytes.
        ("let x = none + long + long + long", 1 + 3 + 3 + 5 + 8),
        ("long += short", 1 + 3),
        ("let x = long == long", 1 + 1 + 2),
        ("let x = long == \"{long}\"", 1 + 1 + 1 + 3 + 2),
        ("let x = long != other", 1 + 1 + 2),
        ("let x = other != long", 1 + 1 + 2),
        ("let x = short == long", 1 + 1),
        ("let x = long == short", 1 + 1),
        ("let x = none == none", 1 + 1),
    ] {
        let before = format!(
            "let none = \"\"\nlet short = \"ab\"\nlet long = \"{}\"\nlet other = \"{}\"\n",
            "a".repeat(40),
            "b".repeat(48)
        );
        let units_of = |added: &str| {
            let mut machine = machine_of(&script(&format!("{before}{added}")));
            run(&mut machine, 1.0, Pass::Tick).unwrap();
            machine.units_spent()
        };
        assert_eq!(units_of(code) - units_of(""), units, "`{code}`");
    }
}

// ADR 0014, "Fuel": a run without enough fuel for the bytes of a join or a comparison stops at its operator.
#[test]
fn fuel_can_run_out_at_an_operator_on_texts() {
    let long = "a".repeat(1_000);
    for operator in ["+ none", "== long"] {
        let source = script(&format!(
            "let none = \"\"\nlet long = \"{long}\"\nfor i in 0..20_000 {{\n    let made = (long {operator})\n}}"
        ));
        let mut machine = machine_of(&source);
        let error = run(&mut machine, 1.0, Pass::Close).unwrap_err();
        assert_eq!(
            error.located(&source).to_string(),
            "Line 6, column 22: the script ran out of fuel on bar 0; each run of a bar gets 1,000,000 units",
            "{operator}"
        );
        assert_eq!(machine.units_spent(), UNITS_PER_RUN);
    }
}

// ADR 0014, "Text": a join pays for its bytes before it makes the text, so one that's too long has paid for them.
#[test]
fn a_join_that_is_too_long_pays_first() {
    let source = script(&format!("let x = \"{}\"\nx += x + \"b\"", "a".repeat(512)));
    let mut machine = machine_of(&source);
    let error = run(&mut machine, 1.0, Pass::Tick).unwrap_err();
    assert_eq!(error.kind, RunErrorKind::TextTooLong { bytes: 1_025 });
    // What's kept, the `let`, the `+` with its 513 bytes, and the `+=` with 1,025.
    assert_eq!(machine.units_spent(), 1 + 1 + (1 + 33) + (1 + 65));
}
