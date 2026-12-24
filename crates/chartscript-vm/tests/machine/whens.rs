//! When the block of a `when` runs, and what it fires, worked out by hand (LANGUAGE.md §8; ADR 0002,
//! ADR 0014, "`when`, alerts and orders").

use chartscript_vm::{Bars, Effect, Fired, Machine, Pass, RunError, Settings, Value};

use crate::runs::{program_with, script};

fn machine_of(source: &str) -> Machine {
    Machine::new(program_with(source, &Settings::new()))
}

/// Runs `machine` on its next bar, which opens at 2 and has this close.
fn run(machine: &mut Machine, close: f64, pass: Pass) -> Result<(), RunError> {
    let rows = machine.closed_bars().strict_add(1);
    let bars = Bars {
        open: &vec![2.0; rows],
        close: &vec![close; rows],
        ..Bars::default()
    };
    machine.run(&bars, pass)
}

/// What the last run of `machine` fired.
fn messages(machine: &Machine) -> String {
    let fired = machine.fired().map(|fired| match fired.effect {
        Effect::Alert { message } => message,
        _ => panic!("an effect the tests don't know"),
    });
    fired.collect::<Vec<_>>().join(" ")
}

/// Three bars: each has the closes of its ticks, and its last one.
const BARS: [(&[f64], f64); 4] = [
    (&[3.0, 1.0, 4.0], 1.0),
    (&[3.0, 1.0, 4.0], 3.0),
    (&[4.0, 1.0], 5.0),
    (&[1.0, 3.0, 4.0], 3.0),
];

/// What `code` fires on each run over [`BARS`]: a `.` for a run that fires nothing, and a `|` before the
/// run that closes a bar.
fn timeline(code: &str) -> String {
    let source = script(code);
    let mut machine = machine_of(&source);
    let mut runs = Vec::new();
    let mut note = |machine: &Machine, before: &str| {
        let fired = messages(machine);
        let shown = if fired.is_empty() { "." } else { &fired };
        runs.push(format!("{before}{shown}"));
    };
    for (ticks, last) in BARS {
        for close in ticks {
            run(&mut machine, *close, Pass::Tick).unwrap();
            note(&machine, "");
        }
        run(&mut machine, last, Pass::Close).unwrap();
        note(&machine, "|");
    }
    runs.join(" ")
}

// LANGUAGE.md §8, the table of forms. The close is above the open on the last pass of the second bar and
// both after it, so the condition turns true only on that one.
#[test]
fn each_form_runs_when_the_table_says() {
    for (form, expected) in [
        ("", ". . . |. . . . |a . . |. . . . |."),
        ("on close", ". . . |. . . . |a . . |. . . . |."),
        ("on tick", "a . . |. a . . |. . . |. . . . |."),
        ("on every bar", ". . . |. . . . |a . . |a . . . |a"),
        ("on every tick", "a . . |. a . . |. a . |. . a . |."),
    ] {
        let code = format!("when close > open {form} {{ alert(\"a\") }}");
        assert_eq!(timeline(&code), expected, "`{form}`");
    }
}

// LANGUAGE.md §8: a condition that holds on the first bar turned true there, because it counts as false
// before.
#[test]
fn a_condition_is_false_before_the_first_bar() {
    let code = "when true { alert(\"a\") }\nwhen close is na { alert(\"b\") }";
    assert_eq!(timeline(code), ". . . |a . . . |. . . |. . . . |.");
}

// ADR 0014: an `on tick` block runs on every tick where the condition holds and didn't on the last closed
// bar, and only its alerts are once per bar.
#[test]
fn a_block_runs_again_on_each_tick() {
    let code = "\
let runs = 0
when close > open on tick {
    runs = close
    alert(\"a\")
}";
    let source = script(code);
    let mut machine = machine_of(&source);
    let mut found = Vec::new();
    for close in [3.0, 1.0, 4.0] {
        run(&mut machine, close, Pass::Tick).unwrap();
        let (_, value) = machine.values(&source).next().unwrap();
        found.push((value, messages(&machine)));
    }
    let expected = [(3.0, "a"), (0.0, ""), (4.0, "")]
        .map(|(value, fired)| (Value::Number(value), fired.to_owned()));
    assert_eq!(found, expected);
}

// LANGUAGE.md §3 and §8: what a block changes in a `state` rolls back with each tick, and carries over when
// the bar closes.
#[test]
fn a_block_changes_state_like_an_if() {
    let code = "\
state count = 0
when close > open on every tick { count = count[1] + 1 }";
    let source = script(code);
    let mut machine = machine_of(&source);
    let mut found = Vec::new();
    for (close, pass) in [
        (3.0, Pass::Tick),
        (3.0, Pass::Tick),
        (3.0, Pass::Close),
        (3.0, Pass::Tick),
        (1.0, Pass::Tick),
        (3.0, Pass::Close),
    ] {
        run(&mut machine, close, pass).unwrap();
        found.push(machine.values(&source).next().unwrap().1);
    }
    let expected = [1.0, 1.0, 1.0, 2.0, 1.0, 2.0].map(Value::Number);
    assert_eq!(found, expected);
}

// LANGUAGE.md §8: at most once per bar in a loop too, and each statement on its own, in the order they run.
#[test]
fn each_statement_fires_once_a_bar() {
    let code = "\
when close > 0 on every bar {
    for i in 0..3 {
        if i == 1 { alert(\"b\") }
        alert(\"a\")
    }
    alert(\"a\")
}";
    assert_eq!(
        timeline(code),
        ". . . |a b a . . . |a b a . . |a b a . . . |a b a"
    );
}

// LANGUAGE.md §3: only the bars that arrived after the script was added are live. Until a host says which
// do, none is.
#[test]
fn only_bars_that_arrive_live_send_alerts() {
    let mut machine = machine_of(&script("when true on every tick { alert(\"a\") }"));
    let is_live = |machine: &Machine| machine.fired().next().map(|fired| fired.is_live);
    let mut close = |machine: &mut Machine| {
        run(machine, 1.0, Pass::Close).unwrap();
        is_live(machine)
    };
    assert_eq!(close(&mut machine), Some(false), "history");
    machine.set_live_from(2);
    assert_eq!(
        close(&mut machine),
        Some(false),
        "still open when it was added"
    );
    assert_eq!(close(&mut machine), Some(true), "the first to arrive");
    assert_eq!(close(&mut machine), Some(true));
    machine.restart();
    assert_eq!(machine.fired().count(), 0, "as new");
    assert_eq!(close(&mut machine), Some(false), "after a bar was revised");
}

// ADR 0014, "Running out": a run that fails fires nothing, and leaves the alert for the next run on the
// bar.
#[test]
fn a_failed_run_fires_nothing() {
    let code = "\
when true on every tick { alert(\"a\") }
for i in 0..close * 1_000 { }";
    let mut machine = machine_of(&script(code));
    run(&mut machine, 2_000.0, Pass::Tick).unwrap_err();
    assert_eq!(messages(&machine), "", "out of fuel after the alert");
    run(&mut machine, 1.0, Pass::Tick).unwrap();
    assert_eq!(messages(&machine), "a", "the next tick");
    run(&mut machine, 2_000.0, Pass::Tick).unwrap_err();
    assert_eq!(messages(&machine), "");
    run(&mut machine, 1.0, Pass::Tick).unwrap();
    assert_eq!(messages(&machine), "", "it has fired on this bar");
    machine.run(&Bars::default(), Pass::Tick).unwrap_err();
    assert_eq!(messages(&machine), "", "no bar");
    run(&mut machine, 1.0, Pass::Close).unwrap();
    run(&mut machine, 1.0, Pass::Tick).unwrap();
    assert_eq!(messages(&machine), "a", "the next bar");
    run(&mut machine, 2_000.0, Pass::Close).unwrap_err();
    assert_eq!(messages(&machine), "", "the script has stopped");
    run(&mut machine, 1.0, Pass::Tick).unwrap_err();
    assert_eq!(messages(&machine), "", "for good");
}

// A host finds the statement of an alert by its place.
#[test]
fn an_alert_has_its_place() {
    let source = script("when true { alert(\"RSI \\\"high\\\" {{x}}\") }");
    let mut machine = machine_of(&source);
    run(&mut machine, 1.0, Pass::Close).unwrap();
    let fired: Vec<Fired<'_>> = machine.fired().collect();
    let [alert] = fired.as_slice() else {
        panic!("one alert: {fired:?}");
    };
    assert_eq!(
        alert.span.text(&source),
        "alert(\"RSI \\\"high\\\" {{x}}\")"
    );
    let message = "RSI \"high\" {x}";
    assert_eq!(alert.effect, Effect::Alert { message });
}
