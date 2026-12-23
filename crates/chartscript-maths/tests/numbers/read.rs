use chartscript_maths::{LiteralError, read_literal};

use crate::exact::{Exact, digits_of_midpoint_above, is_nearest};
use crate::samples::Random;

fn assert_reads(text: &str, expected: f64) {
    let value = read_literal(text);
    assert_eq!(
        value.map(f64::to_bits),
        Ok(expected.to_bits()),
        "{} is {expected:e}",
        text.get(..60).unwrap_or(text)
    );
}

// GRAMMAR.md §2, "Numbers and unit literals".
#[test]
fn literals_read_as_the_number_nearest() {
    for (text, expected) in [
        ("0", 0.0),
        ("0.0", 0.0),
        ("0e5", 0.0),
        ("007", 7.0),
        ("14", 14.0),
        ("0.5", 0.5),
        ("10_000", 10_000.0),
        ("1_0.2_5e1_0", 102_500_000_000.0),
        ("1.5e3", 1_500.0),
        ("1.5E+3", 1_500.0),
        ("25e-2", 0.25),
        ("0.00025", 0.000_25),
        ("100.001", 100.001),
        ("9007199254740993", 9_007_199_254_740_992.0),
        ("5e-324", 5e-324),
        ("2e-324", 0.0),
        ("1e-99999999999999999999", 0.0),
        ("0e99999999999999999999", 0.0),
        ("1.7976931348623157e308", f64::MAX),
    ] {
        assert_reads(text, expected);
    }
}

// GRAMMAR.md §2: a `PERCENT` is the number nearest a hundredth, rounded once.
#[test]
fn percents_read_as_the_number_nearest_a_hundredth() {
    for (text, expected) in [
        ("25%", 0.25),
        ("0.1%", 0.001),
        ("100%", 1.0),
        ("0%", 0.0),
        ("1_000.5%", 10.005),
        ("1.5e3%", 15.0),
        ("1e309%", 1e307),
        ("1e310%", 1e308),
    ] {
        assert_reads(text, expected);
    }
    // Rounding `x` and then `x / 100` gives another number for some of these.
    let mut random = Random::new(7);
    for _ in 0..500 {
        let digits = random.below(1_000_000).to_string();
        let value = read_literal(&format!("{digits}e-3%")).unwrap();
        assert!(
            is_nearest(&Exact::decimal(&digits, -5), value),
            "{digits}e-3% is {value:e}"
        );
    }
}

// GRAMMAR.md §2 and ADR 0013.
#[test]
fn random_decimals_are_rounded_once() {
    let mut random = Random::new(8);
    for _ in 0..3_000 {
        let whole = random.bits() >> random.below(64);
        let fraction = random.bits() >> random.below(64);
        let power = i32::try_from(random.below(700)).unwrap().strict_sub(350);
        let text = format!("{whole}.{fraction}e{power}");
        let digits = format!("{whole}{fraction}");
        let places = i32::try_from(fraction.to_string().len()).unwrap();
        let exact = Exact::decimal(&digits, power.strict_sub(places));
        match read_literal(&text) {
            Ok(value) => assert!(is_nearest(&exact, value), "{text} is {value:e}"),
            Err(error) => {
                assert_eq!(error, LiteralError::TooLarge, "{text}");
                assert!(is_nearest(&exact, f64::NAN), "{text} is too large");
            }
        }
    }
}

// ADR 0013: ties to even. The decimal halfway between two numbers has up to 767 digits, and one
// more digit after them decides.
#[test]
fn halves_read_as_the_even_number() {
    let mut random = Random::new(9);
    for _ in 0..500 {
        let low = random.any_size();
        let high = low.next_up();
        if high.is_infinite() {
            continue;
        }
        let even = if low.to_bits() & 1 == 0 { low } else { high };
        let (whole, fraction) = digits_of_midpoint_above(low);
        let point = if fraction.is_empty() { ".0" } else { "." };
        assert_reads(&format!("{whole}{point}{fraction}"), even);
        assert_reads(&format!("{whole}{point}{fraction}1"), high);
    }
}

// GRAMMAR.md §2: a literal whose value rounds past the largest number is an error. The limit is
// halfway between the largest number and 2^1024.
#[test]
fn literals_past_the_largest_number_are_too_large() {
    let (limit, _) = digits_of_midpoint_above(f64::MAX);
    let below = subtract_one(&limit);
    assert_reads(&below, f64::MAX);
    for text in [
        limit.as_str(),
        "1.8e308",
        "1e309",
        "1e99999999999999999999",
        "1e311%",
        "1.8e310%",
    ] {
        assert_eq!(
            read_literal(text),
            Err(LiteralError::TooLarge),
            "{text} is too large"
        );
    }
}

/// One less than a whole number in decimal whose last digit isn't 0.
fn subtract_one(digits: &str) -> String {
    let (rest, last) = digits.split_at(digits.len().strict_sub(1));
    let smaller = last.parse::<u32>().unwrap().strict_sub(1);
    format!("{rest}{smaller}")
}

// GRAMMAR.md §2: a `_` sits between two digits, and nothing may stand around the token.
#[test]
fn other_texts_are_malformed() {
    for text in [
        "", "%", "_1", "1_", "1__0", "1_.5", "1._5", ".5", "1.", "1.%", "1e", "1e+", "1e_5",
        "1e5_", "1e+-5", "1e5.5", "1e5e5", "1.2.3", "-1", "+1", " 1", "1 ", "1%%", "1 %", "%1",
        "1R", "1h", "0x10", "inf", "nan", "na", "١",
    ] {
        assert_eq!(
            read_literal(text),
            Err(LiteralError::Malformed),
            "{text:?} isn't a literal"
        );
    }
}

// A long run of zeros can bring a huge exponent back into range. `core` alone reads these wrong.
#[test]
fn long_runs_of_zeros_do_not_hide_the_exponent() {
    let zeros = "0".repeat(700_000);
    assert_reads(&format!("0.{zeros}125e700003"), 125.0);
    assert_reads(&format!("125{zeros}e-700000"), 125.0);
    assert_reads(&format!("125{zeros}e-699998%"), 125.0);
    assert_reads(&format!("{zeros}1.5"), 1.5);
}

// ADR 0013, "Literals and printing".
#[test]
fn error_messages() {
    assert_eq!(
        LiteralError::TooLarge.to_string(),
        "this number is too large; the largest is about 1.8e308",
        "GRAMMAR.md §2"
    );
    assert_eq!(
        LiteralError::Malformed.to_string(),
        "this isn't a number",
        "a text that isn't a literal"
    );
}
