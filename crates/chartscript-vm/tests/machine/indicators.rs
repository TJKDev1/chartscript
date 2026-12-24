//! The built-ins that a kernel of the engine works out: what they give in a script, worked out by hand. The
//! engine tests the maths, so this is about the call: its arguments, ticks, `na`, and a kernel of its own
//! for each copy (BUILTINS.md §6 to §10; ADR 0012; ADR 0014, "Memory").

use chartscript_vm::{Bars, Machine, Pass, Settings, Value};

use crate::runs::{program_with, script};

/// The values of the names of `machine`'s script, each as text.
fn values(machine: &Machine, source: &str) -> Vec<String> {
    let found = machine.values(source).map(|(_, value)| match value {
        Value::Number(number) if number.is_nan() => String::from("na"),
        Value::Number(number) => format!("{}", (number * 1_000.0).round() / 1_000.0),
        Value::Bool(holds) => holds.to_string(),
        Value::Side(side) => format!("{side:?}"),
        Value::Color(_) | _ => panic!("a value the tests don't know"),
    });
    found.collect()
}

/// What each name of `code` holds after each bar that closes at `closes`, joined by spaces.
fn on_bars(code: &str, closes: &[f64]) -> Vec<String> {
    let source = script(code);
    let mut machine = Machine::new(program_with(&source, &Settings::new()));
    let bars = Bars {
        close: closes,
        ..Bars::default()
    };
    let mut lines: Vec<Vec<String>> = Vec::new();
    for _ in closes {
        machine.run(&bars, Pass::Close).unwrap();
        lines.push(values(&machine, &source));
    }
    let names = lines[0].len();
    let of_name = |name: usize| {
        lines
            .iter()
            .map(|line| line[name].as_str())
            .collect::<Vec<_>>()
    };
    (0..names).map(|name| of_name(name).join(" ")).collect()
}

const NONE: f64 = f64::NAN;

// BUILTINS.md §6.
#[test]
fn averages() {
    let code = "let a = sma(close, 3)\nlet b = ema(close, 3)\nlet c = sma(close, 1)";
    assert_eq!(
        on_bars(code, &[2.0, 4.0, 9.0, NONE, 1.0, 5.0, 3.0]),
        [
            // The window has an `na` until it has moved past it.
            "na na 5 na na na 3",
            // It carries on from 6 after the `na`. The weight is 2 / (3 + 1), so each value is halfway from the
            // last one to the close.
            "2 3 6 na 3.5 4.25 3.625",
            "2 4 9 na 1 5 3",
        ]
    );
}

// BUILTINS.md §7: the `rma` of the gains 2, 0, 3 and 0 over that of the losses 0, 1, 0 and 5.
#[test]
fn rsi() {
    let code = "let r = rsi(close, 2)";
    // After two changes the gains average 1 and the losses 0.5. Then 2 and 0.25, and 1 and 2.625. The result is
    // `100 × gains / (gains + losses)`: 100 × 1 / 1.5, 100 × 2 / 2.25 and 100 × 1 / 3.625.
    assert_eq!(
        on_bars(code, &[10.0, 12.0, 11.0, 14.0, 9.0]),
        ["na na 66.667 88.889 27.586"]
    );
    // It carries on after an `na`, with the change from the last close there was.
    assert_eq!(
        on_bars(code, &[10.0, 12.0, NONE, 11.0, 14.0]),
        ["na na na 66.667 88.889"]
    );
}

// BUILTINS.md §7. A record's fields by name, whichever way a script reads them.
#[test]
fn macd() {
    let code = "\
let m = macd(close, fast: 1, slow: 3, signal: 3)
let line = m.macd
let signal = m.signal
let hist = m.hist
let own = macd(close, signal: 3, slow: 3, fast: 1).signal
let before = macd(close, fast: 1, slow: 3, signal: 3)[1].hist
let whole = m[1].macd";
    assert_eq!(
        on_bars(code, &[1.0, 5.0, 9.0, 3.0]),
        [
            // The close less its `ema` over 3, which is 1, 3, 6 and 4.5.
            "0 2 3 -1.5",
            // The `ema` over 3 of that.
            "0 1 2 0.25",
            "0 1 1 -1.75",
            "0 1 2 0.25",
            "na 0 1 1",
            "na 0 2 3",
        ]
    );
    // With its defaults, 12, 26 and 9.
    let defaults = on_bars(
        "let a = macd(close).macd\nlet b = ema(close, 12) - ema(close, 26)",
        &[1.0, 5.0, 9.0],
    );
    assert_eq!(defaults[0], defaults[1]);
}

// BUILTINS.md §8: `atr` reads the bar itself.
#[test]
fn atr_reads_the_bar() {
    let source = script("let a = atr(2)");
    let of_closes = |closes: &[f64]| {
        let mut machine = Machine::new(program_with(&source, &Settings::new()));
        let bars = Bars {
            high: &[10.0, 12.0, 15.0],
            low: &[8.0, 9.0, 14.0],
            close: closes,
            ..Bars::default()
        };
        let mut found = Vec::new();
        for _ in closes {
            machine.run(&bars, Pass::Close).unwrap();
            found.extend(values(&machine, &source));
        }
        found
    };
    // The ranges are 2, 3 and `15 − 10`. Their average starts at (2 + 3) / 2, and then is (2.5 + 5) / 2.
    assert_eq!(of_closes(&[9.0, 10.0, 15.0]), ["na", "2.5", "3.75"]);
    // After a bar without a close the range is `15 − 14`.
    assert_eq!(of_closes(&[9.0, NONE, 15.0]), ["na", "2.5", "1.75"]);
}

// BUILTINS.md §10: `false`, and never `na`, when a value is `na`.
#[test]
fn crosses() {
    let code = "let over = crossover(close, 3)\nlet under = crossunder(close, 3)\n\
                let other = crossover(3, close)";
    // Bar 1 is at 3, not below it. Bar 5 comes after an `na`, so it has nothing to cross from.
    assert_eq!(
        on_bars(code, &[4.0, 3.0, 4.0, 2.0, NONE, 4.0]),
        [
            "false false true false false false",
            "false false false true false false",
            "false false false true false false",
        ]
    );
}

// From equal values, and a result that's too large for a number (BUILTINS.md §2 and §10).
#[test]
fn the_ends_of_the_rules() {
    let under = "let under = crossunder(close, 3)\nlet over = crossover(close, 3)";
    assert_eq!(
        on_bars(under, &[3.0, 2.0, 3.0, 4.0]),
        ["false true false false", "false false false true"]
    );
    let huge = on_bars("let a = sma(close, 2) is na", &[1.7e308, 1.7e308, 1.0]);
    assert_eq!(huge, ["true true false"]);
}

// ADR 0014, "Memory": a tick peeks, and only the close pushes. So ticks change nothing for the runs after them.
#[test]
fn a_tick_keeps_nothing() {
    let code = "let a = sma(close, 2)\nlet b = ema(close, 3)\nlet c = crossover(close, 5)\n\
                let r = rsi(close, 2)\nlet t = atr(2)";
    let source = script(code);
    let program = program_with(&source, &Settings::new());
    let mut live = Machine::new(program.clone());
    let mut reloaded = Machine::new(program);
    let closes = [4.0, 6.0, 5.0, 9.0, 3.0, 8.0];
    let bars = Bars {
        high: &closes,
        low: &closes,
        close: &closes,
        ..Bars::default()
    };
    for (bar, close) in closes.iter().enumerate() {
        let mut ticks = Vec::new();
        for price in [100.0, NONE, 1.0, *close] {
            let mut open = closes;
            open[bar] = price;
            let still_open = Bars {
                high: &open,
                low: &open,
                close: &open,
                ..Bars::default()
            };
            live.run(&still_open, Pass::Tick).unwrap();
            ticks = values(&live, &source);
        }
        live.run(&bars, Pass::Close).unwrap();
        reloaded.run(&bars, Pass::Close).unwrap();
        assert_eq!(
            values(&live, &source),
            values(&reloaded, &source),
            "bar {bar}"
        );
        assert_eq!(ticks, values(&live, &source), "a tick at the last price");
    }
    live.restart();
    live.run(&bars, Pass::Close).unwrap();
    assert_eq!(values(&live, &source)[..2], ["na", "4"], "as new");
}

// LANGUAGE.md §9: each call of a function, and each pass of a loop, has a kernel of its own.
#[test]
fn each_copy_has_its_own_kernel() {
    let code = "\
fn twice(x, n) = ema(x, n) * 2
let a = twice(close, 1)
let b = twice(close * 10, 3)
let c = 0
for i in 0..2 { c += sma(close + i, 2) ?? 0 }
let d = ema(ema(close, 3), 3)";
    assert_eq!(
        on_bars(code, &[1.0, 3.0, 5.0]),
        [
            // `a`: an `ema` over 1 is the close, doubled.
            "2 6 10",
            // `b`: the `ema` of 10, 30 and 50 is 10, 20 and 35, doubled.
            "20 40 70",
            // `c`: the averages 2 and 4 of the closes, and 3 and 5 of one more.
            "0 5 9",
            // `d`: the `ema` is 1, 2 and 3.5, and that of those 1, 1.5 and 2.5.
            "1 1.5 2.5",
        ]
    );
}

// LANGUAGE.md §5: any expression has a history, and a length can come from an input.
#[test]
fn an_indicator_is_a_value_like_any_other() {
    let code = "input n = 2 \"N\"\nlet a = sma(close, n)\nlet b = a[1]\nlet c = sma(close, n)[1]\n\
                let d = if crossover(close, a) then 1 else 0\nlet e = sma(close + 1, n * 2 - 2)";
    assert_eq!(
        on_bars(code, &[1.0, 3.0, 2.0, 6.0]),
        [
            // `a`: the average of each two closes.
            "na 2 2.5 4",
            // `b` and `c`: the same one bar later.
            "na na 2 2.5",
            "na na 2 2.5",
            // `d`: 6 is above 4, and 2 was below 2.5.
            "0 0 0 1",
            // `e`: `n * 2 - 2` is 2 as well, and each close is one more.
            "na 3 3.5 5",
        ]
    );
}

// The whole of it: what a trader writes, from the first bar to the alert.
#[test]
fn a_cross_of_averages_sends_an_alert() {
    let source = script(
        "let fast = ema(close, 2)\nlet slow = ema(close, 4)\n\
         when crossover(fast, slow) { alert(\"Golden cross\") }\nplot(fast, \"Fast\")",
    );
    let mut machine = Machine::new(program_with(&source, &Settings::new()));
    let closes = [10.0, 9.0, 8.0, 7.0, 8.0, 12.0, 13.0];
    let bars = Bars {
        close: &closes,
        ..Bars::default()
    };
    let mut fired = Vec::new();
    for bar in 0..closes.len() {
        machine.run(&bars, Pass::Close).unwrap();
        fired.extend(machine.fired().map(|_| bar));
    }
    // On bars 3, 4 and 5 the fast one is 7.48, 7.83 and 10.61, and the slow one 8.18, 8.11 and 9.66.
    assert_eq!(fired, [5]);
}

// BUILTINS.md §2, "Fuel": a call costs 1 and 1 for each argument, and a window its length on top.
#[test]
fn a_window_costs_its_length() {
    let units = |code: &str| {
        let mut machine = Machine::new(program_with(&script(code), &Settings::new()));
        let bars = Bars {
            close: &[1.0],
            ..Bars::default()
        };
        machine.run(&bars, Pass::Close).unwrap();
        machine.units_spent()
    };
    // The `let` costs 1, and every run 1 for what the script keeps.
    for (call, expected) in [
        ("sma(close, 50)", 53),
        ("ema(close, 50)", 3),
        ("rsi(close, 50)", 3),
        ("atr(50)", 2),
        ("crossover(close, 3)", 3),
        ("crossunder(close, 3)", 3),
    ] {
        assert_eq!(units(&format!("let a = {call}")), expected + 2, "{call}");
    }
}
