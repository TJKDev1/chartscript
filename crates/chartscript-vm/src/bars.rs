//! The bars a script runs on, and what it reads of them (BUILTINS.md §4).

use achart_indicator_maths::Bar;
use chartscript_maths::{NA, add, divide, finite_or_na, multiply};

use crate::kernels::unless_na;
use crate::program::BarField;

/// The columns of the chart's bars, oldest first, which a host lends for a run.
///
/// There are as many bars as the longest column has rows. A price or a volume that's missing is NaN,
/// and so counts as `na`, as an infinity does. A column may end before the others, or stay empty:
/// what isn't there is `na` too.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bars<'a> {
    /// The first price of each bar.
    pub open: &'a [f64],
    /// The highest price.
    pub high: &'a [f64],
    /// The lowest price.
    pub low: &'a [f64],
    /// The last price.
    pub close: &'a [f64],
    /// The volume.
    pub volume: &'a [f64],
    /// When each bar opened, in nanoseconds since 1970 UTC.
    pub time: &'a [i64],
}

impl Bars<'_> {
    /// How many bars there are.
    pub(crate) fn rows(&self) -> usize {
        [self.open, self.high, self.low, self.close, self.volume]
            .map(<[f64]>::len)
            .into_iter()
            .fold(self.time.len(), usize::max)
    }

    /// The number `field` is on the bar `row`. `is_closed` is a bool, which the machine works out, so
    /// here it gives `na`.
    pub(crate) fn num(&self, field: BarField, row: usize) -> f64 {
        let price = |column: &[f64]| column.get(row).copied().map_or(NA, finite_or_na);
        match field {
            BarField::Open => price(self.open),
            BarField::High => price(self.high),
            BarField::Low => price(self.low),
            BarField::Close => price(self.close),
            BarField::Volume => price(self.volume),
            BarField::Hl2 => divide(add(price(self.high), price(self.low)), 2.0),
            BarField::Hlc3 => {
                let sum = add(add(price(self.high), price(self.low)), price(self.close));
                divide(sum, 3.0)
            }
            BarField::Ohlc4 => {
                let first = add(price(self.open), price(self.high));
                divide(add(add(first, price(self.low)), price(self.close)), 4.0)
            }
            BarField::Time => self.time.get(row).copied().map_or(NA, milliseconds),
            BarField::BarIndex => i64::try_from(row).map_or(NA, whole_number),
            BarField::IsClosed => NA,
        }
    }

    /// The bar `row` as a kernel takes it.
    pub(crate) fn whole(&self, row: usize) -> Bar {
        let price = |field| unless_na(self.num(field, row));
        Bar {
            open: price(BarField::Open),
            high: price(BarField::High),
            low: price(BarField::Low),
            close: price(BarField::Close),
            volume: price(BarField::Volume),
        }
    }
}

/// `nanoseconds` in milliseconds, rounded down, which is always exact (ADR 0013).
fn milliseconds(nanoseconds: i64) -> f64 {
    const IN_A_MILLISECOND: i64 = 1_000_000;
    nanoseconds
        .checked_div_euclid(IN_A_MILLISECOND)
        .map_or(NA, whole_number)
}

/// `number` as a script's number, exact within 2^53 of 0. `as` isn't allowed and `f64` has no
/// `From<i64>`, so it's put together from its upper and lower 32 bits.
fn whole_number(number: i64) -> f64 {
    const TWO_TO_THE_32: f64 = 4_294_967_296.0;
    let high = i32::try_from(number >> 32);
    let low = u32::try_from(number & i64::from(u32::MAX));
    let halves = high.ok().zip(low.ok());
    halves.map_or(NA, |(top, bottom)| {
        add(multiply(f64::from(top), TWO_TO_THE_32), f64::from(bottom))
    })
}

#[cfg(test)]
mod tests {
    use chartscript_maths::NA;

    use super::{Bars, whole_number};
    use crate::program::BarField;

    // BUILTINS.md §4.
    #[test]
    fn each_field_of_a_bar() {
        let bars = Bars {
            open: &[1.0, 10.0],
            high: &[4.0, 16.0],
            low: &[0.5, 8.0],
            close: &[2.0, 14.0],
            volume: &[100.0],
            time: &[-1, 1_700_000_000_123_999_999],
        };
        for (field, expected) in [
            (BarField::Open, 10.0),
            (BarField::High, 16.0),
            (BarField::Low, 8.0),
            (BarField::Close, 14.0),
            (BarField::Volume, NA),
            (BarField::Hl2, 12.0),
            (BarField::Hlc3, 38.0 / 3.0),
            (BarField::Ohlc4, 12.0),
            (BarField::Time, 1_700_000_000_123.0),
            (BarField::BarIndex, 1.0),
        ] {
            let value = bars.num(field, 1);
            assert_eq!(value.to_bits(), expected.to_bits(), "{field:?}");
            assert!(
                bars.num(field, 2).is_nan() || field == BarField::BarIndex,
                "{field:?} past them"
            );
        }
        let before_1970 = bars.num(BarField::Time, 0);
        assert_eq!(before_1970.to_bits(), (-1.0_f64).to_bits(), "rounded down");
    }

    #[test]
    fn the_longest_column_says_how_many_bars_there_are() {
        let rows = |bars: Bars<'_>| bars.rows();
        assert_eq!(rows(Bars::default()), 0, "no bars");
        let (one, two) = ([1.0], [1.0, 2.0]);
        let all = Bars {
            open: &one,
            high: &one,
            low: &one,
            close: &one,
            volume: &one,
            time: &[0],
        };
        assert_eq!(rows(all), 1, "one of each");
        for longer in [
            Bars { open: &two, ..all },
            Bars { high: &two, ..all },
            Bars { low: &two, ..all },
            Bars { close: &two, ..all },
            Bars {
                volume: &two,
                ..all
            },
            Bars {
                time: &[0, 1],
                ..all
            },
        ] {
            assert_eq!(rows(longer), 2, "{longer:?}");
        }
    }

    // ADR 0013: a NaN or an infinity in a column reads as `na`.
    #[test]
    fn a_price_that_is_no_number_is_na() {
        let foreign = [f64::INFINITY, f64::NEG_INFINITY, -f64::NAN];
        let bars = Bars {
            close: &foreign,
            ..Bars::default()
        };
        for row in 0..foreign.len() {
            assert_eq!(
                bars.num(BarField::Close, row).to_bits(),
                NA.to_bits(),
                "row {row}"
            );
        }
    }

    #[test]
    fn whole_numbers_are_exact() {
        for (number, expected) in [
            (0, 0.0),
            (-1, -1.0),
            (4_294_967_296, 4_294_967_296.0),
            (9_007_199_254_740_991, 9_007_199_254_740_991.0),
            (-9_007_199_254_740_991, -9_007_199_254_740_991.0),
        ] {
            let found = whole_number(number);
            assert_eq!(found.to_bits(), f64::to_bits(expected), "{number}");
        }
    }
}
