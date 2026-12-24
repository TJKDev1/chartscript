use chartscript_maths::{NA, exp, log, pow, sqrt};

use crate::samples::{FOREIGN, Random, cases_in, edges};

// ADR 0013, "Operations": `pow` gives the number nearest the exact result, and of two as near the one with an
// even last bit.
#[test]
fn hard_inputs_are_rounded_correctly() {
    let cases = cases_in(include_str!("pow.txt"));
    assert_eq!(cases.len(), 3_855, "every line is a case");
    for [x, y, result] in cases {
        assert_eq!(pow(x, y).to_bits(), result.to_bits(), "pow({x:e}, {y:e})");
    }
}

// Near an `x` of 1 the error of the quick logarithm is larger than elsewhere. With the smaller one these would come
// out wrong. They were found at random.
#[test]
fn hard_inputs_near_one_are_rounded_correctly() {
    for [x, y, result] in [
        [
            0x3FEF_E067_4C55_EDDA,
            0xC0F0_2F8F_8C21_262C,
            0x5708_9927_5E9F_CC1B,
        ],
        [
            0x3FEF_E153_78FD_340E,
            0x40E7_A545_C8E5_C9A5,
            0x2F8E_1655_9FAD_F63E,
        ],
        [
            0x3FEF_E337_7A83_9536,
            0x40F4_474E_D1A1_9489,
            0x2592_A338_FB8A_BB86,
        ],
        [
            0x3FEF_E283_0741_A933,
            0xC0EE_75B7_278B_6358,
            0x5437_5105_6A66_E07F,
        ],
        [
            0x3FF0_0F04_55D1_6B1A,
            0x40F2_D0E9_4A87_C2BD,
            0x595D_E4ED_8D6D_CFA0,
        ],
        [
            0x3FF0_0CD4_835F_9BDF,
            0xC0F6_F328_3E2B_C397,
            0x256D_1BA1_13CD_AFA6,
        ],
        [
            0x3FF0_0BD3_D858_DD00,
            0xC0F4_BE72_CD00_4A74,
            0x29D7_5B57_0CBA_7F44,
        ],
        [
            0x3FF0_0FEA_11C0_CD2A,
            0x40EE_7805_5ACE_F8AE,
            0x55C1_1DBA_3999_6333,
        ],
    ] {
        check(f64::from_bits(x), f64::from_bits(y), f64::from_bits(result));
    }
}

// ADR 0013: `na` comes first, where IEEE 754's `pow` gives 1 for `pow(na, 0)` and `pow(1, na)`.
#[test]
fn na_comes_first() {
    for foreign in FOREIGN.into_iter().chain([NA]) {
        for number in edges() {
            assert_eq!(
                pow(foreign, number).to_bits(),
                NA.to_bits(),
                "pow({foreign}, {number})"
            );
            assert_eq!(
                pow(number, foreign).to_bits(),
                NA.to_bits(),
                "pow({number}, {foreign})"
            );
        }
    }
}

#[track_caller]
fn check(x: f64, y: f64, result: f64) {
    let found = pow(x, y);
    assert_eq!(
        found.to_bits(),
        result.to_bits(),
        "pow({x:e}, {y:e}): {found:e}"
    );
}

#[test]
fn special_cases() {
    for (x, y, result) in [
        // Anything to the power 0 is 1.
        (0.0, 0.0, 1.0),
        (-0.0, -0.0, 1.0),
        (-2.5, 0.0, 1.0),
        (f64::MAX, -0.0, 1.0),
        // 1 to any power is 1, and -1 to a whole one is 1 or -1.
        (1.0, 1e300, 1.0),
        (1.0, -5e-324, 1.0),
        (-1.0, 3.0, -1.0),
        (-1.0, 1e300, 1.0),
        (-1.0, 9_007_199_254_740_991.0, -1.0),
        (-1.0, 0.5, NA),
        // 0 keeps its sign for an odd power, and has no result for one below 0.
        (0.0, 0.5, 0.0),
        (-0.0, 0.5, 0.0),
        (-0.0, 2.0, 0.0),
        (-0.0, 3.0, -0.0),
        (0.0, -1.0, NA),
        (-0.0, -2.0, NA),
        // Below 0 only whole powers have one.
        (-2.0, 3.0, -8.0),
        (-2.0, 4.0, 16.0),
        (-2.0, -3.0, -0.125),
        (-8.0, 1.0 / 3.0, NA),
        (-2.5, 1e300, NA),
        (-0.5, 1e300, 0.0),
        // Past the largest number, up to it, down to the smallest, and past that.
        (2.0, 1_024.0, NA),
        (-2.0, 1_025.0, NA),
        (f64::MAX, 1.0, f64::MAX),
        (2.0, -1_074.0, 5e-324),
        (-2.0, -1_073.0, -1e-323),
        (2.0, -1_075.0, 0.0),
        (-2.0, -1_075.0, -0.0),
        (1e-300, 1e10, 0.0),
        (1e300, 1e300, NA),
        // Exact ones.
        (3.0, 33.0, 5_559_060_566_555_523.0),
        (10.0, 22.0, 1e22),
        (1.5, 2.0, 2.25),
        (81.0, 0.25, 3.0),
        // (2^27 - 1)^2 is exactly halfway between two numbers.
        (134_217_727.0, 2.0, 18_014_398_241_046_528.0),
    ] {
        check(x, y, result);
    }
}

// `pow` knows these results without a logarithm.
#[test]
fn very_small_and_very_large_powers() {
    /// 2^-64
    const TINY: f64 = f64::from_bits(0x3BF0_0000_0000_0000);
    /// 2^64
    const HUGE: f64 = f64::from_bits(0x43F0_0000_0000_0000);

    for (x, y, result) in [
        // A `y` so small that the result is 1, up to the largest that `pow` tells at once, and the next.
        (2.0, 1e-300, 1.0),
        (5e-324, TINY, 1.0),
        (f64::MAX, -TINY, 1.0),
        (5e-324, TINY.next_up(), 1.0),
        (-3.0, TINY, NA),
        // One so large that nothing is left between 0 and too large, from the smallest such `y` on.
        (1.0_f64.next_up(), HUGE, NA),
        (1.0_f64.next_down(), HUGE, 0.0),
        (1.0_f64.next_up(), -HUGE, 0.0),
        (1.0_f64.next_down(), -1e300, NA),
        (-1.0_f64.next_up(), 1e300, NA),
        // And one just below that, where something is.
        (
            1.0_f64.next_down(),
            HUGE / 65_536.0,
            0.969_233_234_476_344_1,
        ),
    ] {
        check(x, y, result);
    }
}

// Where the language has another way to work a power out that's exact or correctly rounded too.
#[test]
fn it_agrees_with_the_other_functions() {
    let mut random = Random::new(93);
    for _ in 0..20_000 {
        let x = random.any_size();
        assert_eq!(pow(x, 1.0).to_bits(), x.to_bits(), "{x:e}^1");
        assert_eq!(pow(x, 0.5).to_bits(), sqrt(x).to_bits(), "{x:e}^0.5");
        let small = random.with_exponent_field(1023 - 300, 600);
        assert_eq!(
            pow(small, 2.0).to_bits(),
            (small * small).to_bits(),
            "{small:e}^2"
        );
        assert_eq!(
            pow(-small, 2.0).to_bits(),
            (small * small).to_bits(),
            "(-{small:e})^2"
        );
        assert_eq!(
            pow(small, -1.0).to_bits(),
            (1.0 / small).to_bits(),
            "{small:e}^-1"
        );
        let y = f64::from(random.below(2_000)) / 1_000.0 - 1.0;
        let about = exp(y * log(small));
        assert!((pow(small, y) / about - 1.0).abs() < 1e-12, "{small:e}^{y}");
    }
}
