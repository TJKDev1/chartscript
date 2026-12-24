//! What a kernel gets and gives on a bar, as the engine's types and as the VM's.

use achart_indicator_maths::{
    AdxOutput, BandsOutput, Bar, CrossInput, HeikinAshiOutput, IchimokuOutput, KeltnerInput,
    MacdOutput, Side as TrendSide, StochOutput, SupertrendOutput, VwmaInput,
};
use chartscript_maths::NA;

use crate::settings::Side;

/// The most numbers a kernel gives: `ichimoku`'s five.
const MOST_RESULTS: usize = 5;

/// What a kernel gets on a bar: its arguments, and the bar itself. What's past those of [`KernelKind::args`] is
/// `na` and 0.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Given {
    pub(crate) nums: [f64; 2],
    pub(crate) word: u32,
    pub(crate) bar: Bar,
}

/// What a kernel gives on a bar. What's past those of [`KernelKind::results`] means nothing.
///
/// A record's fields go in the order of their names, not of BUILTINS.md: `macd` gives `hist`, `macd`,
/// `signal`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Results {
    pub(crate) nums: [f64; MOST_RESULTS],
    pub(crate) word: u32,
}

impl From<Given> for Option<f64> {
    fn from(given: Given) -> Self {
        let [number, _] = given.nums;
        unless_na(number)
    }
}

impl From<Given> for bool {
    fn from(given: Given) -> Self {
        given.word != 0
    }
}

impl From<Given> for Bar {
    fn from(given: Given) -> Self {
        given.bar
    }
}

impl From<Given> for CrossInput {
    fn from(given: Given) -> Self {
        let [a, b] = given.nums.map(unless_na);
        Self { a, b }
    }
}

impl From<Given> for VwmaInput {
    fn from(given: Given) -> Self {
        Self {
            src: given.into(),
            volume: given.bar.volume,
        }
    }
}

impl From<Given> for KeltnerInput {
    fn from(given: Given) -> Self {
        Self {
            src: given.into(),
            bar: given.bar,
        }
    }
}

impl From<Option<f64>> for Results {
    fn from(number: Option<f64>) -> Self {
        numbers([number])
    }
}

impl From<bool> for Results {
    fn from(holds: bool) -> Self {
        Self {
            word: u32::from(holds),
            ..numbers([])
        }
    }
}

impl From<StochOutput> for Results {
    fn from(StochOutput { d, k }: StochOutput) -> Self {
        numbers([d, k])
    }
}

impl From<MacdOutput> for Results {
    fn from(MacdOutput { hist, macd, signal }: MacdOutput) -> Self {
        numbers([hist, macd, signal])
    }
}

impl From<BandsOutput> for Results {
    fn from(BandsOutput { lower, mid, upper }: BandsOutput) -> Self {
        numbers([lower, mid, upper])
    }
}

impl From<AdxOutput> for Results {
    fn from(AdxOutput { adx, minus, plus }: AdxOutput) -> Self {
        numbers([adx, minus, plus])
    }
}

impl From<SupertrendOutput> for Results {
    fn from(SupertrendOutput { line, side }: SupertrendOutput) -> Self {
        let side_word = match side {
            TrendSide::Flat => Side::Flat,
            TrendSide::Long => Side::Long,
            TrendSide::Short => Side::Short,
        }
        .word();
        Self {
            word: side_word,
            ..numbers([line])
        }
    }
}

impl From<IchimokuOutput> for Results {
    fn from(
        IchimokuOutput {
            base,
            conversion,
            lagging,
            span_a,
            span_b,
        }: IchimokuOutput,
    ) -> Self {
        numbers([base, conversion, lagging, span_a, span_b])
    }
}

impl From<HeikinAshiOutput> for Results {
    fn from(
        HeikinAshiOutput {
            close,
            high,
            low,
            open,
        }: HeikinAshiOutput,
    ) -> Self {
        numbers([close, high, low, open])
    }
}

/// A script's number as a kernel takes it: `None` is `na`.
pub(crate) fn unless_na(number: f64) -> Option<f64> {
    Some(number).filter(|known| !known.is_nan())
}

/// These numbers, and no word. A record's are in the order of its fields' names.
fn numbers<const N: usize>(found: [Option<f64>; N]) -> Results {
    let mut nums = [NA; MOST_RESULTS];
    for (place, number) in nums.iter_mut().zip(found) {
        *place = number.unwrap_or(NA);
    }
    Results { nums, word: 0 }
}
