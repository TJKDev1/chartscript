use chartscript_maths::{NA, exp, log};

use crate::samples::{FOREIGN, Random, cases_in};

// ADR 0013, "Operations": `log` gives the number nearest the exact result.
#[test]
fn hard_inputs_are_rounded_correctly() {
    let cases = cases_in(include_str!("log.txt"));
    assert_eq!(cases.len(), 1_534, "every line is a case");
    for [x, result] in cases {
        assert_eq!(log(x).to_bits(), result.to_bits(), "log({x:e})");
    }
}

// ADR 0013: `na` first. 0 and what's below it have no logarithm.
#[test]
fn what_has_no_result_is_na() {
    let below = [0.0, -0.0, -5e-324, -1.0, -1e300, f64::MIN];
    for x in FOREIGN.into_iter().chain([NA]).chain(below) {
        assert_eq!(log(x).to_bits(), NA.to_bits(), "log({x})");
    }
}

#[test]
fn known_results() {
    for (x, result) in [
        (1.0, 0.0),
        (core::f64::consts::E, 1.0),
        (2.0, core::f64::consts::LN_2),
        (0.5, -core::f64::consts::LN_2),
        (10.0, core::f64::consts::LN_10),
        // The smallest number, the smallest normal one and the largest.
        (5e-324, -744.440_071_921_381_2),
        (f64::MIN_POSITIVE, -708.396_418_532_264_1),
        (f64::MAX, 709.782_712_893_384),
        // Next to 1, where `ln x` is a little less than `x - 1`.
        (1.0_f64.next_up(), f64::EPSILON.next_down()),
        (1.0_f64.next_down(), -f64::EPSILON / 2.0),
    ] {
        assert_eq!(log(x).to_bits(), f64::to_bits(result), "log({x:e})");
    }
}

// `ln x` rises with `x` and rounding keeps the order, so `log` never falls: around the places where the
// calculation changes from one way to another, and at random. And `exp` leads back to about the same number.
#[test]
fn it_never_falls() {
    let mut random = Random::new(92);
    let places = [
        511.0 / 512.0,
        513.0 / 512.0,
        core::f64::consts::SQRT_2,
        f64::MIN_POSITIVE,
    ];
    let sizes = (0..20_000).map(|_| random.any_size().max(5e-324));
    for x in places.into_iter().chain(sizes) {
        let (before, at, after) = (log(x.next_down()), log(x), log(x.next_up()));
        assert!(
            !(before > at || at > after),
            "around {x:e}: {before:e} {at:e} {after:e}"
        );
        let back = exp(at);
        assert!(
            (back / x - 1.0).abs() < 2e-13 || !back.is_normal(),
            "{x:e}, and back: {back:e}"
        );
    }
}
