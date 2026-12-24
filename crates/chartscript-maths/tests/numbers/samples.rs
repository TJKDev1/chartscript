//! The numbers the tests run on.

use chartscript_maths::NA;

/// Values from outside a script that aren't numbers: infinities, and NaNs with other bits than
/// `na`'s.
pub(crate) const FOREIGN: [f64; 5] = [
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::from_bits(0xFFF8_0000_0000_0000),
    f64::from_bits(0x7FF0_0000_0000_0001),
    f64::from_bits(0xFFFF_FFFF_FFFF_FFFF),
];

/// 2^53, from where on every number is even.
pub(crate) const TWO_53: f64 = 9_007_199_254_740_992.0;

/// Numbers at the edges of the format and of rounding, with both signs, and `na`.
pub(crate) fn edges() -> Vec<f64> {
    let sizes = [
        0.0,
        5e-324,
        f64::MIN_POSITIVE.next_down(),
        f64::MIN_POSITIVE,
        1e-7,
        0.000_001,
        0.1,
        0.5_f64.next_down(),
        0.5,
        1.0_f64.next_down(),
        1.0,
        1.5,
        2.5,
        3.0,
        7.0,
        TWO_53 / 4.0 + 0.5,
        TWO_53 / 2.0 - 0.5,
        TWO_53 / 2.0,
        TWO_53 / 2.0 + 1.0,
        TWO_53 - 1.0,
        TWO_53,
        TWO_53 + 2.0,
        1e21,
        1e23,
        f64::MAX.next_down(),
        f64::MAX,
    ];
    sizes
        .into_iter()
        .flat_map(|size| [size, -size])
        .chain([NA])
        .collect()
}

/// A stream of numbers that's the same on every run and machine (`SplitMix64`).
#[derive(Debug)]
pub(crate) struct Random(u64);

impl Random {
    pub(crate) const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub(crate) fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// A whole number below `end`.
    pub(crate) fn below(&mut self, end: u32) -> u32 {
        u32::try_from(self.bits().strict_rem(u64::from(end))).unwrap()
    }

    /// A finite number: any bits, an everyday size, a price in cents, or a whole number of halves,
    /// quarters and so on, which are the numbers that can lie halfway between two decimals.
    pub(crate) fn number(&mut self) -> f64 {
        let size = match self.below(4) {
            0 => self.any_size(),
            // From 2^-30 up to 2^60.
            1 => self.with_exponent_field(1023 - 30, 90),
            2 => f64::from(self.below(100_000_000)) / 100.0,
            _ => {
                let halvings = self.below(24);
                f64::from(self.below(u32::MAX)) / f64::from(1_u32 << halvings)
            }
        };
        if self.bits() & 1 == 0 { size } else { -size }
    }

    /// A finite number of any size, 0 or more.
    pub(crate) fn any_size(&mut self) -> f64 {
        self.with_exponent_field(0, 0x7FF)
    }

    /// A number whose exponent field is one of the `count` from `first`.
    pub(crate) fn with_exponent_field(&mut self, first: u32, count: u32) -> f64 {
        let field = u64::from(first.strict_add(self.below(count)));
        f64::from_bits((field << 52) | (self.bits() >> 12))
    }
}

/// The cases in `text`, each a line with the bits of `N` numbers as `0x3FF0000000000000`: the inputs and the
/// result.
pub(crate) fn cases_in<const N: usize>(text: &str) -> Vec<[f64; N]> {
    let number = |bits: &str| {
        let digits = bits.strip_prefix("0x").unwrap();
        f64::from_bits(u64::from_str_radix(digits, 16).unwrap())
    };
    text.lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let numbers: Vec<f64> = line.split(' ').map(number).collect();
            numbers.try_into().unwrap()
        })
        .collect()
}
