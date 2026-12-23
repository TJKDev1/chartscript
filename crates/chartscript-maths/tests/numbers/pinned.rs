use chartscript_maths::{
    Fixed, RangeEnd, Shortest, abs, add, ceil, clamp, divide, floor, max, min, multiply, negate,
    range_passes, range_value, read_literal, remainder, round, sqrt, subtract,
};

use crate::samples::{FOREIGN, Random, edges};

/// A hash of every result, in order (64-bit FNV-1a).
struct Digest(u64);

impl Digest {
    fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01B3);
        }
    }

    fn number(&mut self, x: f64) {
        self.bytes(&x.to_bits().to_le_bytes());
    }
}

/// Adds the result of every function on `a` and `b`.
fn add_results(digest: &mut Digest, a: f64, b: f64, places: u8) {
    for result in [
        add(a, b),
        subtract(a, b),
        multiply(a, b),
        divide(a, b),
        remainder(a, b),
        min(a, b),
        max(a, b),
        clamp(a, b, 100.0),
        negate(a),
        abs(a),
        floor(a),
        ceil(a),
        sqrt(a),
        round(a, f64::from(places)),
        range_value(a, u32::from(places)),
    ] {
        digest.number(result);
    }
    for end in [RangeEnd::Excluded, RangeEnd::Included] {
        digest.bytes(&range_passes(a, b, end).to_le_bytes());
    }
    let text = Shortest::new(a).to_string();
    digest.bytes(text.as_bytes());
    digest.bytes(Fixed::new(a, places).unwrap().to_string().as_bytes());
    if let Ok(value) = read_literal(&format!("{text}%")) {
        digest.number(value);
    }
}

// LANGUAGE.md §1 and ADR 0013: the same bits on every machine. This runs on x86-64, AArch64 and
// WASM, and a change to any result, on one of them or on all, changes the hash.
#[test]
fn every_result_has_the_same_bits_everywhere() {
    let mut digest = Digest(0xCBF2_9CE4_8422_2325);
    let values: Vec<f64> = edges().into_iter().chain(FOREIGN).collect();
    for a in &values {
        for b in &values {
            add_results(&mut digest, *a, *b, 2);
        }
    }
    let mut random = Random::new(12);
    for _ in 0..20_000 {
        let places = u8::try_from(random.below(21)).unwrap();
        add_results(&mut digest, random.number(), random.number(), places);
    }
    assert_eq!(digest.0, 0x1877_B498_8009_2B0D, "the hash of every result");
}
