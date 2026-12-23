use core::cmp::Ordering;

use chartscript_maths::{Fixed, MAX_PLACES, NA, ceil, floor, round, sqrt, whole_index};

use crate::exact::{Exact, digits_of, is_nearest, midpoints_around};
use crate::samples::{FOREIGN, Random, TWO_53, edges};

/// The decimal with `places` places nearest the exact value of `x`, halves away from zero, worked
/// out by hand on all of its digits, and without a sign.
fn rounded_by_hand(x: f64, places: usize) -> String {
    let (whole, fraction) = digits_of(x);
    let padded = format!("{fraction:0<width$}", width = places.strict_add(1));
    let (kept, dropped) = padded.split_at(places);
    let mut digits: Vec<u8> = format!("0{whole}{kept}").into_bytes();
    if dropped.as_bytes()[0] >= b'5' {
        for digit in digits.iter_mut().rev() {
            if *digit == b'9' {
                *digit = b'0';
            } else {
                *digit = digit.strict_add(1);
                break;
            }
        }
    }
    let point = digits.len().strict_sub(places);
    let text = String::from_utf8(digits).unwrap();
    let (before, after) = text.split_at(point);
    let trimmed = before.trim_start_matches('0');
    let whole_digits = if trimmed.is_empty() { "0" } else { trimmed };
    if places == 0 {
        whole_digits.to_owned()
    } else {
        format!("{whole_digits}.{after}")
    }
}

/// Checks `{x:places}` and `round(x, places)` against the exact decimal.
fn check_rounding(x: f64, places: u8) {
    let size = rounded_by_hand(x, usize::from(places));
    let is_zero = size.bytes().all(|byte| matches!(byte, b'0' | b'.'));
    let sign = if x < 0.0 && !is_zero { "-" } else { "" };
    assert_eq!(
        Fixed::new(x, places).unwrap().to_string(),
        format!("{sign}{size}"),
        "{x:e} with {places} places"
    );

    let digits = size.replace('.', "");
    let decimal = Exact::decimal(&digits, i32::from(places).strict_neg());
    let signed = if x < 0.0 { decimal.negated() } else { decimal };
    let result = round(x, f64::from(places));
    assert!(
        result.is_finite() && is_nearest(&signed, result),
        "round({x:e}, {places}) is {result:e}"
    );
}

// ADR 0013, "Operations" and "Literals and printing".
#[test]
fn round_and_fixed_places_agree_with_the_exact_decimal() {
    for x in edges().into_iter().filter(|x| x.is_finite()) {
        for places in 0..=MAX_PLACES {
            check_rounding(x, places);
        }
    }
    let mut random = Random::new(2);
    for _ in 0..6_000 {
        let places = u8::try_from(random.below(21)).unwrap();
        check_rounding(random.number(), places);
    }
}

// ADR 0013: halves go away from zero. A number is halfway between two decimals with `places`
// places only if its last bit is worth 2^-(places + 1).
#[test]
fn exact_halves_round_away_from_zero() {
    let mut random = Random::new(3);
    for places in 0..=MAX_PLACES {
        let denominator = 2.0 * f64::from(1_u32 << places);
        for _ in 0..50 {
            let halfway = f64::from(random.below(u32::MAX) | 1) / denominator;
            for x in [halfway, -halfway, halfway.next_up(), halfway.next_down()] {
                check_rounding(x, places);
            }
        }
        // The largest, whose last bit is the half itself.
        let largest = (TWO_53 - 1.0) / denominator;
        check_rounding(largest, places);
        check_rounding(-largest, places);
    }
}

// BUILTINS.md §5.
#[test]
fn round_examples() {
    for (x, digits, expected) in [
        (2.5, 0.0, 3.0),
        (-2.5, 0.0, -3.0),
        (0.5, 0.0, 1.0),
        (0.5_f64.next_down(), 0.0, 0.0),
        (-0.4, 0.0, -0.0),
        (1.005, 2.0, 1.0),
        (1.015_625, 5.0, 1.015_63),
        (1234.5678, 2.0, 1234.57),
        (1.5, -0.0, 2.0),
        (5e-324, 20.0, 0.0),
        (f64::MAX, 20.0, f64::MAX),
        (-1e300, 0.0, -1e300),
    ] {
        assert_eq!(
            round(x, digits).to_bits(),
            expected.to_bits(),
            "round({x:e}, {digits}) is {expected:e}"
        );
    }
}

// BUILTINS.md §5: `digits` is a whole number from 0 to 20.
#[test]
fn round_gives_na_for_digits_it_does_not_take() {
    assert_eq!(round(0.1, 20.0).to_bits(), 0.1_f64.to_bits(), "20 places");
    for digits in [21.0, -1.0, 0.5, 19.5, 20.5, 256.0, NA] {
        assert_eq!(
            round(1.0, digits).to_bits(),
            NA.to_bits(),
            "round(1, {digits}) is na"
        );
    }
}

// ADR 0013, "Operations": `na` first, and a foreign value in gives the canonical NaN.
#[test]
fn rounding_na_gives_na() {
    for x in FOREIGN.into_iter().chain([NA]) {
        for (name, result) in [
            ("round", round(x, 2.0)),
            ("floor", floor(x)),
            ("ceil", ceil(x)),
            ("sqrt", sqrt(x)),
        ] {
            assert_eq!(result.to_bits(), NA.to_bits(), "{name}({x}) is na");
        }
    }
}

// BUILTINS.md §5.
#[test]
fn floor_and_ceil_are_the_whole_numbers_around() {
    let one = Exact::whole(1);
    let mut random = Random::new(4);
    let finite = edges().into_iter().filter(|x| x.is_finite());
    for x in finite.chain((0..2_000).map(|_| random.number())) {
        let exact = Exact::of(x);
        let (below, above) = (floor(x), ceil(x));
        for whole in [below, above] {
            assert!(
                digits_of(whole).1.bytes().all(|digit| digit == b'0'),
                "{whole:e} is whole"
            );
        }
        let (low, high) = (Exact::of(below), Exact::of(above));
        assert!(
            low.compare(&exact).is_le() && low.plus(&one).compare(&exact).is_gt(),
            "floor({x:e}) is {below:e}"
        );
        assert!(
            high.compare(&exact).is_ge() && high.minus(&one).compare(&exact).is_lt(),
            "ceil({x:e}) is {above:e}"
        );
    }
}

// ADR 0013, "Operations": the number nearest the exact square root. BUILTINS.md §5: `na` below 0.
#[test]
fn sqrt_is_correctly_rounded() {
    let mut random = Random::new(5);
    let finite = edges().into_iter().filter(|x| x.is_finite());
    for x in finite.chain((0..2_000).map(|_| random.number())) {
        let root = sqrt(x);
        if x < 0.0 {
            assert_eq!(root.to_bits(), NA.to_bits(), "sqrt({x:e}) is na");
            continue;
        }
        // A square root is never halfway between two numbers: its square would need more bits than
        // a number has.
        let (low, high) = midpoints_around(root);
        let exact = Exact::of(x);
        assert!(
            root == 0.0 || low.times(&low).compare(&exact) == Ordering::Less,
            "sqrt({x:e}) is nearer the number below {root:e}"
        );
        assert_eq!(
            high.times(&high).compare(&exact),
            Ordering::Greater,
            "sqrt({x:e}) is nearer the number above {root:e}"
        );
    }
    assert_eq!(sqrt(0.0).to_bits(), 0.0_f64.to_bits(), "sqrt(0)");
    assert_eq!(sqrt(2.0).to_bits(), 0x3FF6_A09E_667F_3BCD, "sqrt(2)");
}

// LANGUAGE.md §5: a computed index is rounded down, and `na` or a negative one reads nothing.
// BUILTINS.md §12 has the same rule for a list's places.
#[test]
fn a_whole_index_is_rounded_down() {
    for (n, expected) in [
        (0.0, Some(0)),
        (-0.0, Some(0)),
        (5e-324, Some(0)),
        (1.0_f64.next_down(), Some(0)),
        (1.0, Some(1)),
        (2.999, Some(2)),
        (5_000.5, Some(5_000)),
        (4_294_967_295.0, Some(u32::MAX)),
        (4_294_967_296.0_f64.next_down(), Some(u32::MAX)),
        (4_294_967_296.0, None),
        (TWO_53 - 1.0, None),
        (TWO_53, None),
        (f64::MAX, None),
        (-5e-324, None),
        (-0.5, None),
        (-1.0, None),
        (NA, None),
    ] {
        assert_eq!(whole_index(n), expected, "the index {n:e}");
    }
    for n in FOREIGN {
        assert_eq!(whole_index(n), None, "the index {n}");
    }
}
