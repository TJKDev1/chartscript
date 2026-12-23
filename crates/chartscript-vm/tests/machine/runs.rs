//! What scripts hold on each bar, worked out by hand (LANGUAGE.md §5, §6, §8 and §12; ADR 0014, "A
//! run").

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{
    Bars, Machine, Pass, Program, RunErrorKind, Settings, Side, UNITS_PER_RUN, Value, compile,
};

/// A script with `code` from line 3 on.
fn script(code: &str) -> String {
    format!("chartscript 1\nindicator \"t\"\n{code}\n")
}

fn program_of(source: &str) -> Program {
    let tree = parse(source).unwrap();
    let checked = check(&tree);
    let messages: Vec<String> = checked
        .errors()
        .iter()
        .map(|error| error.message(source).to_string())
        .collect();
    assert_eq!(messages, Vec::<String>::new(), "the checker takes {source}");
    match compile(&checked, &Settings::new()) {
        Ok(program) => program,
        Err(error) => panic!("{}\n{source}", error.located(source)),
    }
}

/// What the name `name` holds.
fn value_of(machine: &Machine, source: &str, name: &str) -> Value {
    let found = machine.values(source).find(|(known, _)| *known == name);
    found.unwrap().1
}

/// `value` as it's written in a script.
fn written(value: Value) -> String {
    match value {
        Value::Number(number) if number.is_nan() => String::from("na"),
        Value::Number(number) => number.to_string(),
        Value::Bool(holds) => holds.to_string(),
        Value::Side(side) => format!("{side:?}"),
        _ => panic!("a value the tests don't know"),
    }
}

/// Runs `code` once on each of the bars that close at `closes`, and says what each of `names` holds
/// after each, as in `1 2 na`.
fn check_bars(code: &str, closes: &[f64], names: &[(&str, &str)]) {
    let source = script(code);
    let mut machine = Machine::new(program_of(&source));
    let bars = Bars {
        close: closes,
        ..Bars::default()
    };
    let mut found = vec![Vec::new(); names.len()];
    for bar in 0..closes.len() {
        assert_eq!(machine.closed_bars(), bar, "the bars that have closed");
        assert_eq!(machine.run(&bars, Pass::Close), Ok(()), "{code}");
        for (values, (name, _)) in found.iter_mut().zip(names) {
            values.push(written(value_of(&machine, &source, name)));
        }
    }
    for (values, (name, expected)) in found.iter().zip(names) {
        assert_eq!(values.join(" "), *expected, "`{name}` in\n{code}");
    }
}

// LANGUAGE.md §6: a `state` carries over what it was assigned.
#[test]
fn a_state_carries_over() {
    let code = "\
state total = 100
total = total[1]
total += close
state ups = 0
if close > close[1] { ups = ups[1] + 1 }
state seen = false
if close > 3 { seen = true }";
    check_bars(
        code,
        &[1.0, 2.0, 5.0, 3.0, 4.0],
        &[
            ("total", "101 103 108 111 115"),
            ("ups", "0 1 2 2 3"),
            ("seen", "false false true true true"),
        ],
    );
}

// LANGUAGE.md §5: a `state`'s history before the first bar is its initial value, as far back as the
// script keeps.
#[test]
fn a_state_has_its_initial_value_before_the_first_bar() {
    let code = "\
state s = 10
s = s[1] + close
let one = s[1]
let three = s[3]
let back = 5_000
back = back + close - 1
let far = s[back]";
    check_bars(
        code,
        &[1.0, 1.0, 1.0, 1.0, 1.0, 2.0],
        &[
            ("s", "11 12 13 14 15 17"),
            ("one", "10 11 12 13 14 15"),
            ("three", "10 10 10 11 12 13"),
            // On the last bar, `back` is one more than the script keeps.
            ("far", "10 10 10 10 10 na"),
        ],
    );
}

// LANGUAGE.md §5: any other value is empty before the first bar. ADR 0014, "Memory": a ring goes
// round.
#[test]
fn history_of_a_let_and_of_a_computed_value() {
    let code = "\
let x = close + 1
let two = x[2]
let up = close > 2
let was_up = up[2]
let doubled = (close * 2)[1]
let chain = x[1][1]
let now = x[0]
let same = x[2]";
    check_bars(
        code,
        &[1.0, 2.0, 3.0, 4.0, 5.0],
        &[
            ("two", "na na 2 3 4"),
            ("was_up", "false false false false true"),
            ("doubled", "na 2 4 6 8"),
            ("chain", "na na 2 3 4"),
            ("now", "2 3 4 5 6"),
            // The reads before it leave the ring alone.
            ("same", "na na 2 3 4"),
        ],
    );
}

// LANGUAGE.md §7: `p[1].price` is `p.price[1]`. The fields side by side share a ring, and each has
// its own values in it.
#[test]
fn history_of_the_fields_of_a_record() {
    let code = "\
let p = record(a: close, b: close * 10, up: close > 2, c: close * 100)
let b = p.b[2]
let c = p[1].c
let up = p[1].up
let q = p[3]
let a = q.a
state s = record(a: 0, b: 7, lit: true)
s = record(a: close, b: close * 10, lit: close > 3)
let sb = s[3].b
let lit = s[1].lit
let sb1 = s[1].b";
    check_bars(
        code,
        &[1.0, 2.0, 3.0, 4.0, 5.0],
        &[
            ("b", "na na 10 20 30"),
            ("c", "na 100 200 300 400"),
            ("up", "false false false true true"),
            ("a", "na na na 1 2"),
            ("sb", "7 7 7 10 20"),
            ("lit", "true false false false true"),
            ("sb1", "7 10 20 30 40"),
        ],
    );
}

// LANGUAGE.md §5: a computed index is rounded down, and one that no bar has gives the empty value.
#[test]
fn a_computed_index() {
    let code = "\
let x = close * 10
let back = 0
back = close
let a = x[back]
let b = x[back + 0.9]
let c = x[-back - 1]
let d = close[back]
let e = x[na + back]
let flag = is_closed[back]";
    check_bars(
        code,
        &[0.0, 1.0, 3.0, 2.0],
        &[
            ("a", "0 0 na 10"),
            ("b", "0 0 na 10"),
            ("c", "na na na na"),
            ("d", "0 0 na 1"),
            ("e", "na na na na"),
            ("flag", "true true false true"),
        ],
    );
}

// LANGUAGE.md §9: each call keeps its own, and so does each pass of a loop with one in it.
#[test]
fn each_call_and_pass_keeps_its_own() {
    let code = "\
fn count(holds) {
    state n = 0
    if holds { n = n[1] + 1 }
    return n
}
fn past(src, back) {
    let double = src * 2
    return double[back]
}
let high_ones = count(close > 2)
let low_ones = count(close <= 2)
let a = past(close, 1)
let b = past(close + 100, 2)
let total = 0
for i in 1..=3 { total = total * 10 + count(close >= i) }";
    check_bars(
        code,
        &[1.0, 2.0, 3.0, 3.0],
        &[
            ("high_ones", "0 0 1 2"),
            ("low_ones", "1 2 2 2"),
            ("a", "na 2 4 6"),
            ("b", "na na 202 204"),
            // The three counts, as digits.
            ("total", "100 210 321 432"),
        ],
    );
}

// LANGUAGE.md §9 and §4: a loop over a range, and its variable as an index.
#[test]
fn a_loop_reads_as_far_back_as_its_variable() {
    let code = "\
let src = close + 0
let total = 0
for i in 0..3 { total += src[i] ?? 0 }
let halves = 0
for i in 0.5..3 { halves = halves * 10 + i }
let none = 5
for i in 3..=2 { none = i }";
    check_bars(
        code,
        &[1.0, 2.0, 3.0, 4.0],
        &[
            ("total", "1 3 6 9"),
            ("halves", "67.5 67.5 67.5 67.5"),
            ("none", "5 5 5 5"),
        ],
    );
}

// LANGUAGE.md §5 and §12: the first bars of a `state`, with runs while they're open.
#[test]
fn the_first_bars_of_a_state() {
    for (code, expected) in [
        // On the second bar, 3 bars back is before the first. On the fourth, it's the first.
        ("state s = 5\ns = close\nlet a = s[3]", "5 5 5 1 2"),
        ("state s = 0\ns = s[1] + 1\nlet a = s", "1 2 3 4 5"),
        (
            "state s = record(a: 8, b: 9)\ns = record(a: 0, b: close)\nlet a = s[2].b",
            "9 9 1 2 3",
        ),
    ] {
        let source = script(code);
        let mut machine = Machine::new(program_of(&source));
        let closes = [1.0, 2.0, 3.0, 4.0, 5.0];
        let mut found = Vec::new();
        for _ in 0..closes.len() {
            for pass in [Pass::Tick, Pass::Tick, Pass::Close] {
                let bars = Bars {
                    close: &closes,
                    ..Bars::default()
                };
                assert_eq!(machine.run(&bars, pass), Ok(()), "{code}");
                found.push(written(value_of(&machine, &source, "a")));
            }
        }
        let each: Vec<String> = found.chunks(3).map(|runs| runs[0].clone()).collect();
        assert!(
            found
                .chunks(3)
                .all(|runs| runs.iter().all(|run| *run == runs[0])),
            "every run of a bar gives the same: {found:?}"
        );
        assert_eq!(each.join(" "), expected, "{code}");
    }
}

// ADR 0024: this loop ends on 2.5 when `i` is 1, so it reads 5 bars back.
#[test]
fn a_loop_with_a_fraction_for_a_start_reads_what_it_needs() {
    let code = "\
let src = close + 0
let last = 0
for i in 0..=1 { for j in i * 0.5..3 { last = src[j * 2] ?? -1 } }";
    check_bars(
        code,
        &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
        &[("last", "-1 -1 -1 -1 -1 1 2")],
    );
}

// LANGUAGE.md §12: a run on an open bar leaves nothing behind, whatever it assigned.
#[test]
fn a_tick_leaves_nothing_for_the_next_run() {
    let code = "\
state first = close
state total = 0
total = total[1] + close
let x = close + 0
let before = x[1]
let two = total[2]
let computed = (close + 1)[1]
let done = is_closed
let was_done = is_closed[1]
let index = bar_index
state begun = close > 45
state seen = false
if close > 45 { seen = true }
let up = close > 45
let was_up = up[1]
let was_high = (close > 45)[1]";
    let source = script(code);
    let mut machine = Machine::new(program_of(&source));
    let mut closes = Vec::new();
    let mut found = Vec::new();
    for (tick, close) in [(50.0, 1.0), (60.0, 2.0), (70.0, 4.0)] {
        for (price, pass) in [
            (tick, Pass::Tick),
            (tick + 1.0, Pass::Tick),
            (close, Pass::Close),
        ] {
            closes.truncate(machine.closed_bars());
            closes.push(price);
            let bars = Bars {
                close: &closes,
                ..Bars::default()
            };
            assert_eq!(machine.run(&bars, pass), Ok(()), "a run");
            let values = machine.values(&source).map(|(_, value)| written(value));
            found.push(values.collect::<Vec<_>>().join(" "));
        }
    }
    assert_eq!(
        found,
        [
            // On the first bar, a `state` starts from this run's own first value.
            "50 50 50 na 0 na false false 0 true true true false false",
            "51 51 51 na 0 na false false 0 true true true false false",
            "1 1 1 na 0 na true false 0 false false false false false",
            "1 61 60 1 0 2 false true 1 false true true false false",
            "1 62 61 1 0 2 false true 1 false true true false false",
            "1 3 2 1 0 2 true true 1 false false false false false",
            "1 73 70 2 1 3 false true 2 false true true false false",
            "1 74 71 2 1 3 false true 2 false true true false false",
            "1 7 4 2 1 3 true true 2 false false false false false",
        ]
    );
}

// BUILTINS.md §4: what a script reads of the bars, now and earlier.
#[test]
fn the_fields_of_the_bars() {
    let source = script(
        "\
let a = open + high * 10 + low * 100 + close * 1_000 + volume * 10_000
let b = hl2
let c = time
let d = time[1]
let e = volume[1]",
    );
    let mut machine = Machine::new(program_of(&source));
    let bars = Bars {
        open: &[1.0, 2.0],
        high: &[4.0, 5.0],
        low: &[2.0, 1.0],
        close: &[3.0, 4.0],
        volume: &[7.0, 8.0],
        time: &[60_000_000_000, 120_000_000_000],
    };
    let mut found = Vec::new();
    for _ in 0..2 {
        assert_eq!(machine.run(&bars, Pass::Close), Ok(()), "a run");
        let values = machine.values(&source).map(|(_, value)| written(value));
        found.push(values.collect::<Vec<_>>().join(" "));
    }
    assert_eq!(found, ["73241 3 60000 na na", "84152 3 120000 60000 7"]);
}

// `values` gives the names outside every block and function that hold one value.
#[test]
fn values_are_of_the_scripts_own_names() {
    let source = script(
        "\
input n = 4 \"N\"
fn f(x) {
    let inside = x + 1
    return inside
}
let a = f(n)
if a > 1 {
    let in_a_block = 1
}
for i in 0..2 { let in_a_loop = i }
let pair = record(x: 1, y: 2)
state b = a == 5
let c = na",
    );
    let mut machine = Machine::new(program_of(&source));
    assert_eq!(machine.run(&Bars::default(), Pass::Close), Ok(()));
    let found: Vec<String> = machine
        .values(&source)
        .map(|(name, value)| format!("{name} = {}", written(value)))
        .collect();
    assert_eq!(found, ["a = 5", "b = true", "c = na"]);
}

#[test]
fn a_side_is_a_value() {
    let source = script(
        "input way = long \"Way\"\nlet a = way\nlet b = if close > 1 then short else way\nlet c = b[1]",
    );
    let mut machine = Machine::new(program_of(&source));
    let bars = Bars {
        close: &[1.0, 2.0, 3.0],
        ..Bars::default()
    };
    let mut found = Vec::new();
    for _ in 0..3 {
        assert_eq!(machine.run(&bars, Pass::Close), Ok(()), "a run");
        found.push(["a", "b", "c"].map(|name| value_of(&machine, &source, name)));
    }
    let [long, short, flat] = [Side::Long, Side::Short, Side::Flat].map(Value::Side);
    assert_eq!(
        found,
        [
            [long, long, flat],
            [long, short, long],
            [long, short, short]
        ]
    );
}

/// The error of the first run of `code` that fails, on bars that close at 0, 1, 2 and so on.
fn error_of(code: &str) -> String {
    let source = script(code);
    let mut machine = Machine::new(program_of(&source));
    let closes: Vec<f64> = (0..10).map(f64::from).collect();
    let bars = Bars {
        close: &closes,
        ..Bars::default()
    };
    let failed = closes
        .iter()
        .find_map(|_| machine.run(&bars, Pass::Close).err());
    failed.unwrap().located(&source).to_string()
}

// LANGUAGE.md §8: 1,000,000 units are enough for 1,000,000 operations and not for one more. A run
// pays 1 for what it keeps, 1 for the loop and 1 for each pass.
#[test]
fn a_run_gets_a_million_units() {
    let source = script("for i in 0..999_998 { }");
    let mut machine = Machine::new(program_of(&source));
    assert_eq!(machine.run(&Bars::default(), Pass::Close), Ok(()));
    assert_eq!(machine.units_spent(), UNITS_PER_RUN);
    assert_eq!(
        error_of("for i in 0..999_999 { }"),
        "Line 3, column 1: the script ran out of fuel on bar 0; each run of a bar gets 1,000,000 \
         units"
    );
}

// ADR 0014, "Fuel": it stops at the operation where a run in source order would, on the bar and in
// the call it was in. Each `let` in front leaves one unit less for the last pass, which pays for
// itself, then for `t * 2`, the `+` and the assignment.
#[test]
fn a_run_out_of_fuel_says_where() {
    let place_after = |count: usize| {
        let before: Vec<String> = (0..count)
            .map(|index| format!("let a{index} = 1\n"))
            .collect();
        let looped = "let t = 0\nfor i in 0..close * 300_000 { t = 1 + t * 2 }";
        let error = error_of(&format!("{}{looped}", before.concat()));
        let (place, rest) = error.split_once(": ").unwrap();
        assert_eq!(
            rest,
            "the script ran out of fuel on bar 1; each run of a bar gets 1,000,000 units"
        );
        String::from(place)
    };
    // The loop, the assignment, the `+`, the `*`, and the loop again.
    assert_eq!(
        [0, 1, 2, 3, 4].map(place_after),
        [
            "Line 4, column 1",
            "Line 5, column 31",
            "Line 6, column 37",
            "Line 7, column 41",
            "Line 8, column 1",
        ]
    );
}

// ADR 0014, "Running out".
#[test]
fn a_final_pass_that_runs_out_stops_the_script_and_a_tick_does_not() {
    let source = script(
        "\
fn slow(count) {
    let t = 0
    for i in 0..count { t += 1 }
    return t
}
state n = 0
n = n[1] + 1
let t = slow(close)",
    );
    let mut machine = Machine::new(program_of(&source));
    let run = |on: &mut Machine, close: f64, pass| {
        let closes = [1.0, close, close];
        let bars = Bars {
            close: &closes,
            ..Bars::default()
        };
        on.run(&bars, pass)
    };
    assert_eq!(run(&mut machine, 1.0, Pass::Close), Ok(()), "bar 0");
    let error = run(&mut machine, 500_000.0, Pass::Tick).unwrap_err();
    assert_eq!(error.kind, RunErrorKind::OutOfFuel);
    assert_eq!(machine.units_spent(), UNITS_PER_RUN);
    assert_eq!(
        error.located(&source).to_string(),
        "Line 5, column 25 (in slow, called on line 10): the script ran out of fuel on bar 1; each \
         run of a bar gets 1,000,000 units",
    );
    assert_eq!(run(&mut machine, 2.0, Pass::Close), Ok(()), "bar 1 closes");
    assert_eq!(written(value_of(&machine, &source, "n")), "2", "no tick");
    let last = run(&mut machine, 500_000.0, Pass::Close).unwrap_err();
    assert_eq!(last.bar, 2);
    assert_eq!(machine.closed_bars(), 2, "bar 2 doesn't close");
    for pass in [Pass::Tick, Pass::Close] {
        let again = run(&mut machine, 1.0, pass);
        assert_eq!(again, Err(last.clone()), "every later run");
    }
}

// The fuzz target `vm` starts from these, because few scripts that it makes up from the docs' run.
#[test]
fn the_seeds_of_the_fuzz_target_run() {
    let closes = [1.0, 2.0, 1.5, f64::NAN, 4.0];
    let bars = Bars {
        open: &closes,
        high: &closes,
        low: &closes,
        close: &closes,
        ..Bars::default()
    };
    for source in [
        include_str!("../../../../fuzz/seeds/vm/functions.cs"),
        include_str!("../../../../fuzz/seeds/vm/history.cs"),
        include_str!("../../../../fuzz/seeds/vm/loops.cs"),
        include_str!("../../../../fuzz/seeds/vm/records.cs"),
        include_str!("../../../../fuzz/seeds/vm/state.cs"),
        include_str!("../../../../fuzz/seeds/vm/values.cs"),
    ] {
        let mut machine = Machine::new(program_of(source));
        for bar in 0..closes.len() {
            assert_eq!(machine.run(&bars, Pass::Close), Ok(()), "{bar} of {source}");
        }
    }
}
