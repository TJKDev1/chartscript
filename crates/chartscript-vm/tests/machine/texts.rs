//! The texts that runs make, worked out by hand (LANGUAGE.md §4 and §8; ADR 0013, "Printing"; ADR 0014, "Text").

use chartscript_vm::{
    Bars, Effect, Machine, Pass, RunError, RunErrorKind, Settings, UNITS_PER_RUN,
};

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

/// The messages that the last run of `machine` fired.
fn messages(machine: &Machine) -> Vec<&str> {
    let fired = machine.fired().map(|fired| match fired.effect {
        Effect::Alert { message } => message,
        Effect::Enter(_) | Effect::Exit { .. } | Effect::Cancel | _ => panic!("only alerts"),
    });
    fired.collect()
}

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

// The error says how long the whole text would be, and not where it passed the most.
#[test]
fn a_text_that_is_too_long_says_its_whole_length() {
    let filler = "a".repeat(2_000);
    let source = script(&format!(
        "when true {{ alert(\"{{close}}{filler}{{open}}\") }}"
    ));
    let error = run(&mut machine_of(&source), 10.0, Pass::Close).unwrap_err();
    assert_eq!(
        error.located(&source).to_string(),
        "Line 3, column 19: this text would be 2,003 bytes long; text can be at most 1,024 bytes"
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
