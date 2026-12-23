//! Generated scripts give the same values and use the same fuel in the VM and in an evaluator that
//! works straight from the syntax tree.

use core::cmp::Ordering;

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{Bars, Machine, Pass, Settings, Value, compile};

use crate::generator::Writer;
use crate::reference::{self, Reference};

/// The most units a run may use to be compared. The evaluator is slow, and a loop that uses more does
/// the same thing again and again.
const MOST_UNITS: u32 = 10_000;

/// Prices for `count` bars that go up and down, with a gap.
fn prices(count: u32) -> Vec<f64> {
    (0..count)
        .map(|bar| {
            if bar == 5 {
                return f64::NAN;
            }
            f64::from(bar.strict_mul(7).strict_rem(11)) - 3.25
        })
        .collect()
}

/// Whether both are `na`, or the same number. `0` and `-0` are one number (ADR 0013).
fn same(found: Value, expected: &reference::Value) -> bool {
    match (found, expected) {
        (Value::Number(a), reference::Value::Num(b)) => {
            (a.is_nan() && b.is_nan()) || a.partial_cmp(b) == Some(Ordering::Equal)
        }
        (Value::Bool(a), reference::Value::Bool(b)) => a == *b,
        _ => false,
    }
}

/// Runs `count` generated scripts on both, and says how many ran to the end.
fn compare_scripts(seed: u64, count: u32) -> u32 {
    let close = prices(12);
    let high: Vec<f64> = close.iter().map(|price| price + 1.5).collect();
    let low: Vec<f64> = close.iter().map(|price| price - 2.0).collect();
    let bars = Bars {
        high: &high,
        low: &low,
        close: &close,
        ..Bars::default()
    };
    let open = Bars {
        high: &close,
        low: &high,
        close: &low,
        ..Bars::default()
    };
    let mut writer = Writer::new(seed, 0);
    let mut finished = 0_u32;
    for _ in 0..count {
        let source = writer.script();
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        assert!(!checked.has_errors(), "the checker takes\n{source}");
        let program = compile(&checked, &Settings::new()).unwrap();
        let keeping = program.units_for_keeping();
        let mut machine = Machine::new(program);
        let mut expected = Reference::new(&tree, bars);
        let mut ran = true;
        for bar in 0..close.len() {
            // A run on the open bar, at other prices, leaves nothing behind (LANGUAGE.md §12).
            let ticked = machine.run(&open, Pass::Tick);
            if ticked.is_err() || machine.units_spent() > MOST_UNITS {
                ran = false;
                break;
            }
            let result = machine.run(&bars, Pass::Close);
            if machine.units_spent() > MOST_UNITS {
                ran = false;
                break;
            }
            let (names, units) = expected.close_bar();
            let whole = units.strict_add(keeping);
            assert_eq!(result, Ok(()), "bar {bar} runs in\n{source}");
            assert_eq!(
                machine.units_spent(),
                whole,
                "the fuel of bar {bar} in\n{source}"
            );
            for (name, found) in machine.values(&source) {
                let wanted = &names[name];
                assert!(
                    same(found, wanted),
                    "`{name}` on bar {bar} is {found:?} and not {wanted:?} in\n{source}"
                );
            }
        }
        finished = finished.strict_add(u32::from(ran));
    }
    finished
}

#[test]
fn generated_scripts_run_as_the_language_says() {
    let finished = compare_scripts(0x9e37_79b9_7f4a_7c15, 150);
    assert!(finished >= 75, "{finished} of 150 run to the end");
}

#[test]
fn more_generated_scripts_run_as_the_language_says() {
    let finished = compare_scripts(0x5851_f42d_4c95_7f2d, 150);
    assert!(finished >= 75, "{finished} of 150 run to the end");
}
