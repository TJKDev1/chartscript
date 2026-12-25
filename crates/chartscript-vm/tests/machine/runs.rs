//! What scripts hold on each bar, worked out by hand (LANGUAGE.md §5, §6, §8 and §12; ADR 0014, "A
//! run").

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{
    Bars, Effect, Machine, Pass, Program, RunError, RunErrorKind, Settings, Side, UNITS_PER_RUN,
    Value, compile,
};

/// A script with `code` from line 3 on.
pub(crate) fn script(code: &str) -> String {
    format!("chartscript 1\nindicator \"t\"\n{code}\n")
}

fn program_of(source: &str) -> Program {
    program_with(source, &Settings::new())
}

/// The program of `source` with its inputs as `settings` has them.
pub(crate) fn program_with(source: &str, settings: &Settings) -> Program {
    let tree = parse(source).unwrap();
    let checked = check(&tree);
    let messages: Vec<String> = checked
        .errors()
        .iter()
        .map(|error| error.message(source).to_string())
        .collect();
    assert_eq!(messages, Vec::<String>::new(), "the checker takes {source}");
    match compile(&checked, settings) {
        Ok(program) => program,
        Err(error) => panic!("{}\n{source}", error.located(source)),
    }
}

/// A machine that runs `source`, with its inputs at their defaults.
pub(crate) fn machine_of(source: &str) -> Machine {
    Machine::new(program_with(source, &Settings::new()))
}

/// Runs `machine` on its next bar, which opens at 2 and has this close.
pub(crate) fn run(machine: &mut Machine, close: f64, pass: Pass) -> Result<(), RunError> {
    let rows = machine.closed_bars().strict_add(1);
    let bars = Bars {
        open: &vec![2.0; rows],
        close: &vec![close; rows],
        ..Bars::default()
    };
    machine.run(&bars, pass)
}

/// The messages that the last run of `machine` fired.
pub(crate) fn messages(machine: &Machine) -> Vec<&str> {
    let fired = machine.fired().map(|fired| match fired.effect {
        Effect::Alert { message } => message,
        Effect::Enter(_) | Effect::Exit { .. } | Effect::Cancel | _ => panic!("only alerts"),
    });
    fired.collect()
}

/// What the name `name` holds.
pub(crate) fn value_of<'a>(machine: &'a Machine, source: &'a str, name: &str) -> Value<'a> {
    let found = machine.values(source).find(|(known, _)| *known == name);
    found.unwrap().1
}

/// `value` as it's written in a script.
pub(crate) fn written(value: Value<'_>) -> String {
    match value {
        Value::Number(number) if number.is_nan() => String::from("na"),
        Value::Number(number) => number.to_string(),
        Value::Bool(holds) => holds.to_string(),
        Value::Side(side) => format!("{side:?}"),
        Value::Color(color) => {
            color.map_or_else(|| String::from("na"), |id| id.index().to_string())
        }
        Value::Text(text) => format!("{text:?}"),
        _ => panic!("a value the tests don't know"),
    }
}

/// Runs `code` once on each of the bars that close at `closes`, and says what each of `names` holds
/// after each, as in `1 2 na`.
pub(crate) fn check_bars(code: &str, closes: &[f64], names: &[(&str, &str)]) {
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

/// A script that keeps something in each way there is.
const KEEPS: &str = "\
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

/// What its names hold after each of nine runs: two ticks and the close, of each of three bars. On the
/// first bar, a `state` starts from this run's own first value.
const AFTER_EACH_RUN: [(&str, &str); 14] = [
    ("first", "50 51 1 1 1 1 1 1 1"),
    ("total", "50 51 1 61 62 3 73 74 7"),
    ("x", "50 51 1 60 61 2 70 71 4"),
    ("before", "na na na 1 1 1 2 2 2"),
    ("two", "0 0 0 0 0 0 1 1 1"),
    ("computed", "na na na 2 2 2 3 3 3"),
    ("done", "false false true false false true false false true"),
    (
        "was_done",
        "false false false true true true true true true",
    ),
    ("index", "0 0 0 1 1 1 2 2 2"),
    (
        "begun",
        "true true false false false false false false false",
    ),
    ("seen", "true true false true true false true true false"),
    ("up", "true true false true true false true true false"),
    // Only the ticks were above 45, so this stays false.
    (
        "was_up",
        "false false false false false false false false false",
    ),
    (
        "was_high",
        "false false false false false false false false false",
    ),
];

// LANGUAGE.md §12: a run on an open bar leaves nothing behind, whatever it assigned.
#[test]
fn a_tick_leaves_nothing_for_the_next_run() {
    let source = script(KEEPS);
    let mut machine = Machine::new(program_of(&source));
    let mut closes = Vec::new();
    let mut found = vec![Vec::new(); AFTER_EACH_RUN.len()];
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
            for (values, (name, _)) in found.iter_mut().zip(AFTER_EACH_RUN) {
                values.push(written(value_of(&machine, &source, name)));
            }
        }
    }
    for (values, (name, expected)) in found.iter().zip(AFTER_EACH_RUN) {
        assert_eq!(values.join(" "), expected, "`{name}`");
    }
}

/// Runs `machine` once with `pass` on the bars that close at `closes`.
fn run_on(machine: &mut Machine, closes: &[f64], pass: Pass) -> Result<(), RunError> {
    let bars = Bars {
        close: closes,
        ..Bars::default()
    };
    machine.run(&bars, pass)
}

// ADR 0014, "A run": a revise of history resets the memory and runs from the first bar.
#[test]
fn a_restarted_machine_runs_like_a_new_one() {
    let source = script(
        "\
state first = close
state total = 0
total = total[1] + close
let far = total[3]
let was = (close > 2)[1]
let slow = 0
for i in 0..close * 1_000 { slow += 1 }",
    );
    let program = program_of(&source);
    let state = |machine: &Machine| {
        let names = ["first", "total", "far", "was", "slow"];
        let values = names.map(|name| written(value_of(machine, &source, name)));
        (values, machine.closed_bars(), machine.units_spent())
    };
    let new = Machine::new(program.clone());
    // Bar 3 runs out of fuel, and stops the script.
    let closes = [1.0, 2.0, 3.0, 2_000.0];
    for (closed, what) in [(0, "a new one"), (3, "after three bars"), (4, "stopped")] {
        let mut machine = Machine::new(program.clone());
        for bar in 0..closed {
            let result = run_on(&mut machine, &closes, Pass::Close);
            assert_eq!(result.is_ok(), bar < 3, "bar {bar}");
        }
        machine.restart();
        assert_eq!(state(&machine), state(&new), "nothing is left, {what}");
        let mut fresh = new.clone();
        for pass in [Pass::Tick, Pass::Close, Pass::Tick, Pass::Close] {
            let revised = [5.0, 6.0];
            assert_eq!(run_on(&mut machine, &revised, pass), Ok(()), "{what}");
            assert_eq!(run_on(&mut fresh, &revised, pass), Ok(()), "a new one");
            assert_eq!(state(&machine), state(&fresh), "{what}");
        }
    }
}

/// Checks that `machine` refuses to run on the bars that close at `closes`, with `message`, and that
/// nothing changes.
fn check_refused(machine: &mut Machine, source: &str, closes: &[f64], message: &str) {
    let state = |of: &Machine| {
        let n = written(value_of(of, source, "n"));
        (n, of.closed_bars(), of.units_spent())
    };
    let before = state(machine);
    for pass in [Pass::Tick, Pass::Close] {
        let error = run_on(machine, closes, pass).unwrap_err();
        assert_eq!(error.kind, RunErrorKind::NoBar);
        assert_eq!(error.bar, before.1, "the bar it's for");
        assert!(error.span.is_empty() && error.calls.is_empty(), "no place");
        assert_eq!(error.located(source).to_string(), message);
        assert_eq!(state(machine), before, "after a {pass:?}");
    }
}

// A run for a bar that the host didn't give is the host's mistake: it changes nothing.
#[test]
fn a_run_for_a_bar_that_is_not_there_is_an_error() {
    let source = script("state n = 0\nn = n[1] + 1");
    let mut machine = Machine::new(program_of(&source));
    let on =
        |bar| format!("the script can't run on bar {bar}, because the bars given end before it");
    check_refused(&mut machine, &source, &[], &on(0));
    for _ in 0..2 {
        assert_eq!(run_on(&mut machine, &[1.0, 2.0], Pass::Close), Ok(()));
    }
    check_refused(&mut machine, &source, &[1.0, 2.0], &on(2));
    assert_eq!(run_on(&mut machine, &[1.0, 2.0, 3.0], Pass::Close), Ok(()));
    assert_eq!(written(value_of(&machine, &source, "n")), "3", "one bar on");
}

// ADR 0014, "Memory": a ring of the 5,000 bars that nothing bounds goes round, of a `state` too.
#[test]
fn a_ring_of_5_000_bars_goes_round() {
    let source = script(
        "\
let back = bar_index
if bar_index > 10 { back = 5_000 }
if bar_index == 5_009 { back = 5_001 }
let x = close * 2
state s = -1
s = close * 3
let a = x[back]
let b = s[back]
let c = (close + 1)[back]",
    );
    let mut machine = Machine::new(program_of(&source));
    let closes: Vec<f64> = (0..5_010).map(f64::from).collect();
    let mut found = Vec::new();
    for bar in 0..closes.len() {
        assert_eq!(run_on(&mut machine, &closes, Pass::Close), Ok(()));
        if [0, 10, 11, 4_999, 5_000, 5_001, 5_008, 5_009].contains(&bar) {
            let values = ["a", "b", "c"].map(|name| written(value_of(&machine, &source, name)));
            found.push(format!("{bar}: {}", values.join(" ")));
        }
    }
    assert_eq!(
        found,
        [
            "0: 0 0 1",
            "10: 0 0 1",
            "11: na -1 na",
            "4999: na -1 na",
            "5000: 0 0 1",
            "5001: 2 3 2",
            "5008: 16 24 9",
            // One bar further back than the ring goes.
            "5009: na na na",
        ]
    );
}

// BUILTINS.md §2 and §5: the number nearest the exact result, and `na` where there is none.
#[test]
fn exp_log_and_pow() {
    let code = "\
let a = exp(close)
let b = log(close)
let c = pow(close, 3)
let d = pow(close, 0.5)
let e = pow(close, 0)
let f = log(exp(1))
let g = pow(10, close * 200)";
    check_bars(
        code,
        &[1.0, 0.0, -2.0, f64::NAN, 4.0],
        &[
            (
                "a",
                "2.718281828459045 1 0.1353352832366127 na 54.598150033144236",
            ),
            ("b", "0 na na na 1.3862943611198906"),
            ("c", "1 0 -8 na 64"),
            ("d", "1 0 na na 2"),
            ("e", "1 1 1 na 1"),
            ("f", "1 1 1 1 1"),
            ("g", &format!("1{} 1 0 na na", "0".repeat(200))),
        ],
    );
}

// BUILTINS.md §5.
#[test]
fn maths_with_three_arguments() {
    check_bars(
        "let a = clamp(close, 2, 4)\nlet b = min(close, 3, 2.5)\nlet c = max(2, close, 3, 1)",
        &[1.0, 3.0, 5.0, f64::NAN],
        &[("a", "2 3 4 na"), ("b", "1 2.5 2.5 na"), ("c", "3 3 5 na")],
    );
}

/// A hash of numbers, in order (64-bit FNV-1a).
struct Digest(u64);

impl Digest {
    fn number(&mut self, bits: u64) {
        for byte in bits.to_le_bytes() {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
        }
    }
}

/// Scripts that use every kind of number: averages by hand, loops, rounding, and the indicators.
const OF_ALL_KINDS: [&str; 5] = [
    "\
state average = na
average = (average[1] ?? close) + ((close ?? 100) - (average[1] ?? close)) * 2 / 21
let gap = close - average
let far = average[bar_index / 3]",
    "\
fn deviation(src, length) {
    let whole = 0
    let squares = 0
    for i in 0..length {
        let x = src[i] ?? 100
        whole += x
        squares += x * x
    }
    return sqrt(max(squares / length - whole * whole / (length * length), 0))
}
let wide = deviation(close, 20)
let narrow = round(deviation(close / 3, 5), 3)
let ratio = narrow / wide mod 0.1",
    "\
state long_side = true
if close < close[1] { long_side = not long_side[1] }
let zero = -0 * (close ?? 1)
let least = min(close, close[1], hl2 ?? 1e300) * 1e10
let side = if long_side then long else short",
    "\
let fast = ema(close, 5)
let slow = sma(close, 20)
let strength = rsi(close, 14)
let range = atr(7)
let up = crossover(fast, slow)
let down = crossunder(fast, slow)",
    "\
let averages = rma(close, 5) + wma(close, 4) + vwma(close, 3) + hma(close, 9)
let hist = macd(close).hist
let swing = stoch(k: 3).d + cci() + mfi() + roc(close, 7)
let spread = stdev(close, 20) + tr() + donchian().mid
let bands = bbands(close, length: 9).upper - keltner(close).lower
let stop = supertrend(factor: 0.7, atr_length: 4).line
let trend = adx(length: 5, smoothing: 3).adx
let cloud = ichimoku(conversion: 3, base: 7, span_b: 12)
let ahead = cloud.span_a - cloud.span_b
let candle = heikin_ashi()
let body = candle.close - candle.open
let ends = highest(close, 9) - lowest(close, 4) + sum(close, 6) + change(close)
let line = linreg(close, 11, offset: 2)
let since = bars_since(cross(close, line))
let rises = rising(close, 2)
let falls = falling(close, 3)
let top = pivot_high(high)
let bottom = pivot_low(low, left: 2, right: 1)",
];

// ADR 0013: every platform gives the same bits. The tests run on this machine and on WASM, and each
// checks its own against this hash.
#[test]
fn the_bits_of_the_values_are_the_same_everywhere() {
    let mut digest = Digest(0xCBF2_9CE4_8422_2325);
    let closes: Vec<f64> = (0..200)
        .map(|bar| {
            if bar % 17 == 5 {
                f64::NAN
            } else {
                100.0 + f64::from(bar * 7919 % 101) / 7.0
            }
        })
        .collect();
    let high: Vec<f64> = closes.iter().map(|close| close + 1.7).collect();
    let low: Vec<f64> = closes.iter().map(|close| close - 0.9).collect();
    let bars = Bars {
        open: &low,
        high: &high,
        low: &low,
        close: &closes,
        volume: &high,
        time: &[],
    };
    for code in OF_ALL_KINDS {
        let source = script(code);
        let mut machine = Machine::new(program_of(&source));
        for _ in 0..closes.len() {
            assert_eq!(machine.run(&bars, Pass::Close), Ok(()), "{code}");
            for (_, value) in machine.values(&source) {
                digest.number(match value {
                    Value::Number(number) => number.to_bits(),
                    Value::Bool(holds) => u64::from(holds),
                    Value::Side(Side::Flat) => 0,
                    Value::Side(Side::Long) => 1,
                    Value::Side(Side::Short) => 2,
                    Value::Side(_) | _ => panic!("a value the tests don't know"),
                });
            }
        }
    }
    assert_eq!(format!("{:016x}", digest.0), "4fa43971ebc2e9ad");
}

// BUILTINS.md §4: what a script reads of the bars, now and earlier. The digits of `a` are the volume,
// close, low, high and open.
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
    assert_eq!(run_on(&mut machine, &[1.0], Pass::Close), Ok(()));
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
        found.push(["a", "b", "c"].map(|name| written(value_of(&machine, &source, name))));
    }
    assert_eq!(
        found,
        [
            ["Long", "Long", "Flat"],
            ["Long", "Short", "Long"],
            ["Long", "Short", "Short"]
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
    assert_eq!(run_on(&mut machine, &[1.0], Pass::Close), Ok(()));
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
        assert_eq!(machine.units_spent(), UNITS_PER_RUN, "of the last that ran");
    }
}

// The fuzz target `vm` starts from these too, because most of the docs' scripts use what the VM can't
// run yet. This checks that they still run.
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
        include_str!("../../../../fuzz/seeds/vm/indicators.cs"),
        include_str!("../../../../fuzz/seeds/vm/list_values.cs"),
        include_str!("../../../../fuzz/seeds/vm/lists.cs"),
        include_str!("../../../../fuzz/seeds/vm/loops.cs"),
        include_str!("../../../../fuzz/seeds/vm/orders.cs"),
        include_str!("../../../../fuzz/seeds/vm/outputs.cs"),
        include_str!("../../../../fuzz/seeds/vm/records.cs"),
        include_str!("../../../../fuzz/seeds/vm/state.cs"),
        include_str!("../../../../fuzz/seeds/vm/texts.cs"),
        include_str!("../../../../fuzz/seeds/vm/unfilled.cs"),
        include_str!("../../../../fuzz/seeds/vm/values.cs"),
        include_str!("../../../../fuzz/seeds/vm/whens.cs"),
    ] {
        let mut machine = Machine::new(program_of(source));
        for bar in 0..closes.len() {
            assert_eq!(machine.run(&bars, Pass::Close), Ok(()), "{bar} of {source}");
        }
    }
}
