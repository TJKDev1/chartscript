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
        Effect::Enter(_) | Effect::Exit { .. } | Effect::Cancel | _ => panic!("only alerts"),
    });
    fired.collect::<Vec<_>>().join(" ")
}

/// Four bars that open at 2: the closes of each one's ticks, and its final close.
const BARS: [(&[f64], f64); 4] = [
    (&[3.0, 1.0, 4.0], 1.0), // close > open: yes no yes | no
    (&[3.0, 1.0, 4.0], 3.0), //               yes no yes | yes
    (&[4.0, 1.0], 5.0),      //               yes no     | yes
    (&[1.0, 3.0, 4.0], 3.0), //               no yes yes | yes
];

/// What `code` fires on each bar of [`BARS`]: its ticks, a `|`, and the run that closes it, with a `.` for a run
/// that fires nothing.
fn on_bars(code: &str) -> Vec<String> {
    let source = script(code);
    let mut machine = machine_of(&source);
    let mut fired_on = |close: f64, pass: Pass| {
        run(&mut machine, close, pass).unwrap();
        let fired = messages(&machine);
        if fired.is_empty() {
            String::from(".")
        } else {
            fired
        }
    };
    let mut bars = Vec::new();
    for (ticks, last) in BARS {
        let mut line: String = ticks
            .iter()
            .map(|close| fired_on(*close, Pass::Tick))
            .collect();
        line.push('|');
        line.push_str(&fired_on(last, Pass::Close));
        bars.push(line);
    }
    bars
}

// LANGUAGE.md §8, the table of forms. This shows the first alert of each bar;
// `a_block_runs_again_on_each_tick` has the runs of the block.
#[test]
fn each_form_fires_when_the_table_says() {
    for (form, expected) in [
        ("", ["...|.", "...|a", "..|.", "...|."]),
        ("on close", ["...|.", "...|a", "..|.", "...|."]),
        ("on tick", ["a..|.", "a..|.", "..|.", "...|."]),
        ("on every bar", ["...|.", "...|a", "..|a", "...|a"]),
        ("on every tick", ["a..|.", "a..|.", "a.|.", ".a.|."]),
    ] {
        let code = format!("when close > open {form} {{ alert(\"a\") }}");
        assert_eq!(on_bars(&code), expected, "`{form}`");
    }
}

// LANGUAGE.md §8: a condition that holds on the first bar turned true there, because it counts as false
// before.
#[test]
fn a_condition_is_false_before_the_first_bar() {
    let code = "when true { alert(\"a\") }\nwhen close is na { alert(\"b\") }";
    assert_eq!(on_bars(code), ["...|a", "...|.", "..|.", "...|."]);
}

// ADR 0014: an `on tick` block runs on every tick where the condition holds and didn't on the last closed
// bar, and only its alerts are once per bar.
#[test]
fn a_block_runs_again_on_each_tick() {
    let code = "\
let seen = 0
when close > open on tick {
    seen = close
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
        on_bars(code),
        ["...|a b a", "...|a b a", "..|a b a", "...|a b a"]
    );
}

/// Whether what the last run of `machine` fired is live, or `None` if it fired nothing.
fn liveness(machine: &Machine) -> Option<bool> {
    machine.fired().next().map(|fired| fired.is_live)
}

// LANGUAGE.md §3: only the bars that arrived after the script was added are live. Until a host says which
// do, none is.
#[test]
fn only_bars_that_arrive_live_send_alerts() {
    let mut machine = machine_of(&script("when true on every tick { alert(\"a\") }"));
    let close = |running: &mut Machine| {
        run(running, 1.0, Pass::Close).unwrap();
        liveness(running)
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

// ADR 0014: a run is live or not from its start, and a bar that has had a run before a host says it's live never
// becomes live.
#[test]
fn a_bar_that_has_had_a_run_never_becomes_live() {
    let source =
        script("when true on every tick { alert(\"a\") }\nwhen true on every bar { alert(\"b\") }");
    let mut machine = machine_of(&source);
    run(&mut machine, 1.0, Pass::Close).unwrap();
    run(&mut machine, 1.0, Pass::Tick).unwrap();
    assert_eq!(liveness(&machine), Some(false));
    // `closed_bars` is the open bar, which was loaded.
    machine.set_live_from(machine.closed_bars());
    assert_eq!(liveness(&machine), Some(false), "a run that has been");
    run(&mut machine, 1.0, Pass::Close).unwrap();
    assert_eq!(liveness(&machine), Some(false), "the same bar closes");
    run(&mut machine, 1.0, Pass::Tick).unwrap();
    assert_eq!(liveness(&machine), Some(true), "the next bar");
    // Saying it again, or with an older row, changes nothing for the live bars.
    for row in [2, 0] {
        machine.set_live_from(row);
        assert_eq!(liveness(&machine), Some(true));
    }
    run(&mut machine, 1.0, Pass::Close).unwrap();
    assert_eq!(liveness(&machine), Some(true));
    machine.set_live_from(4);
    run(&mut machine, 1.0, Pass::Close).unwrap();
    assert_eq!(liveness(&machine), Some(false), "a later row");
    run(&mut machine, 1.0, Pass::Close).unwrap();
    assert_eq!(liveness(&machine), Some(true));
}

// The docs of `set_live_from`: after a restart, the number of rows loaded again, the open one included.
#[test]
fn a_restart_fires_nothing_live_twice() {
    let mut machine = machine_of(&script("when true on every tick { alert(\"a\") }"));
    machine.set_live_from(0);
    run(&mut machine, 1.0, Pass::Close).unwrap();
    run(&mut machine, 1.0, Pass::Tick).unwrap();
    assert_eq!(liveness(&machine), Some(true), "the bar 1");
    machine.restart();
    run(&mut machine, 1.0, Pass::Close).unwrap();
    machine.set_live_from(2);
    for pass in [Pass::Tick, Pass::Close] {
        run(&mut machine, 1.0, pass).unwrap();
        assert_ne!(liveness(&machine), Some(true), "the bar 1 again");
    }
    run(&mut machine, 1.0, Pass::Tick).unwrap();
    assert_eq!(liveness(&machine), Some(true), "the bar 2");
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
