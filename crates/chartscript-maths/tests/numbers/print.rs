use core::iter;

use chartscript_maths::{Fixed, MAX_PLACES, NA, Shortest, read_literal};

use crate::exact::Exact;
use crate::samples::{FOREIGN, Random, TWO_53, edges};

fn shortest(x: f64) -> String {
    Shortest::new(x).to_string()
}

fn fixed(x: f64, places: u8) -> String {
    Fixed::new(x, places).unwrap().to_string()
}

/// The digits of a printed size, from its first that isn't 0 to its last, and the power of ten the
/// last one counts.
fn digits_and_power(text: &str) -> (u64, i32) {
    let (mantissa, exponent) = text.split_once('e').unwrap_or((text, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let significant = digits.trim_end_matches('0');
    let dropped = digits.len().strict_sub(significant.len());
    let power = exponent
        .parse::<i32>()
        .unwrap()
        .strict_sub(i32::try_from(fraction.len()).unwrap())
        .strict_add(i32::try_from(dropped).unwrap());
    (significant.parse().unwrap(), power)
}

/// Checks that `{x}` reads back as `x`, that no decimal with fewer digits does, and that of those
/// with as many digits it's the one nearest `x`, an even last digit deciding between two.
fn check_shortest(x: f64) {
    let text = shortest(x);
    let size = text.strip_prefix('-').unwrap_or(&text);
    assert_eq!(text.starts_with('-'), x < 0.0, "the sign of {text}");
    let reads_back = |digits: u64, power: i32| {
        read_literal(&format!("{digits}e{power}"))
            .is_ok_and(|value| value.to_bits() == x.abs().to_bits())
    };
    let read = read_literal(size).unwrap();
    assert_eq!(read.to_bits(), x.abs().to_bits(), "{text} reads back");

    let (digits, power) = digits_and_power(size);
    assert!(reads_back(digits, power), "the digits of {text}");
    // A decimal with fewer digits is also one with a single digit fewer, padded with zeros. If any
    // of those reads back, one of the two around `x` does. The range has one more on each side.
    let shorter = digits.strict_div(10);
    for candidate in shorter.saturating_sub(1)..=shorter.strict_add(2) {
        assert!(
            candidate == 0 || !reads_back(candidate, power.strict_add(1)),
            "{candidate}e{} is shorter than {text}",
            power.strict_add(1)
        );
    }
    // If a nearer decimal with as many digits exists, the neighbour on that side is nearer too.
    let exact = Exact::of(x).abs();
    let distance = |candidate: u64| {
        Exact::decimal(&candidate.to_string(), power)
            .minus(&exact)
            .abs()
    };
    for candidate in [digits.strict_sub(1), digits.strict_add(1)] {
        if reads_back(candidate, power) {
            let order = distance(digits).compare(&distance(candidate));
            assert!(
                order.is_lt() || (order.is_eq() && digits & 1 == 0),
                "{candidate}e{power} is nearer {x:e} than {text}"
            );
        }
    }
}

// ADR 0013, "Literals and printing": the digits of ECMAScript's `Number::toString`.
#[test]
fn shortest_digits_read_back_and_are_the_nearest() {
    for x in edges() {
        if x.is_finite() && x != 0.0 {
            check_shortest(x);
        }
    }
    // Powers of two have a nearer number below than above, the hard case for shortest digits.
    for field in 1..0x7FF_u64 {
        check_shortest(f64::from_bits(field << 52));
    }
    let mut random = Random::new(6);
    for _ in 0..4_000 {
        let x = random.number();
        if x != 0.0 {
            check_shortest(x);
        }
    }
}

// ADR 0013, "Literals and printing": plain digits from 10^-6 up to 10^21, an exponent elsewhere.
// The texts are what Node.js prints.
#[test]
fn shortest_has_ecmascripts_layout() {
    for (x, expected) in [
        (0.0, "0"),
        (-0.0, "0"),
        (14.0, "14"),
        (-1.0, "-1"),
        (0.1, "0.1"),
        (100.0, "100"),
        (120.0, "120"),
        (12.5, "12.5"),
        (1234.5678, "1234.5678"),
        (0.012, "0.012"),
        (0.000_001, "0.000001"),
        (-0.000_001_5, "-0.0000015"),
        (0.000_001_f64.next_down(), "9.999999999999997e-7"),
        (1e-7, "1e-7"),
        (-1.5e-7, "-1.5e-7"),
        (123_456_789_012_345_680.0, "123456789012345680"),
        (1e20, "100000000000000000000"),
        (1e21_f64.next_down(), "999999999999999900000"),
        (1e21, "1e+21"),
        (1.5e21, "1.5e+21"),
        (1e23, "1e+23"),
        (5e-324, "5e-324"),
        (f64::MIN_POSITIVE, "2.2250738585072014e-308"),
        (f64::MAX, "1.7976931348623157e+308"),
        (-f64::MAX, "-1.7976931348623157e+308"),
        // Two decimals of 17 digits are as near 2^-25, and the even one wins.
        (1.0 / 33_554_432.0, "2.9802322387695312e-8"),
        (5.684_341_886_080_802e-14, "5.684341886080802e-14"),
    ] {
        assert_eq!(shortest(x), expected, "{x:e}");
    }
}

// ADR 0013, "Literals and printing".
#[test]
fn fixed_places_examples() {
    for (x, places, expected) in [
        (0.0, 0, "0"),
        (-0.0, 2, "0.00"),
        (-0.001, 2, "0.00"),
        (-0.005, 2, "-0.01"),
        (-0.4, 0, "0"),
        (-0.5, 0, "-1"),
        (2.5, 0, "3"),
        (9.5, 0, "10"),
        (0.125, 2, "0.13"),
        (0.375, 2, "0.38"),
        (1.005, 2, "1.00"),
        (99.995, 2, "100.00"),
        (12.0, 3, "12.000"),
        (0.1, 20, "0.10000000000000000555"),
        (1e21, 0, "1000000000000000000000"),
        (1e23, 1, "99999999999999991611392.0"),
        (4_503_599_627_370_495.5, 0, "4503599627370496"),
        (-9_007_199_254_740_992.0, 1, "-9007199254740992.0"),
    ] {
        assert_eq!(fixed(x, places), expected, "{x:e} with {places} places");
    }
    let largest = fixed(f64::MAX, MAX_PLACES);
    assert_eq!(largest.len(), 309 + 1 + 20, "every digit of the largest");
    assert!(largest.starts_with("17976931348623157081"), "{largest}");
}

// ADR 0022: from 2^53 up a number is whole, and `core` prints every digit of it too.
#[test]
fn fixed_places_print_every_digit_of_a_huge_number() {
    let check = |x: f64| {
        for places in [0, 1, MAX_PLACES] {
            let decimals = usize::from(places);
            assert_eq!(fixed(x, places), format!("{x:.decimals$}"), "{x:e}");
        }
    };
    let powers = iter::successors(Some(TWO_53), |power| {
        Some(power * 2.0).filter(|next| next.is_finite())
    });
    for power in powers {
        // Up to all of its digits, and with the most to carry.
        for x in [power, power.next_up(), (power * 1.999).next_down()] {
            check(x);
            check(-x);
        }
    }
    for power in 16..=308 {
        let ten: f64 = format!("1e{power}").parse().unwrap();
        for x in [ten.next_down(), ten, ten.next_up()] {
            check(x);
        }
    }
    check(f64::MAX);
}

// ADR 0013: at most 20 places.
#[test]
fn fixed_takes_at_most_20_places() {
    assert!(Fixed::new(1.0, 20).is_some(), "20 places are fine");
    assert!(Fixed::new(1.0, 21).is_none(), "21 places are too many");
}

// ADR 0013: `na` prints as `na`.
#[test]
fn na_prints_as_na() {
    for x in FOREIGN.into_iter().chain([NA]) {
        assert_eq!(shortest(x), "na", "the shortest form");
        assert_eq!(fixed(x, 2), "na", "two places");
    }
}
