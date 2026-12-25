//! The compiler and the VM never panic on any script the checker takes, on any prices, and give the
//! same bits every time. A run on an open bar changes nothing for the runs after it (LANGUAGE.md
//! §12). The input is a script, and after its first NUL the bytes of the prices, if it has one.
#![no_main]

use chartscript_check::check;
use chartscript_syntax::{Span, parse};
use chartscript_vm::{
    Account, Bars, CompileErrorKind, Drawn, Machine, Pass, RunError, Settings, Side, UNITS_PER_RUN,
    Value, compile,
};
use libfuzzer_sys::fuzz_target;

/// The bars a script runs on, unless it uses [`MOST_UNITS`] before.
const BARS: usize = 8;

/// The units after which a script has run enough. A run on its own can use [`UNITS_PER_RUN`].
const MOST_UNITS: u32 = 2_000_000;

/// The bytes of a price.
const PRICE_BYTES: usize = 8;

fuzz_target!(|input: &[u8]| {
    let mut parts = input.splitn(2, |byte| *byte == 0);
    let Some(source) = parts
        .next()
        .and_then(|text| core::str::from_utf8(text).ok())
    else {
        return;
    };
    let Ok(tree) = parse(source) else {
        return;
    };
    let checked = check(&tree);
    if checked.has_errors() {
        return;
    }
    let program = match compile(&checked, &Settings::new()) {
        Ok(program) => program,
        Err(error) => {
            assert!(
                error.kind != CompileErrorKind::Internal,
                "a bug in the compiler: {}",
                error.located(source)
            );
            return;
        }
    };
    let again = compile(&checked, &Settings::new()).expect("it compiled before");
    assert_eq!(
        program.listing().to_string(),
        again.listing().to_string(),
        "the same program twice"
    );
    let prices = prices_of(parts.next().unwrap_or_default());
    run_on(source, Machine::new(program), Machine::new(again), &prices);
});

/// The price at each place, bar by bar, open, high, low, close and volume, from `bytes`. What they
/// leave out is made up.
fn prices_of(bytes: &[u8]) -> [Vec<f64>; 5] {
    let mut given = bytes.chunks_exact(PRICE_BYTES).map(|chunk| {
        let bits = chunk.try_into().expect("a chunk of that length");
        f64::from_le_bytes(bits)
    });
    let mut columns: [Vec<f64>; 5] = Default::default();
    let mut made_up = 100.0;
    for _ in 0..BARS {
        for column in &mut columns {
            made_up = next_price(made_up);
            column.push(given.next().unwrap_or(made_up));
        }
    }
    columns
}

/// The made-up price after `price`: they go up and down, and stay between 0 and 200.
fn next_price(price: f64) -> f64 {
    if price > 100.0 {
        price - 61.5
    } else {
        price + 40.25
    }
}

/// Runs the script on `prices` with two machines, one with runs on each bar while it's open too.
fn run_on(source: &str, mut live: Machine, mut reloaded: Machine, prices: &[Vec<f64>; 5]) {
    let [open, high, low, close, volume] = prices;
    let time: Vec<i64> = (0..BARS)
        .map(|bar| i64::try_from(bar).expect("a few bars"))
        .collect();
    let bars = Bars {
        open,
        high,
        low,
        close,
        volume,
        time: &time,
    };
    let still_open = Bars {
        high: close,
        close: low,
        ..bars
    };
    let mut units = 0_u32;
    for bar in 0..BARS {
        // Any account will do, as long as both have it.
        let at = |column: &[f64]| column.get(bar).copied().unwrap_or(f64::NAN);
        let account = Account {
            side: if at(close) > at(open) {
                Side::Long
            } else {
                Side::Short
            },
            size: at(close),
            entry: at(open),
            ..Account::flat(at(high))
        };
        live.set_account(account);
        reloaded.set_account(account);
        // Out of fuel or not, it leaves nothing behind.
        if let Err(error) = live.run(&still_open, Pass::Tick) {
            check_error(source, &error, bar);
        }
        let on_tick: Vec<Span> = live.fired().map(|fired| fired.span).collect();
        units = units.saturating_add(live.units_spent());
        let result = live.run(&bars, Pass::Close);
        units = units.saturating_add(live.units_spent());
        assert_eq!(result, reloaded.run(&bars, Pass::Close), "the same result");
        assert_eq!(live.units_spent(), reloaded.units_spent(), "the same fuel");
        assert!(live.units_spent() <= UNITS_PER_RUN, "at most the budget");
        if let Err(error) = result {
            check_error(source, &error, bar);
            return;
        }
        check_same(&live, &reloaded, source);
        // What a reload fires, the live machine fired on the tick or now.
        let on_close: Vec<Span> = live.fired().map(|fired| fired.span).collect();
        for fired in reloaded.fired() {
            let is_known = on_tick.contains(&fired.span) || on_close.contains(&fired.span);
            assert!(is_known, "the live machine never fired {fired:?}");
        }
        if units > MOST_UNITS {
            return;
        }
    }
}

/// Checks that `live`, which also ran while the bar was open, holds, draws and fires what `reloaded` does.
fn check_same(live: &Machine, reloaded: &Machine, source: &str) {
    let held = |machine: &Machine| -> Vec<(String, String)> {
        machine
            .values(source)
            .map(|(name, value)| (name.to_owned(), written(value)))
            .collect()
    };
    assert_eq!(held(live), held(reloaded), "the same values");
    // `Debug` writes each number so that it reads back the same, and `na` as `NaN`.
    let drawn = |machine: &Machine| -> Vec<String> {
        machine.drawn().map(|draws| format!("{draws:?}")).collect()
    };
    assert_eq!(drawn(live), drawn(reloaded), "it draws the same");
    // The reloaded machine may fire more here, because the live one fired some on the tick. They're compared as
    // text, because `na` equals nothing.
    let fired = |machine: &Machine| -> Vec<String> {
        machine
            .fired()
            .map(|effect| format!("{effect:?}"))
            .collect()
    };
    let others = fired(reloaded);
    for effect in fired(live) {
        assert!(others.contains(&effect), "a reload fires {effect} too");
    }
    check_colors(live, source);
}

/// Checks that every colour `machine` made is in the program's table, and each that an output drew is one the
/// compiler said it can have (ADR 0027).
fn check_colors(machine: &Machine, source: &str) {
    assert_eq!(machine.missed_colors(), 0, "colours that aren't known");
    for (output, drawn) in machine.program().outputs().iter().zip(machine.drawn()) {
        let (Drawn::Plot { color, .. }
        | Drawn::Hline { color, .. }
        | Drawn::Marker { color, .. }
        | Drawn::Fill { color, .. }
        | Drawn::PaintCandles { color }
        | Drawn::PaintBackground { color, .. }
        | Drawn::Show { color, .. }) = drawn
        else {
            panic!("an output the target doesn't know");
        };
        assert!(
            color.is_none_or(|id| output.colors.contains(&id)),
            "{} drew a colour it can't have",
            output.span.text(source)
        );
    }
}

/// Checks that `error` says where it is.
fn check_error(source: &str, error: &RunError, bar: usize) {
    assert_eq!(error.bar, bar, "the bar it's on");
    assert!(!error.span.is_empty(), "it points at text");
    assert!(
        error.located(source).to_string().starts_with("Line "),
        "it has a place"
    );
}

/// `value` in a way that's the same only for the same value, `na` included.
fn written(value: Value<'_>) -> String {
    match value {
        Value::Number(number) => number.to_bits().to_string(),
        Value::Bool(holds) => holds.to_string(),
        Value::Side(side) => format!("{side:?}"),
        Value::Color(color) => format!("{color:?}"),
        Value::Text(text) => text.to_owned(),
        _ => panic!("a value the target doesn't know"),
    }
}
