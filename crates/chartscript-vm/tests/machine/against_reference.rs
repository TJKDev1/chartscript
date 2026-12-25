//! Generated scripts give the same values and use the same fuel in the VM and in an evaluator that
//! works straight from the syntax tree.

use core::cmp::Ordering;

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{
    Account, Amount, Bars, Color, ColorId, Dash, Drawn, Effect, Machine, OutputKind, Paint, Pass,
    Program, RunError, RunErrorKind, Settings, Shown, Side, UNITS_PER_RUN, Value, WrittenColor,
    compile,
};

use crate::generator::Writer;
use crate::reference::{self, Outcome, Reference, Stop, Unit};

/// The most units a run may use to be compared, unless it uses all it has. The evaluator is slow, and a
/// loop that uses more does the same thing again and again.
const MOST_UNITS: u32 = 10_000;

/// How many runs that use up their fuel each test compares. The evaluator takes long to get there.
const MOST_STOPPED: u32 = 4;

/// The bars each script runs on.
const BARS: u32 = 12;

/// The prices of the bars.
struct Prices {
    open: Vec<f64>,
    high: Vec<f64>,
    low: Vec<f64>,
    close: Vec<f64>,
    volume: Vec<f64>,
}

impl Prices {
    /// Bars that go up and down, with a gap.
    fn new() -> Self {
        let close: Vec<f64> = (0..BARS)
            .map(|bar| {
                if bar == 5 {
                    return f64::NAN;
                }
                f64::from(bar.strict_mul(7).strict_rem(11)) - 3.25
            })
            .collect();
        Self {
            open: close.iter().map(|price| 1.0 - price).collect(),
            volume: (0..BARS)
                .map(|bar| f64::from(bar.strict_mul(5).strict_rem(7)) * 10.0)
                .collect(),
            high: close.iter().map(|price| price + 1.5).collect(),
            low: close.iter().map(|price| price - 2.0).collect(),
            close,
        }
    }

    /// The same bars, with other prices on the bar `row`, as on its tick `tick` while it was open.
    fn while_open(&self, row: usize, tick: u32) -> Self {
        let other = |column: &[f64], price: f64| {
            let mut changed = column.to_vec();
            changed[row] = price;
            changed
        };
        let price = f64::from(u32::try_from(row).unwrap()) + f64::from(tick) * 4.25;
        Self {
            open: other(&self.open, price / 4.0),
            volume: other(&self.volume, price * 3.0),
            high: other(&self.high, 9.0 - price),
            low: other(&self.low, if tick == 0 { f64::NAN } else { -price }),
            close: other(&self.close, price / 2.0),
        }
    }

    fn bars(&self) -> Bars<'_> {
        Bars {
            time: &[],
            open: &self.open,
            high: &self.high,
            low: &self.low,
            close: &self.close,
            volume: &self.volume,
        }
    }
}

/// The colour `id` of `program`, as the evaluator has it.
fn color_of(program: &Program, id: ColorId) -> reference::Color {
    let index = usize::try_from(id.index()).unwrap();
    match program.colors()[index] {
        Color::Written(WrittenColor { paint, opacity }) => {
            let name = match paint {
                Paint::Role(role) => format!("{role:?}").to_lowercase(),
                Paint::Rgb([red, green, blue]) => format!("#{red:02x}{green:02x}{blue:02x}"),
                _ => panic!("a paint the tests don't know"),
            };
            reference::Color::Written(name, opacity)
        }
        Color::Mix {
            a,
            b,
            share,
            opacity,
        } => {
            let [first, second] = [a, b].map(|part| Box::new(color_of(program, part)));
            reference::Color::Mix(first, second, share, opacity)
        }
        _ => panic!("a colour the tests don't know"),
    }
}

/// What `drawn` draws, as the evaluator has it.
fn values_of(program: &Program, drawn: Drawn<'_>) -> Vec<reference::Value> {
    use reference::Value::{Bool, Name, Num};
    let color =
        |id: Option<ColorId>| reference::Value::Color(id.map(|found| color_of(program, found)));
    // No name of the generator has two words.
    let dash = |found: Dash| Name(format!("{found:?}").to_lowercase());
    match drawn {
        Drawn::Plot {
            value,
            color: tint,
            width,
            kind,
            dash: line,
        } => {
            let shown = Name(format!("{kind:?}").to_lowercase());
            vec![Num(value), color(tint), Num(width), shown, dash(line)]
        }
        Drawn::Hline {
            color: tint,
            dash: line,
        } => vec![color(tint), dash(line)],
        Drawn::Marker {
            shown,
            at,
            color: tint,
            shape,
            place,
            ..
        } => vec![
            Bool(shown),
            Name(format!("{shape:?}").to_lowercase()),
            Name(format!("{place:?}").to_lowercase()),
            Num(at),
            color(tint),
        ],
        Drawn::Fill {
            a,
            b,
            color: tint,
            opacity,
        } => vec![Num(a), Num(b), color(tint), Num(opacity)],
        Drawn::PaintCandles { color: tint } => vec![color(tint)],
        Drawn::PaintBackground {
            color: tint,
            opacity,
        } => vec![color(tint), Num(opacity)],
        Drawn::Show {
            value, color: tint, ..
        } => {
            let shown = match value {
                Shown::Number(number) => Num(number),
                Shown::Bool(holds) => Bool(holds),
                Shown::Text(_) | _ => panic!("the generator shows no text"),
            };
            vec![shown, color(tint)]
        }
        _ => panic!("an output the tests don't know"),
    }
}

/// What `effect` is, as the evaluator has it.
fn fired_of(effect: &Effect<'_>) -> reference::Fired {
    use reference::Value::{Num, Side};
    let amount = |given: Amount| {
        let (number, unit) = match given {
            Amount::Number(number) => (number, Unit::None),
            Amount::Fraction(number) => (number, Unit::Percent),
            Amount::Risk(number) => (number, Unit::Risk),
            _ => panic!("an amount the tests don't know"),
        };
        // `na` has no unit.
        let known = if number.is_nan() { Unit::None } else { unit };
        (Num(number), known)
    };
    let or_na = |given: Option<Amount>| given.map_or((Num(f64::NAN), Unit::None), amount);
    let price = |given: Option<f64>| (Num(given.unwrap_or(f64::NAN)), Unit::None);
    match *effect {
        Effect::Alert { message } => (format!("alert {message}"), vec![]),
        Effect::Enter(entry) => {
            let values = vec![
                (Side(entry.side), Unit::None),
                amount(entry.size),
                or_na(entry.stop),
                or_na(entry.take),
                price(entry.stop_price),
                price(entry.take_price),
                or_na(entry.trail),
                price(entry.limit),
            ];
            (String::from("enter"), values)
        }
        Effect::Exit { side, size } => {
            let name = format!("exit {side:?}").to_lowercase();
            (name, vec![amount(size)])
        }
        Effect::Cancel => (String::from("cancel"), vec![]),
        _ => panic!("an effect the tests don't know"),
    }
}

/// The account of a strategy at its run number `run`, which changes from one to the next.
fn account_at(run: u32) -> Account {
    let number = f64::from(run);
    Account {
        side: [Side::Long, Side::Flat, Side::Short][usize::try_from(run.strict_rem(3)).unwrap()],
        size: number * 1.5,
        entry: if run.strict_rem(4) == 0 {
            f64::NAN
        } else {
            number
        },
        pnl: 3.0 - number,
        equity: 1_000.0 + number,
    }
}

/// Whether both are `na`, or the same value.
fn same_drawn(found: &reference::Value, expected: &reference::Value) -> bool {
    use reference::Value::{Bool, Color as Tint, Name, Num, Side};
    match (found, expected) {
        (Num(a), Num(b)) => (a.is_nan() && b.is_nan()) || a.partial_cmp(b) == Some(Ordering::Equal),
        (Bool(a), Bool(b)) => a == b,
        (Side(a), Side(b)) => a == b,
        (Tint(a), Tint(b)) => a == b,
        (Name(a), Name(b)) => a == b,
        _ => false,
    }
}

/// Checks what `machine` drew, and that each colour is one its output can have (ADR 0027).
fn check_drawn(machine: &Machine, expected: &[reference::Drawn], (source, run): (&str, &str)) {
    let program = machine.program();
    let drawn: Vec<_> = machine.drawn().collect();
    assert_eq!(
        drawn.len(),
        expected.len(),
        "how much {run} draws in\n{source}"
    );
    for ((output, found), (name, wanted)) in program.outputs().iter().zip(drawn).zip(expected) {
        let values = values_of(program, found);
        // What never changes is in the program.
        let (fixed, changing): (Vec<_>, Vec<_>) = wanted
            .iter()
            .partition(|(param, _)| param == "price" || param == "offset");
        for (param, right) in fixed {
            let known = match output.kind {
                OutputKind::Hline { price, .. } => price,
                OutputKind::Plot { offset, .. } | OutputKind::Marker { offset, .. } => {
                    f64::from(i32::try_from(offset).unwrap())
                }
                OutputKind::Fill
                | OutputKind::PaintCandles
                | OutputKind::PaintBackground
                | OutputKind::Show
                | _ => panic!("`{name}` has no `{param}`"),
            };
            assert!(
                same_drawn(&reference::Value::Num(known), right),
                "`{param}` of {} is {known} and not {right:?} in\n{source}",
                output.span.text(source)
            );
        }
        assert_eq!(values.len(), changing.len(), "`{name}`");
        for (value, (param, right)) in values.iter().zip(changing) {
            assert!(
                same_drawn(value, right),
                "`{param}` of {} after {run} is {value:?} and not {right:?} in\n{source}",
                output.span.text(source)
            );
            if let reference::Value::Color(Some(color)) = value {
                let mut known = output.colors.iter().map(|id| color_of(program, *id));
                assert!(
                    known.any(|can| can == *color),
                    "{} can have {color:?} in\n{source}",
                    output.span.text(source)
                );
            }
        }
    }
}

/// Whether both are `na`, or the same value. `0` and `-0` are one number (ADR 0013).
fn same(program: &Program, found: Value<'_>, expected: &reference::Value) -> bool {
    match (found, expected) {
        (Value::Number(a), reference::Value::Num(b)) => {
            (a.is_nan() && b.is_nan()) || a.partial_cmp(b) == Some(Ordering::Equal)
        }
        (Value::Bool(a), reference::Value::Bool(b)) => a == *b,
        (Value::Side(a), reference::Value::Side(b)) => a == *b,
        (Value::Text(a), reference::Value::Text(b)) => a == b,
        (Value::Color(a), reference::Value::Color(b)) => a.map(|id| color_of(program, id)) == *b,
        _ => false,
    }
}

/// Where `error` stopped, as the evaluator says it.
fn stop_of(error: &RunError, source: &str) -> Stop {
    let bytes = match error.kind {
        RunErrorKind::OutOfFuel => None,
        RunErrorKind::TextTooLong { bytes } => Some(bytes),
        RunErrorKind::NoBar | _ => panic!("a script doesn't stop with {:?}", error.kind),
    };
    let calls = error.calls.iter();
    Stop {
        bytes,
        at: error.span,
        calls: calls
            .map(|call| (call.function.text(source).to_owned(), call.at))
            .collect(),
    }
}

/// Checks that a run of `machine` that gave `result` did what `expected` says.
fn check_run(
    machine: &Machine,
    result: &Result<(), RunError>,
    expected: &Outcome,
    (source, run): (&str, &str),
) {
    let stopped = result.as_ref().err().map(|error| stop_of(error, source));
    assert_eq!(stopped, expected.stopped, "how {run} ends in\n{source}");
    assert_eq!(
        machine.units_spent(),
        expected.units,
        "the fuel of {run} in\n{source}"
    );
    let fired: Vec<reference::Fired> = machine
        .fired()
        .map(|found| fired_of(&found.effect))
        .collect();
    let as_expected = fired.len() == expected.fired.len()
        && fired.iter().zip(&expected.fired).all(|(found, wanted)| {
            let (values, right) = (&found.1, &wanted.1);
            found.0 == wanted.0
                && values.len() == right.len()
                && values
                    .iter()
                    .zip(right)
                    .all(|(a, b)| same_drawn(&a.0, &b.0) && a.1 == b.1)
        });
    assert!(
        as_expected,
        "{run} fires {fired:?} and not {:?} in\n{source}",
        expected.fired
    );
    if stopped.is_some() {
        return;
    }
    for (name, found) in machine.values(source) {
        let wanted = &expected.names[name];
        assert!(
            same(machine.program(), found, wanted),
            "`{name}` after {run} is {found:?} and not {wanted:?} in\n{source}"
        );
    }
    assert_eq!(
        machine.missed_colors(),
        0,
        "every colour is known in\n{source}"
    );
    check_drawn(machine, &expected.drawn, (source, run));
}

/// How many scripts ran to the end, and how many runs were compared that ran out of fuel.
#[derive(Debug, Default)]
struct Counts {
    finished: u32,
    /// The runs that used up their fuel.
    stopped: u32,
    /// The runs that made a text that's too long.
    too_long: u32,
}

/// Runs the script on both, with some runs on each bar while it's open and one when it closes, until a run
/// uses too much to compare.
fn compare_script(source: &str, prices: &Prices, counts: &mut Counts) {
    let tree = parse(source).unwrap();
    let checked = check(&tree);
    let messages: Vec<String> = checked
        .errors()
        .iter()
        .map(|error| error.message(source).to_string())
        .collect();
    assert!(messages.is_empty(), "{messages:?} in\n{source}");
    let program = match compile(&checked, &Settings::new()) {
        Ok(program) => program,
        Err(error) => panic!("{} in\n{source}", error.located(source)),
    };
    let still_open: Vec<[Prices; 3]> = (0..prices.close.len())
        .map(|row| [0, 1, 2].map(|tick| prices.while_open(row, tick)))
        .collect();
    let mut machine = Machine::new(program);
    let mut evaluator = Reference::new(&tree, prices.bars());
    let mut runs = 0;
    for (row, open) in still_open.iter().enumerate() {
        // A bar has 1 to 3 ticks.
        let ticks = open
            .iter()
            .take(row.strict_rem(3).strict_add(1))
            .map(|tick| (Pass::Tick, tick.bars()));
        for (pass, bars) in ticks.chain([(Pass::Close, prices.bars())]) {
            let account = account_at(runs);
            runs = runs.strict_add(1);
            machine.set_account(account);
            let result = machine.run(&bars, pass);
            let is_out = result
                .as_ref()
                .is_err_and(|error| error.kind == RunErrorKind::OutOfFuel);
            if is_out {
                counts.stopped = counts.stopped.strict_add(1);
            }
            if result.is_err() && !is_out {
                counts.too_long = counts.too_long.strict_add(1);
            }
            let too_much = if is_out {
                counts.stopped > MOST_STOPPED
            } else {
                machine.units_spent() > MOST_UNITS
            };
            if too_much {
                return;
            }
            let expected = evaluator.run(bars, account, pass);
            let run = format!("the {pass:?} of bar {row}");
            check_run(&machine, &result, &expected, (source, &run));
            if result.is_err() && pass == Pass::Close {
                return;
            }
        }
    }
    counts.finished = counts.finished.strict_add(1);
}

/// Compares 150 generated scripts, of which most run to the end.
fn compare_scripts(seed: u64) {
    let prices = Prices::new();
    let mut writer = Writer::new(seed, 0);
    let mut counts = Counts::default();
    for _ in 0..150 {
        compare_script(&writer.script(), &prices, &mut counts);
    }
    assert!(counts.finished >= 75, "{counts:?} of 150");
    assert!(counts.stopped >= MOST_STOPPED, "{counts:?}");
    assert!(counts.too_long > 0, "{counts:?}");
}

#[test]
fn generated_scripts_run_as_the_language_says() {
    compare_scripts(0x2545_f491_4f6c_dd1d);
}

#[test]
fn more_generated_scripts_run_as_the_language_says() {
    compare_scripts(0x5851_f42d_4c95_7f2d);
}

fn bars_that_close_at(closes: &[f64]) -> Bars<'_> {
    Bars {
        close: closes,
        ..Bars::default()
    }
}

// ADR 0014, "Lists": a `state` that starts as a copy has the capacity of the list it copies on the run that closes the
// first bar, whatever its ticks chose. The machine keeps one capacity for it, so later ticks have nothing to put back.
#[test]
fn a_kept_list_has_the_capacity_that_the_first_bar_closed_with() {
    let source = "\
chartscript 1
indicator \"t\"
let lnsmall = list(capacity: 2)
let lnlarge = list(capacity: 5)
for i in 0..5 {
    lnsmall.push(close + i)
    lnlarge.push(close * 10 + i)
}
state lnkept = if close > 5 then lnlarge else lnsmall
for i in 0..if close == 8 then 2_000_000 else 0 { }
state lnother = if close > 5 then lnsmall else lnlarge
lnother.push(close)
let others = lnother.size()
let before = lnkept.size()
for i in 0..4 { lnkept.push(close + i) }
let size = lnkept.size()
let oldest = lnkept.at(size - 1)
let digits = 0
for item in lnkept { digits = digits * 10 + item }
";
    let tree = parse(source).unwrap();
    let checked = check(&tree);
    let program = compile(&checked, &Settings::new()).unwrap();
    for (first_close, capacity) in [(1.0, 2.0), (9.0, 5.0)] {
        // Each run, with what the bars before it closed at.
        let runs = [
            (vec![1.0], Pass::Tick),
            (vec![9.0], Pass::Tick),
            // It runs out between the two choices.
            (vec![8.0], Pass::Tick),
            (vec![1.0], Pass::Tick),
            (vec![8.0], Pass::Tick),
            (vec![first_close], Pass::Close),
            (vec![first_close, 1.0], Pass::Tick),
            (vec![first_close, 9.0], Pass::Tick),
            (vec![first_close, 2.0], Pass::Close),
            (vec![first_close, 2.0, 9.0], Pass::Tick),
            (vec![first_close, 2.0, 3.0], Pass::Close),
        ];
        let mut machine = Machine::new(program.clone());
        for start in ["the first start", "a restart"] {
            let mut evaluator = Reference::new(&tree, bars_that_close_at(&runs[0].0));
            for (index, (closes, pass)) in runs.iter().enumerate() {
                let account = Account::flat(1_000.0);
                machine.set_account(account);
                let result = machine.run(&bars_that_close_at(closes), *pass);
                let expected = evaluator.run(bars_that_close_at(closes), account, *pass);
                let run = format!("run {index} after {start}, with {first_close} first");
                check_run(&machine, &result, &expected, (source, &run));
            }
            let size = machine.values(source).find(|(name, _)| *name == "size");
            assert_eq!(
                size.unwrap().1,
                Value::Number(capacity),
                "after {start}, with {first_close} first"
            );
            machine.restart();
        }
    }
}

// ADR 0014, "Fuel" and "Text": a run may use its last unit, and one that needs another stops at the operator. A join
// that's too long and can't be paid for has run out of fuel.
#[test]
fn joins_at_the_end_of_the_fuel() {
    let source_with = |passes: u32, pad: usize, last: &str| {
        format!(
            "chartscript 1\nindicator \"t\"\nlet none = \"\"\nlet long = \"{}\"\nlet pad = \"{}\"\n\
             for i in 0..{passes} {{ let made = (long + none) }}\n{last}\n",
            "a".repeat(1_000),
            "b".repeat(pad)
        )
    };
    // Each pass costs 66: itself, the `let`, the `+` and 63 for the bytes.
    for (what, source, ends) in [
        (
            "the last unit",
            source_with(15_151, 448, "pad += none"),
            None,
        ),
        (
            "one more",
            source_with(15_151, 449, "pad += none"),
            Some(RunErrorKind::OutOfFuel),
        ),
        (
            "too long, and paid for",
            source_with(15_149, 448, "pad += long"),
            Some(RunErrorKind::TextTooLong { bytes: 1_448 }),
        ),
        (
            "too long, and not paid for",
            source_with(15_151, 448, "pad += long"),
            Some(RunErrorKind::OutOfFuel),
        ),
    ] {
        let tree = parse(&source).unwrap();
        let program = compile(&check(&tree), &Settings::new()).unwrap();
        let bars = bars_that_close_at(&[1.0]);
        let account = Account::flat(1_000.0);
        let mut machine = Machine::new(program);
        machine.set_account(account);
        let result = machine.run(&bars, Pass::Tick);
        let kind = result.as_ref().err().map(|error| error.kind);
        assert_eq!(kind, ends, "{what}");
        if ends != Some(RunErrorKind::TextTooLong { bytes: 1_448 }) {
            assert_eq!(machine.units_spent(), UNITS_PER_RUN, "{what}");
        }
        let expected = Reference::new(&tree, bars).run(bars, account, Pass::Tick);
        check_run(&machine, &result, &expected, (&source, what));
    }
}
