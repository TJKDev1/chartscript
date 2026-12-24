use chartscript_maths::{
    NA, abs, add, clamp, divide, equal, finite_or_na, less, less_or_equal, max, min, multiply,
    negate, remainder, subtract,
};

use crate::exact::{Exact, is_nearest, parts};
use crate::samples::{FOREIGN, Random, edges};

/// The pairs of finite numbers the operators are checked on: every pair of edges, and random ones.
fn finite_pairs() -> Vec<(f64, f64)> {
    let finite: Vec<f64> = edges().into_iter().filter(|x| x.is_finite()).collect();
    let mut pairs: Vec<(f64, f64)> = finite
        .iter()
        .flat_map(|a| finite.iter().map(|b| (*a, *b)))
        .collect();
    let mut random = Random::new(1);
    pairs.extend((0..2_000).map(|_| (random.number(), random.number())));
    pairs
}

/// `a mod b` in exact arithmetic, for a `b` that isn't 0.
fn exact_remainder(a: f64, b: f64) -> f64 {
    let ((mut rest, a_power), (divisor, b_power)) = (parts(a), parts(b));
    if a_power < b_power {
        // Both in units of `a`'s last bit. Above a shift of 64, `b` is larger than `a`, so `a` is
        // the remainder.
        let shift = b_power.strict_sub(a_power).unsigned_abs();
        if shift <= 64 {
            let remainder = u128::from(rest).strict_rem(u128::from(divisor) << shift);
            rest = u64::try_from(remainder).unwrap();
        }
        return from_parts(rest, a_power).copysign(a);
    }
    // Multiplies by 2^(a_power - b_power) one doubling at a time, so `rest` stays small.
    rest = rest.strict_rem(divisor);
    for _ in b_power..a_power {
        rest = rest.strict_mul(2).strict_rem(divisor);
    }
    from_parts(rest, b_power).copysign(a)
}

/// `significand × 2^power`, which a number holds exactly.
fn from_parts(significand: u64, power: i32) -> f64 {
    if significand == 0 {
        return 0.0;
    }
    let spare = i32::try_from(significand.leading_zeros())
        .unwrap()
        .strict_sub(11);
    let shift = spare.min(power.strict_add(1074));
    let shifted = significand << shift.unsigned_abs();
    let field = if shifted >> 52 == 0 {
        0
    } else {
        u64::try_from(power.strict_sub(shift).strict_add(1075)).unwrap()
    };
    f64::from_bits((field << 52) | (shifted & 0x000F_FFFF_FFFF_FFFF))
}

// ADR 0013, "Operations": `+`, `-`, `*` and `/` are rounded once, to nearest with ties to even.
#[test]
fn operators_round_the_exact_result_once() {
    for (a, b) in finite_pairs() {
        let (x, y) = (Exact::of(a), Exact::of(b));
        assert!(is_nearest(&x.plus(&y), add(a, b)), "{a:e} + {b:e}");
        assert!(is_nearest(&x.minus(&y), subtract(a, b)), "{a:e} - {b:e}");
        assert!(is_nearest(&x.times(&y), multiply(a, b)), "{a:e} * {b:e}");
        if b == 0.0 {
            assert!(divide(a, b).is_nan(), "{a:e} / 0 is na");
        } else {
            assert!(is_nearest(&x.over(&y), divide(a, b)), "{a:e} / {b:e}");
        }
    }
}

// ADR 0013, "Operations": `mod` is exact, with the sign of the left side.
#[test]
fn remainder_is_exact() {
    for (a, b) in finite_pairs() {
        let expected = if b == 0.0 { NA } else { exact_remainder(a, b) };
        assert_eq!(
            remainder(a, b).to_bits(),
            expected.to_bits(),
            "{a:e} mod {b:e}"
        );
    }
}

// Rust's `%` is exact as well, but far slower on WASM (#157).
#[test]
fn remainder_agrees_with_rusts() {
    let mut random = Random::new(157);
    for _ in 0..20_000 {
        // Subnormal numbers have the field 0, and the largest ones 2,046.
        let sizes = [(0, 0x7FF), (0, 3), (0x7FF - 3, 3), (1023, 60)];
        for (first, count) in sizes {
            let a = random.with_exponent_field(first, count);
            for b in [
                random.with_exponent_field(first, count),
                random.with_exponent_field(0, 3),
                random.with_exponent_field(1023, 4),
                // A whole number divides evenly more often.
                f64::from(random.below(1_000)),
            ] {
                for (left, right) in [(a, b), (-a, b), (b, a)] {
                    assert_eq!(
                        remainder(left, right).to_bits(),
                        finite_or_na(left % right).to_bits(),
                        "{left:e} mod {right:e}"
                    );
                }
            }
        }
    }
}

// LANGUAGE.md §7 and ADR 0013: `-7 mod 3` is `-1`, and `x mod 0` is `na`.
#[test]
fn remainder_has_the_sign_of_the_left_side() {
    for (a, b, expected) in [
        (7.0, 3.0, 1.0),
        (-7.0, 3.0, -1.0),
        (7.0, -3.0, 1.0),
        (-7.0, -3.0, -1.0),
        (5.5, 2.0, 1.5),
        (-6.0, 3.0, -0.0),
        (1.0, 0.0, NA),
    ] {
        assert_eq!(
            remainder(a, b).to_bits(),
            expected.to_bits(),
            "{a} mod {b} is {expected}"
        );
    }
}

// ADR 0013, "What a number is": a result that isn't finite is the canonical NaN, whatever NaN or
// infinity goes in.
#[test]
fn every_result_is_finite_or_the_canonical_nan() {
    let values: Vec<f64> = edges().into_iter().chain(FOREIGN).collect();
    let is_number = |x: f64| x.is_finite() || x.to_bits() == 0x7FF8_0000_0000_0000;
    for a in &values {
        for (name, result) in [
            ("finite_or_na", finite_or_na(*a)),
            ("negate", negate(*a)),
            ("abs", abs(*a)),
        ] {
            assert!(is_number(result), "{name}({a:e}) is {result:e}");
        }
        for b in &values {
            for (name, result) in [
                ("add", add(*a, *b)),
                ("subtract", subtract(*a, *b)),
                ("multiply", multiply(*a, *b)),
                ("divide", divide(*a, *b)),
                ("remainder", remainder(*a, *b)),
                ("min", min(*a, *b)),
                ("max", max(*a, *b)),
                ("clamp", clamp(1.0, *a, *b)),
            ] {
                assert!(is_number(result), "{name}({a:e}, {b:e}) is {result:e}");
                assert!(
                    result.is_nan() || !(a.is_nan() || b.is_nan()),
                    "{name}({a:e}, {b:e}) has an na argument, so it's na"
                );
            }
        }
    }
}

// ADR 0013: `na` is this NaN, and a finite number stays as it is.
#[test]
fn finite_or_na_keeps_finite_numbers() {
    assert_eq!(NA.to_bits(), 0x7FF8_0000_0000_0000, "the canonical NaN");
    for x in edges() {
        assert_eq!(finite_or_na(x).to_bits(), x.to_bits(), "{x:e} is a number");
    }
}

// BUILTINS.md §5: `abs`, and the leading `-`.
#[test]
fn negate_and_abs_change_only_the_sign() {
    for x in edges().into_iter().filter(|x| x.is_finite()) {
        let sign = 1 << 63;
        assert_eq!(negate(x).to_bits(), x.to_bits() ^ sign, "-({x:e})");
        assert_eq!(abs(x).to_bits(), x.to_bits() & !sign, "abs({x:e})");
    }
}

// LANGUAGE.md §5: `<`, `<=`, `>`, `>=` and `==` with `na` are false. ADR 0013: `0 == -0`.
#[test]
fn comparisons_order_numbers_and_are_false_with_na() {
    let ordered = [-f64::MAX, -1.0, -5e-324, 0.0, 5e-324, 1.0, 1.5, f64::MAX];
    for (i, a) in ordered.iter().enumerate() {
        for (j, b) in ordered.iter().enumerate() {
            assert_eq!(less(*a, *b), i < j, "{a:e} < {b:e}");
            assert_eq!(less_or_equal(*a, *b), i <= j, "{a:e} <= {b:e}");
            assert_eq!(equal(*a, *b), i == j, "{a:e} == {b:e}");
        }
        for (left, right) in [(*a, NA), (NA, *a), (NA, NA)] {
            assert!(!less(left, right), "{left} < {right} is false");
            assert!(!less_or_equal(left, right), "{left} <= {right} is false");
            assert!(!equal(left, right), "{left} == {right} is false");
        }
    }
    assert!(equal(0.0, -0.0), "0 and -0 are equal");
    assert!(!less(-0.0, 0.0), "-0 isn't below 0");
    assert!(less_or_equal(0.0, -0.0), "0 <= -0");
}

// BUILTINS.md §5 and ADR 0013, "Operations": `min` and `max` give `na` if any argument is `na`,
// and the first of two equal ones. `clamp(x, low, high)` is `min(max(x, low), high)`.
#[test]
fn min_max_and_clamp() {
    for (a, b, smallest, largest) in [
        (1.0, 2.0, 1.0, 2.0),
        (2.0, 1.0, 1.0, 2.0),
        (-0.0, 0.0, -0.0, -0.0),
        (0.0, -0.0, 0.0, 0.0),
        (NA, 1.0, NA, NA),
        (1.0, NA, NA, NA),
    ] {
        assert_eq!(min(a, b).to_bits(), smallest.to_bits(), "min({a}, {b})");
        assert_eq!(max(a, b).to_bits(), largest.to_bits(), "max({a}, {b})");
    }
    for (x, low, high, expected) in [
        (5.0, 0.0, 10.0, 5.0),
        (-5.0, 0.0, 10.0, 0.0),
        (15.0, 0.0, 10.0, 10.0),
        (5.0, 10.0, 0.0, 0.0),
        (NA, 0.0, 10.0, NA),
        (5.0, NA, 10.0, NA),
        (5.0, 0.0, NA, NA),
    ] {
        assert_eq!(
            clamp(x, low, high).to_bits(),
            expected.to_bits(),
            "clamp({x}, {low}, {high}) is {expected}"
        );
    }
}
