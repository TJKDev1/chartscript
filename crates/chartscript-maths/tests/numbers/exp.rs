use chartscript_maths::{NA, exp};

use crate::samples::{FOREIGN, Random, cases_in};

// ADR 0013, "Operations": `exp` gives the number nearest the exact result.
#[test]
fn hard_inputs_are_rounded_correctly() {
    let cases = cases_in(include_str!("exp.txt"));
    assert_eq!(cases.len(), 2_002, "every line is a case");
    for [x, result] in cases {
        assert_eq!(exp(x).to_bits(), result.to_bits(), "exp({x:e})");
    }
}

// ADR 0013: `na` first, and a result too large for a number is `na`.
#[test]
fn what_has_no_result_is_na() {
    for x in FOREIGN.into_iter().chain([NA]).filter(|x| x.is_nan()) {
        assert_eq!(exp(x).to_bits(), NA.to_bits(), "a NaN");
    }
    let largest = 709.782_712_893_384;
    assert_eq!(
        exp(largest).to_bits(),
        1.797_693_134_862_273_2e308_f64.to_bits()
    );
    for x in [largest.next_up(), 710.0, 1e300, f64::MAX] {
        assert_eq!(exp(x).to_bits(), NA.to_bits(), "exp({x})");
    }
}

// The smallest results: the last one above 0, and 0 from there on down.
#[test]
fn far_below_zero_it_is_zero() {
    let last = -745.133_219_101_941_1;
    assert_eq!(exp(last).to_bits(), 1, "5e-324");
    for x in [last.next_down(), -746.0, -1e300, f64::MIN] {
        assert_eq!(exp(x).to_bits(), 0, "exp({x})");
    }
    // The last normal result, and the first subnormal one.
    let last_normal = -708.396_418_532_264_1_f64;
    assert!(exp(last_normal).is_normal(), "exp({last_normal})");
    assert!(
        exp(last_normal.next_down()).is_subnormal(),
        "the next one down"
    );
}

#[test]
fn near_zero_it_is_one() {
    let bound = f64::from_bits(0x3C90_0000_0000_0000);
    for x in [0.0, -0.0, 5e-324, -5e-324, 1e-20, bound, -bound] {
        assert_eq!(exp(x).to_bits(), 1.0_f64.to_bits(), "exp({x})");
    }
    assert_eq!(
        exp(1e-15).to_bits(),
        (1.0 + 5.0 * f64::EPSILON).to_bits(),
        "just past 1"
    );
    assert_eq!(
        exp(1.0).to_bits(),
        core::f64::consts::E.to_bits(),
        "e itself"
    );
}

// `e^x` rises with `x` and rounding keeps the order, so `exp` never falls.
#[test]
fn it_never_falls() {
    let mut random = Random::new(91);
    for _ in 0..20_000 {
        let x = f64::from(random.below(1_454_000)) / 1_000.0 - 745.0;
        let (before, at, after) = (exp(x.next_down()), exp(x), exp(x.next_up()));
        assert!(
            before <= at && at <= after,
            "around {x}: {before:e} {at:e} {after:e}"
        );
    }
}
