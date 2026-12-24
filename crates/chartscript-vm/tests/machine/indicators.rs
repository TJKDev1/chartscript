//! The built-ins that a kernel of the engine works out: what they give in a script, worked out by hand. The
//! engine tests the maths, so this is about the call: its arguments, ticks, `na`, and a kernel of its own
//! for each copy (BUILTINS.md §6 to §10; ADR 0012; ADR 0014, "Memory").

extern crate alloc;

use alloc::collections::BTreeSet;

use chartscript_check::builtins::{BUILTINS, DocFile, Role};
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
    let bars = Bars {
        close: closes,
        ..Bars::default()
    };
    on_whole_bars(code, &bars)
}

/// What each name of `code` holds after each of `bars`, joined by spaces.
fn on_whole_bars(code: &str, bars: &Bars<'_>) -> Vec<String> {
    let source = script(code);
    let mut machine = Machine::new(program_with(&source, &Settings::new()));
    let mut lines: Vec<Vec<String>> = Vec::new();
    for _ in bars.close {
        machine.run(bars, Pass::Close).unwrap();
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

/// Four bars. Their `hlc3` is 9, 11, 11 and 8.667.
const FOUR_BARS: Bars<'static> = Bars {
    time: &[],
    open: &[8.0, 9.0, 12.0, 10.0],
    high: &[10.0, 12.0, 13.0, 11.0],
    low: &[8.0, 9.0, 10.0, 7.0],
    close: &[9.0, 12.0, 10.0, 8.0],
    volume: &[100.0, 200.0, 100.0, 300.0],
};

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

// BUILTINS.md §6.
#[test]
fn weighted_averages() {
    let code = "let a = rma(close, 3)\nlet b = wma(close, 3)";
    assert_eq!(
        on_bars(code, &[1.0, 2.0, 6.0, 10.0]),
        [
            // The mean of the first three, then a third of the way to 10.
            "na na 3 5.333",
            // (1 + 2 × 2 + 3 × 6) / 6, then (2 + 2 × 6 + 3 × 10) / 6.
            "na na 3.833 7.333",
        ]
    );
    // Along a straight line Hull's average has no lag, so it's the close. The averages over 4 bars
    // start on bar 3, and the one over 2 of their results a bar later.
    let hull = on_bars("let h = hma(close, 4)", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    assert_eq!(hull, ["na na na na 5 6"]);
    // (9 × 100 + 12 × 200) / 300, (12 × 200 + 10 × 100) / 300 and (10 × 100 + 8 × 300) / 400.
    let by_volume = on_whole_bars("let v = vwma(close, 2)", &FOUR_BARS);
    assert_eq!(by_volume, ["na 11 11.333 8.5"]);
}

// BUILTINS.md §7.
#[test]
fn stoch() {
    let code = "\
let fast = stoch(length: 2, d: 2)
let k = fast.k
let d = fast.d
let slow = stoch(length: 2, k: 2, d: 1).k";
    assert_eq!(
        on_whole_bars(code, &FOUR_BARS),
        [
            // 12 between 8 and 12, 10 between 9 and 13, and 8 between 7 and 13. `d` is the mean of two of those.
            // `slow` has the averaging in `k` instead, so it's the same.
            "na 100 25 16.667",
            "na na 62.5 20.833",
            "na na 62.5 20.833",
        ]
    );
}

// BUILTINS.md §7.
#[test]
fn other_oscillators() {
    let code = "let c = cci(src: close, length: 3)\nlet r = roc(close, 1)";
    assert_eq!(
        on_bars(code, &[1.0, 2.0, 6.0, 10.0, 2.0]),
        [
            // 6 is 3 above the mean, and the three are 2 from it on average: 3 / (0.015 × 2). The others are 4
            // from a mean of 6, and 8 / 3 on average.
            "na na 100 100 -100",
            "na 100 200 66.667 -80",
        ]
    );
    // The rising flow is 11 × 200 on bar 1 and the falling flow 8.667 × 300 on bar 3. Bar 2 has the same `hlc3`,
    // so it counts as neither. Over 3 bars that's 100 × 2200 / (2200 + 2600).
    let of_bars = "let m = mfi(3)\nlet n = mfi(length: 2)\nlet c = cci(length: 2)";
    assert_eq!(
        on_whole_bars(of_bars, &FOUR_BARS),
        [
            "na na na 45.833",
            "na na 100 0",
            // The source is `hlc3` unless the script gives one. Two equal values are no distance apart. Of two
            // others, the last is as far from their mean as the mean distance, so it's 1 / 0.015 either way.
            "na 66.667 na -66.667",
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

// BUILTINS.md §8.
#[test]
fn ranges_and_bands() {
    let code = "\
let t = tr()
let s = stdev(close, 2)
let bands = donchian(2)
let upper = bands.upper
let mid = bands.mid
let lower = bands.lower";
    assert_eq!(
        on_whole_bars(code, &FOUR_BARS),
        [
            "2 3 3 4",
            // Half the distance between the two closes.
            "na 1.5 1 1",
            "na 12 13 13",
            "na 10 11 10",
            "na 8 9 7",
        ]
    );
}

// BUILTINS.md §8. An input can say how far away the bands are.
#[test]
fn bands_a_multiple_away() {
    let code = "\
input far = 2 \"Far\"
let b = bbands(close, length: 2, mult: far)
let upper = b.upper
let mid = b.mid
let lower = b.lower
let near = bbands(close, length: 2, mult: far / 4).upper
let k = keltner(close, length: 3, atr_length: 2)
let top = k.upper
let middle = k.mid
let bottom = k.lower";
    assert_eq!(
        on_whole_bars(code, &FOUR_BARS),
        [
            // The deviation is half the distance between the two closes: 1.5, 1 and 1.
            "na 13.5 13 11",
            "na 10.5 11 9",
            "na 7.5 9 7",
            "na 11.25 11.5 9.5",
            // The `ema` over 3, and twice the `atr` over 2, which is 2.5, 2.75 and 3.375.
            "na 15.5 15.75 15.875",
            "9 10.5 10.25 9.125",
            "na 5.5 4.75 2.375",
        ]
    );
}

// BUILTINS.md §8.
#[test]
fn supertrend() {
    let closes = [10.0, 10.0, 14.0, 15.0, 9.0];
    let bars = Bars {
        high: &closes.map(|close| close + 1.0),
        low: &closes.map(|close| close - 1.0),
        close: &closes,
        ..Bars::default()
    };
    let code = "let s = supertrend(factor: 1, atr_length: 1)\nlet line = s.line\nlet side = s.side\n\
                let before = s[1].side\nlet later = supertrend(factor: 1, atr_length: 2).side";
    assert_eq!(
        on_whole_bars(code, &bars),
        [
            // The ranges are 2, 2, 5, 2 and 7. The upper band stays at 12 until the close is above it, the lower
            // one is 14 − 5 and then 15 − 2, and the last close falls below that, so the line is the
            // upper band, 9 + 7.
            "12 12 9 13 16",
            "Short Short Long Long Short",
            "Flat Short Short Long Long",
            // The second bar has the first `atr` over 2.
            "Flat Short Long Long Short",
        ]
    );
    // The same fields read straight from the call: one is a number and the other isn't.
    let from_calls = "\
let line = supertrend(factor: 1, atr_length: 1).line
let side = supertrend(factor: 1, atr_length: 1).side
let last_line = supertrend(factor: 1, atr_length: 1).line[1]
let last_side = supertrend(factor: 1, atr_length: 1).side[1]";
    assert_eq!(
        on_whole_bars(from_calls, &bars),
        [
            "12 12 9 13 16",
            "Short Short Long Long Short",
            "na 12 12 9 13",
            "Flat Short Short Long Long",
        ]
    );
}

// ADR 0014, "Values": the fields of a record are values side by side, and a kernel sets only its own.
#[test]
fn a_kernel_leaves_the_values_beside_it() {
    let code = "\
let made = record(flag: true, avg: sma(close, 2))
let flag = made.flag
let avg = made.avg";
    assert_eq!(on_bars(code, &[1.0, 3.0]), ["true true", "na 2"]);
}

// BUILTINS.md §8.
#[test]
fn adx() {
    let code = "\
let a = adx(length: 2, smoothing: 1)
let line = a.adx
let plus = a.plus
let minus = a.minus";
    // +DM is 2, 1 and 0 from bar 1 on, and −DM 0, 0 and 3. Their averages over 2 are 1.5 and 0.75, and 0 and
    // 1.5. The `atr` is 2.75 and 3.375 on those bars. So `plus` is 100 × 1.5 / 2.75 and then 100 × 0.75 / 3.375,
    // and `minus` 0 and then 100 × 1.5 / 3.375. `adx` is 100 × (44.444 − 22.222) / (44.444 + 22.222) on the last
    // bar.
    assert_eq!(
        on_whole_bars(code, &FOUR_BARS),
        ["na na 100 33.333", "na na 54.545 22.222", "na na 0 44.444"]
    );
    // The bar without a close is skipped. The last one is 15 − 10 above the first, and its range is 15 − 9.
    let gap = Bars {
        high: &[10.0, 12.0, 15.0],
        low: &[8.0, 9.0, 14.0],
        close: &[9.0, NONE, 15.0],
        ..Bars::default()
    };
    let after_gap = on_whole_bars("let p = adx(length: 1, smoothing: 1).plus", &gap);
    assert_eq!(after_gap, ["na na 83.333"]);
}

// BUILTINS.md §8.
#[test]
fn ichimoku() {
    let code = "\
let i = ichimoku(conversion: 1, base: 2, span_b: 3)
let conversion = i.conversion
let base = i.base
let span_a = i.span_a
let span_b = i.span_b
let lagging = i.lagging";
    assert_eq!(
        on_whole_bars(code, &FOUR_BARS),
        [
            // The middle of the bar.
            "9 10.5 11.5 9",
            // The middle of the last two bars: (12 + 8) / 2, (13 + 9) / 2 and (13 + 7) / 2.
            "na 10 11 10",
            // Halfway between those two.
            "na 10.25 11.25 9.5",
            // The middle of the last three: (13 + 8) / 2 and (13 + 7) / 2.
            "na na 10.5 10",
            // The close.
            "9 12 10 8",
        ]
    );
}

// BUILTINS.md §4.
#[test]
fn heikin_ashi() {
    let code = "\
let ha = heikin_ashi()
let a = ha.open
let b = ha.high
let c = ha.low
let d = ha.close";
    assert_eq!(
        on_whole_bars(code, &FOUR_BARS),
        [
            // Halfway between the bar's own open and close, then halfway between those of the last candle.
            "8.5 8.625 9.563 10.406",
            "10 12 13 11",
            "8 8.625 9.563 7",
            // The mean of the bar's four prices.
            "8.75 10.5 11.25 9",
        ]
    );
}

// BUILTINS.md §9.
#[test]
fn windows() {
    let code = "\
let top = highest(close, 2)
let bottom = lowest(close, 2)
let total = sum(close, 2)
let by_one = change(close)
let by_two = change(close, 2)
let line_now = linreg(close, 3)
let line_before = linreg(close, 3, offset: 1)
let since = bars_since(close > 4)";
    assert_eq!(
        on_bars(code, &[1.0, 5.0, 2.0, 2.0]),
        [
            "na 5 5 2",
            "na 1 2 2",
            "na 6 7 4",
            "na 4 -3 0",
            "na na 1 -3",
            // The line has its mean, 2.667 and 3, on the middle bar, and rises 0.5 a bar and then falls 1.5.
            "na na 3.167 1.5",
            "na na 2.667 3",
            "na 0 1 2",
        ]
    );
}

// BUILTINS.md §9: `src` on a bar where the condition held, this one included.
#[test]
fn value_when() {
    let code = "\
let last = value_when(close > 4, close)
let before = value_when(close > 4, close, occurrence: 1)
let third = value_when(close > 4, bar_index, 2)
let late = value_when(close > 4, close)[1]
let next = value_when(close[1] > 4, close)";
    assert_eq!(
        on_bars(code, &[1.0, 5.0, 2.0, 7.0, 6.0, 3.0]),
        [
            "na 5 5 7 6 6",
            "na na na 5 7 7",
            // `third`: the condition held on bars 1, 3 and 4.
            "na na na na 1 1",
            // `late`: `last`, one bar later.
            "na na 5 5 7 6",
            // `next`: the close on the bar after each close above 4.
            "na na 2 2 6 3",
        ]
    );
}

// BUILTINS.md §9: an `na` is kept like any other value, so it stays until the condition holds again.
#[test]
fn value_when_keeps_na() {
    let code = "\
let last = value_when(close > 4, if close > 6 then na else close)
let before = value_when(close > 4, if close > 6 then na else close, occurrence: 1)";
    assert_eq!(
        on_bars(code, &[5.0, 7.0, 3.0, 6.0, 2.0]),
        ["5 na na 6 6", "na 5 5 na na"]
    );
}

// BUILTINS.md §9: `src` can be of any type with a history, and gives that type's empty value until there are
// enough.
#[test]
fn value_when_keeps_a_value_of_any_type() {
    let code = "\
let moment = value_when(close > 4, record(price: close, up: close > 5, side: if close > 5 then long else short))
let price = moment.price
let up = moment.up
let side = moment.side
let holds = value_when(close > 4, close > 5, occurrence: 1)
let earlier = moment[1].side";
    assert_eq!(
        on_bars(code, &[1.0, 5.0, 2.0, 7.0, 6.0]),
        [
            "na 5 5 7 6",
            "false false false true true",
            "Flat Short Short Long Long",
            "false false false false true",
            "Flat Flat Short Short Long",
        ]
    );
}

// LANGUAGE.md §9: each call of a function, and each pass of a loop, keeps its own.
#[test]
fn each_copy_of_value_when_keeps_its_own() {
    let code = "\
fn last(x, from) = value_when(x > from, x)
let a = last(close, 2)
let b = last(close, 4)
let c = 0
for i in 0..2 { c += value_when(close > 4 * i, close) ?? 0 }";
    assert_eq!(
        on_bars(code, &[1.0, 3.0, 5.0, 4.0, 6.0]),
        [
            "na 3 5 4 6",
            "na na 5 5 6",
            // The last close above 0, and the last above 4.
            "1 3 10 9 12",
        ]
    );
}

// BUILTINS.md §10: equal values are neither rising nor a pivot.
#[test]
fn rising_and_pivots() {
    let code = "let up = rising(close, 2)\nlet down = falling(10 - close, 2)\nlet other = falling(close, 2)";
    let up = "false false true false true";
    assert_eq!(
        on_bars(code, &[1.0, 2.0, 3.0, 3.0, 5.0]),
        [up, up, "false false false false false"]
    );
    let pivots = "\
let a = pivot_high(close, left: 1, right: 1)
let b = pivot_low(10 - close, left: 1, right: 1)
let c = pivot_high(close, left: 2, right: 1)
let d = pivot_high(close, left: 1, right: 2)
let e = pivot_low(close, left: 1, right: 1)";
    assert_eq!(
        on_bars(pivots, &[1.0, 3.0, 2.0, 2.0, 4.0, 1.0]),
        [
            // The bars of 3 and 4, each confirmed one bar later.
            "false false true false false true",
            "false false true false false true",
            // 3 has one bar before it, and 4 one after it.
            "false false false false false true",
            "false false false true false false",
            "false false false false false false",
        ]
    );
}

// BUILTINS.md §8: `atr` reads the bar itself.
#[test]
fn atr_reads_the_bar() {
    let source = script("let a = atr(2)\nlet t = tr()");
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
    assert_eq!(
        of_closes(&[9.0, 10.0, 15.0]),
        ["na", "2", "2.5", "3", "3.75", "5"]
    );
    // After a bar without a close the range is `15 − 14`.
    assert_eq!(
        of_closes(&[9.0, NONE, 15.0]),
        ["na", "2", "2.5", "3", "1.75", "1"]
    );
}

// BUILTINS.md §10: `false`, and never `na`, when a value is `na`.
#[test]
fn crosses() {
    let code = "let over = crossover(close, 3)\nlet under = crossunder(close, 3)\n\
                let other = crossover(3, close)\nlet either = cross(close, 3)";
    // Bar 1 is at 3, not below it. Bar 5 comes after an `na`, so it has nothing to cross from.
    assert_eq!(
        on_bars(code, &[4.0, 3.0, 4.0, 2.0, NONE, 4.0]),
        [
            "false false true false false false",
            "false false false true false false",
            "false false false true false false",
            "false false true true false false",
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

/// A call of each stateful built-in but `MISSING`, with every field of what it gives.
const CALLS: [(&str, &[&str]); 36] = [
    ("heikin_ashi()", &["open", "high", "low", "close"]),
    ("sma(close, 2)", &[]),
    ("ema(close, 3)", &[]),
    ("rma(close, 2)", &[]),
    ("wma(close, 2)", &[]),
    ("vwma(close, 2)", &[]),
    ("hma(close, 2)", &[]),
    ("rsi(close, 2)", &[]),
    ("stoch(length: 2, d: 2)", &["k", "d"]),
    (
        "macd(close, fast: 1, slow: 3, signal: 2)",
        &["macd", "signal", "hist"],
    ),
    ("cci(length: 3)", &[]),
    ("mfi(length: 2)", &[]),
    ("roc(close, 1)", &[]),
    ("atr(2)", &[]),
    ("stdev(close, 2)", &[]),
    ("bbands(close, length: 2)", &["upper", "mid", "lower"]),
    (
        "keltner(close, length: 2, atr_length: 2)",
        &["upper", "mid", "lower"],
    ),
    ("donchian(length: 2)", &["upper", "mid", "lower"]),
    ("adx(length: 2, smoothing: 2)", &["adx", "plus", "minus"]),
    ("supertrend(factor: 0.5, atr_length: 2)", &["line", "side"]),
    (
        "ichimoku(conversion: 1, base: 2, span_b: 3)",
        &["conversion", "base", "span_a", "span_b", "lagging"],
    ),
    ("highest(close, 2)", &[]),
    ("lowest(close, 2)", &[]),
    ("sum(close, 2)", &[]),
    ("change(close)", &[]),
    ("linreg(close, 3)", &[]),
    ("bars_since(close > 5)", &[]),
    ("value_when(close > 4, open)", &[]),
    (
        "value_when(close > 4, record(price: high, up: close > 5), occurrence: 1)",
        &["price", "up"],
    ),
    ("crossover(close, 5)", &[]),
    ("crossunder(close, 5)", &[]),
    ("cross(close, 5)", &[]),
    ("rising(close, 1)", &[]),
    ("falling(close, 1)", &[]),
    ("pivot_high(close, left: 1, right: 1)", &[]),
    ("pivot_low(close, left: 1, right: 1)", &[]),
];

/// The stateful built-in that the VM doesn't have yet.
const MISSING: &str = "vwap";

/// A script that holds each value `call` gives.
fn script_of(call: &str, fields: &[&str]) -> String {
    if fields.is_empty() {
        return script(&format!("let x = {call}"));
    }
    let names = fields
        .iter()
        .map(|field| format!("\nlet {field}_now = whole.{field}"));
    script(&format!("let whole = {call}{}", names.collect::<String>()))
}

#[test]
fn every_stateful_built_in_is_called() {
    let called: Vec<&str> = CALLS
        .iter()
        .map(|(call, _)| call.split('(').next().unwrap())
        .chain([MISSING])
        .collect();
    for builtin in BUILTINS {
        if builtin.role == Role::Stateful && builtin.doc.file == DocFile::Builtins {
            assert!(called.contains(&builtin.name), "`{}`", builtin.name);
        }
    }
}

/// Bars whose five prices all differ, and go up and down.
struct Moving([[f64; 6]; 5]);

impl Moving {
    const fn new() -> Self {
        Self([
            [5.0, 4.5, 7.0, 4.0, 9.5, 3.5],
            [6.0, 7.0, 7.5, 9.5, 10.0, 8.5],
            [3.0, 4.0, 4.5, 3.5, 2.5, 3.0],
            [4.0, 6.0, 5.0, 9.0, 3.0, 8.0],
            [100.0, 300.0, 200.0, 500.0, 250.0, 400.0],
        ])
    }

    /// These bars as on a tick of the bar `row`, with every price of that bar this far off.
    fn while_open(&self, row: usize, off: f64) -> Self {
        Self(self.0.map(|mut column| {
            column[row] += off;
            column
        }))
    }

    const fn bars(&self) -> Bars<'_> {
        let Self([open, high, low, close, volume]) = self;
        Bars {
            time: &[],
            open,
            high,
            low,
            close,
            volume,
        }
    }
}

// ADR 0014, "Memory": a tick peeks, and only the close pushes. So ticks change nothing for the runs after them.
#[test]
fn a_tick_keeps_nothing() {
    let closed = Moving::new();
    for (call, fields) in CALLS {
        let source = script_of(call, fields);
        let program = program_with(&source, &Settings::new());
        let mut live = Machine::new(program.clone());
        let mut reloaded = Machine::new(program);
        let mut seen = Vec::new();
        for bar in 0..6 {
            let mut ticks = Vec::new();
            for off in [100.0, NONE, -3.0, 0.0] {
                let open = closed.while_open(bar, off);
                live.run(&open.bars(), Pass::Tick).unwrap();
                ticks.push(values(&live, &source));
            }
            live.run(&closed.bars(), Pass::Close).unwrap();
            reloaded.run(&closed.bars(), Pass::Close).unwrap();
            let right = values(&reloaded, &source);
            assert_eq!(values(&live, &source), right, "{call} on bar {bar}");
            assert_eq!(
                ticks[3], right,
                "{call} on a tick at the close of bar {bar}"
            );
            seen.push(ticks);
        }
        // Without values, or on bars that don't move them, the above would say nothing.
        let last = &seen[5];
        for (place, value) in last[3].iter().enumerate() {
            assert_ne!(value, "na", "{call} never has a value");
            let of_name = seen.iter().flatten().map(|tick| &tick[place]);
            let different: BTreeSet<&String> = of_name.filter(|found| *found != "na").collect();
            assert!(different.len() > 1, "{call} is always {value}");
        }
    }
}

// ADR 0014, "Memory": after a restart every kernel is new.
#[test]
fn a_restart_forgets_every_kernel() {
    let bars = Moving::new();
    for (call, fields) in CALLS {
        let source = script_of(call, fields);
        let mut machine = Machine::new(program_with(&source, &Settings::new()));
        let mut run_all = || -> Vec<Vec<String>> {
            let runs = (0..6).map(|_| {
                machine.run(&bars.bars(), Pass::Close).unwrap();
                values(&machine, &source)
            });
            let found = runs.collect();
            machine.restart();
            found
        };
        let first = run_all();
        assert_eq!(run_all(), first, "{call}");
    }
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
        ("tr()", 1),
        // The comparison costs 1. A record of 8 values costs 9 to make, and 1 for each copy: the call's, and
        // that of the `let`.
        ("value_when(close > 3, close)", 4),
        ("value_when(close > 3, close, occurrence: 9)", 5),
        (
            "value_when(true, record(a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: 7, h: 8))",
            14,
        ),
        ("heikin_ashi()", 1),
        ("bbands(close, length: 20, mult: 2)", 24),
        ("keltner(close, length: 20, mult: 2, atr_length: 10)", 5),
        ("supertrend(factor: 3, atr_length: 10)", 3),
        ("linreg(close, 50, offset: 3)", 54),
        ("pivot_high(close, left: 5, right: 7)", 16),
        ("stoch(length: 5, k: 2, d: 3)", 14),
        (
            "ichimoku(conversion: 9, base: 26, span_b: 52, shift: 26)",
            92,
        ),
    ] {
        assert_eq!(units(&format!("let a = {call}")), expected + 2, "{call}");
    }
}
