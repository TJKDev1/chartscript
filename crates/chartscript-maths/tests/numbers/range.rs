use chartscript_maths::{NA, RangeEnd, range_passes, range_value};

use crate::exact::{Exact, is_nearest};
use crate::samples::{FOREIGN, Random, TWO_53, edges};

/// Whether pass `pass` runs, in exact arithmetic.
fn runs(from: f64, to: f64, end: RangeEnd, pass: u32) -> bool {
    let order = Exact::of(from)
        .plus(&Exact::whole(pass))
        .compare(&Exact::of(to));
    order.is_lt() || (order.is_eq() && end == RangeEnd::Included)
}

/// Checks the count against the exact rule: its last pass runs, and the pass after it doesn't.
/// Passes only get further from the start, so that fixes the count.
fn check_passes(from: f64, to: f64) {
    for end in [RangeEnd::Excluded, RangeEnd::Included] {
        let passes = range_passes(from, to, end);
        if let Some(last) = passes.checked_sub(1) {
            assert!(
                runs(from, to, end, last),
                "{from:e} to {to:e}, {end:?}: {passes} passes are too many"
            );
        }
        assert!(
            passes == u32::MAX || !runs(from, to, end, passes),
            "{from:e} to {to:e}, {end:?}: {passes} passes are too few"
        );
    }
}

// ADR 0014, "Instructions": the number of `k` with `a + k < b`, or `a + k <= b`, exactly.
#[test]
fn passes_are_counted_exactly() {
    let finite: Vec<f64> = edges().into_iter().filter(|x| x.is_finite()).collect();
    for from in &finite {
        for to in &finite {
            check_passes(*from, *to);
        }
    }
    let mut random = Random::new(10);
    for _ in 0..2_000 {
        let from = random.number();
        check_passes(from, random.number());
        // Ends a whole number of steps away, or next to one, where rounding could miscount.
        let to = from + f64::from(random.below(1_000));
        for end in [to, to.next_up(), to.next_down()] {
            check_passes(from, end);
        }
    }
}

// LANGUAGE.md §7: `a..b` excludes `b`, and `a..=b` includes it.
#[test]
fn passes_examples() {
    for (from, to, excluded, included) in [
        (0.0, 3.0, 3, 4),
        (0.0, 0.0, 0, 1),
        (0.0, -0.0, 0, 1),
        (1.0, 0.0, 0, 0),
        (0.5, 3.0, 3, 3),
        (0.0, 2.5, 3, 3),
        // `1.1 - 0.1` rounds to 1, but 1.1 is a little more than 0.1 + 1.
        (0.1, 1.1, 2, 2),
        // `1 - 5e-324` rounds to 1, so the exact distance is a little less.
        (5e-324, 1.0, 1, 1),
        (-5e-324, 1.0, 2, 2),
        (-5e-324, 5e-324, 1, 1),
        (TWO_53, TWO_53 + 4.0, 4, 5),
        (f64::MAX, f64::MAX, 0, 1),
        (0.0, 4_294_967_293.0, 4_294_967_293, 4_294_967_294),
        (0.0, 4_294_967_294.0, 4_294_967_294, u32::MAX),
        (0.0, 4_294_967_295.0, u32::MAX, u32::MAX),
        (0.0, 4_294_967_296.0, u32::MAX, u32::MAX),
        (0.0, 1e300, u32::MAX, u32::MAX),
        (-f64::MAX, f64::MAX, u32::MAX, u32::MAX),
        (f64::MAX, -f64::MAX, 0, 0),
    ] {
        assert_eq!(
            range_passes(from, to, RangeEnd::Excluded),
            excluded,
            "{from:e}..{to:e}"
        );
        assert_eq!(
            range_passes(from, to, RangeEnd::Included),
            included,
            "{from:e}..={to:e}"
        );
    }
}

// LANGUAGE.md §7: a bound that is `na` runs the loop zero times.
#[test]
fn an_na_bound_gives_no_passes() {
    let nans = FOREIGN.into_iter().filter(|x| x.is_nan()).chain([NA]);
    for na in nans {
        for end in [RangeEnd::Excluded, RangeEnd::Included] {
            for (from, to) in [(na, 1.0), (0.0, na), (na, na)] {
                assert_eq!(range_passes(from, to, end), 0, "{from} to {to}, {end:?}");
            }
        }
    }
}

// ADR 0014, "Instructions": pass `k` gets `a + k`, rounded to the nearest number.
#[test]
fn a_pass_gets_the_start_plus_its_number_rounded_once() {
    let mut random = Random::new(11);
    for _ in 0..1_000 {
        let from = random.number();
        let pass = random.below(u32::MAX);
        let exact = Exact::of(from).plus(&Exact::whole(pass));
        let value = range_value(from, pass);
        assert!(is_nearest(&exact, value), "pass {pass} from {from:e}");
    }
    // Where `i + 1` rounds back to `i`, the passes still end.
    let values: Vec<f64> = (0..5).map(|pass| range_value(TWO_53, pass)).collect();
    let expected = [0.0, 0.0, 2.0, 4.0, 4.0].map(|step| TWO_53 + step);
    assert_eq!(values, expected, "2^53 to 2^53 + 4");
    assert_eq!(range_value(NA, 3).to_bits(), NA.to_bits(), "from na");
}
