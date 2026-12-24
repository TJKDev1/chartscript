use chartscript_maths::{
    Fixed, RangeEnd, Shortest, abs, add, ceil, clamp, divide, equal, exp, finite_or_na, floor,
    less, less_or_equal, log, max, min, multiply, negate, pow, range_passes, range_value,
    read_literal, remainder, round, sqrt, subtract, whole_index,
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
        pow(a, b),
        remainder(a, b),
        min(a, b),
        max(a, b),
        clamp(a, b, 100.0),
        negate(a),
        abs(a),
        finite_or_na(a),
        floor(a),
        ceil(a),
        sqrt(a),
        exp(a),
        log(a),
        round(a, f64::from(places)),
        range_value(a, u32::from(places)),
    ] {
        digest.number(result);
    }
    for holds in [equal(a, b), less(a, b), less_or_equal(a, b)] {
        digest.bytes(&[u8::from(holds)]);
    }
    // `u32::MAX` is an index of its own, so `None` is written as a byte before it.
    let index = whole_index(a);
    digest.bytes(&[u8::from(index.is_some())]);
    digest.bytes(&index.unwrap_or(0).to_le_bytes());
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
//
// If only some targets fail, their results differ: that's a bug. If all fail, a result changed. Put
// the new hash here only if that change is meant, because it changes what scripts give (ADR 0016).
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
    assert_eq!(digest.0, 0x9F4A_0D39_F657_2F97, "the hash of every result");
}
