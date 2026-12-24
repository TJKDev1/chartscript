//! The indicators of the evaluator. The engine's kernels work them out, on every bar so far each time.
//! `value_when` has no kernel, so it's worked out from its arguments on those bars.

extern crate alloc;

use alloc::collections::BTreeMap;

use achart_indicator_maths::{
    Adx, Atr, BandsOutput, Bar, BarsSince, Bbands, Cci, Change, Cross, CrossInput, Crossover,
    Crossunder, Donchian, Ema, Falling, HeikinAshi, Highest, Hma, Ichimoku, Indicator, Keltner,
    KeltnerInput, Linreg, Lowest, MAX_LENGTH, Macd, Mfi, PivotHigh, PivotLow, Rising, Rma, Roc,
    Rsi, Side as TrendSide, Sma, Stdev, Stoch, Sum, Supertrend, Vwma, VwmaInput, Wma,
};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode as _, CallSuffix};
use chartscript_vm::Side;

use super::{Frame, Reference, Value, finite, known, same_number};

/// What BUILTINS.md §4 and §6 to §10 say of an indicator.
pub(super) struct Described {
    /// How many arguments can change from bar to bar. They come first.
    values: usize,
    /// Its lengths, each with its default, or 0 if a call has to give it.
    lengths: &'static [(&'static str, u32)],
    /// How many of those, from the first on, cost extra (BUILTINS.md §2, "Fuel").
    paid: usize,
    /// The default of its `mult` or `factor`.
    multiple: Option<f64>,
}

/// What the docs say of the indicator `name`, or `None` if it isn't one.
pub(super) fn described(name: &str) -> Option<Described> {
    let about = |values, lengths, paid| Described {
        values,
        lengths,
        paid,
        multiple: None,
    };
    let with_multiple = |found: Described, default| Described {
        multiple: Some(default),
        ..found
    };
    Some(match name {
        "sma" | "wma" | "vwma" | "hma" | "roc" | "stdev" | "highest" | "lowest" | "sum"
        | "rising" | "falling" => about(1, &[("length", 0)], 1),
        "ema" | "rma" | "rsi" => about(1, &[("length", 0)], 0),
        "atr" => about(0, &[("length", 0)], 0),
        "stoch" => about(0, &[("length", 14), ("k", 1), ("d", 3)], 3),
        "macd" => about(1, &[("fast", 12), ("slow", 26), ("signal", 9)], 0),
        "cci" => about(1, &[("length", 20)], 1),
        "mfi" => about(0, &[("length", 14)], 1),
        "bbands" => with_multiple(about(1, &[("length", 20)], 1), 2.0),
        "keltner" => with_multiple(about(1, &[("length", 20), ("atr_length", 10)], 0), 2.0),
        "supertrend" => with_multiple(about(0, &[("atr_length", 10)], 0), 3.0),
        "donchian" => about(0, &[("length", 20)], 1),
        "adx" => about(0, &[("length", 14), ("smoothing", 14)], 0),
        "ichimoku" => {
            let lengths = &[
                ("conversion", 9),
                ("base", 26),
                ("span_b", 52),
                ("shift", 26),
            ];
            about(0, lengths, 3)
        }
        "change" => about(1, &[("length", 1)], 1),
        "linreg" => about(1, &[("length", 0), ("offset", 0)], 1),
        "pivot_high" | "pivot_low" => about(1, &[("left", 5), ("right", 5)], 2),
        "heikin_ashi" => about(0, &[], 0),
        "bars_since" => about(1, &[], 0),
        // It copies the `src` it gives, which `indicator` pays for.
        "value_when" => about(2, &[("occurrence", 0)], 0),
        "crossover" | "crossunder" | "cross" => about(2, &[], 0),
        _ => return None,
    })
}

/// The arguments of a call, with the defaults of those it leaves out. What it leaves out of `values` is
/// missing.
struct Arguments {
    /// Those that can change from bar to bar.
    values: Vec<Value>,
    lengths: Vec<u32>,
    /// `mult` or `factor`, `na` for an indicator without one.
    multiple: f64,
}

/// Sorts the arguments `args` of an indicator.
fn split_arguments(about: &Described, args: Vec<(Option<String>, Value)>) -> Arguments {
    let mut found = Arguments {
        values: Vec::new(),
        lengths: about.lengths.iter().map(|(_, default)| *default).collect(),
        multiple: about.multiple.unwrap_or(f64::NAN),
    };
    for (place, (param, value)) in args.into_iter().enumerate() {
        let length = match param.as_deref() {
            Some("mult" | "factor") => {
                found.multiple = value.num();
                continue;
            }
            Some("src") => None,
            Some(name) => Some(
                about
                    .lengths
                    .iter()
                    .position(|(known, _)| *known == name)
                    .unwrap(),
            ),
            None => place.checked_sub(about.values),
        };
        match length {
            Some(index) => found.lengths[index] = whole(value.num()),
            None => found.values.push(value),
        }
    }
    found
}

/// What `kernel` gives for the last of `inputs`, after all of those before it.
fn last_of<K: Indicator>(mut kernel: K, inputs: impl Iterator<Item = K::Input>) -> K::Output {
    inputs.map(|input| kernel.push(input)).last().unwrap()
}

/// The length `number`.
fn whole(number: f64) -> u32 {
    (0..=MAX_LENGTH)
        .find(|length| same_number(f64::from(*length), number))
        .unwrap()
}

impl<'a> Reference<'a> {
    /// The value of the indicator `name` on this bar, from its arguments on every bar so far. A new kernel of
    /// the engine goes through all of them, so nothing here depends on what the last run left.
    pub(super) fn indicator(
        &mut self,
        (name, call): (&str, CallSuffix<'a>),
        args: Vec<(Option<String>, Value)>,
        at: Span,
        frame: &Frame,
    ) -> Value {
        let path = format!("{}>{}", frame.pass_path, call.syntax().id().get());
        let bar = |column: &[f64], row: usize| column.get(row).copied().and_then(known);
        let bars = (0..=self.row).map(|row| Bar {
            open: bar(self.bars.open, row),
            high: bar(self.bars.high, row),
            low: bar(self.bars.low, row),
            close: bar(self.bars.close, row),
            volume: bar(self.bars.volume, row),
        });
        let about = described(name).unwrap();
        let Arguments {
            mut values,
            lengths,
            multiple,
        } = split_arguments(&about, args);
        // `cci`'s `src` is `hlc3` unless the call gives one.
        if name == "cci" && values.is_empty() {
            let prices =
                [self.bars.high, self.bars.low, self.bars.close].map(|column| column[self.row]);
            values.push(Value::Num(finite(prices.iter().sum::<f64>() / 3.0)));
        }
        let mut given = self.arguments.get(&path).cloned().unwrap_or_default();
        given.push(values.clone());
        if self.looking.is_none() {
            self.arguments_now.insert(path, values);
        }
        self.pay(lengths.iter().take(about.paid).sum(), at);
        let number_at = |place: usize| {
            let on_bars = given.iter();
            on_bars.map(move |on_bar| on_bar.get(place).and_then(|value| known(value.num())))
        };
        let first = || number_at(0);
        let pairs = || {
            number_at(0)
                .zip(number_at(1))
                .map(|(a, b)| CrossInput { a, b })
        };
        let number = |found: Option<f64>| Value::Num(found.unwrap_or(f64::NAN));
        let record = |fields: &[(&str, Option<f64>)]| {
            let named = fields
                .iter()
                .map(|(field, value)| ((*field).to_owned(), number(*value)));
            Value::Record(named.collect())
        };
        let bands = |found: BandsOutput| {
            record(&[
                ("upper", found.upper),
                ("mid", found.mid),
                ("lower", found.lower),
            ])
        };
        let length = |place: usize| lengths[place];
        match name {
            "sma" => number(last_of(Sma::new(length(0)).unwrap(), first())),
            "ema" => number(last_of(Ema::new(length(0)).unwrap(), first())),
            "rma" => number(last_of(Rma::new(length(0)).unwrap(), first())),
            "wma" => number(last_of(Wma::new(length(0)).unwrap(), first())),
            "hma" => number(last_of(Hma::new(length(0)).unwrap(), first())),
            "vwma" => {
                let weighted = first().zip(bars).map(|(src, on_bar)| VwmaInput {
                    src,
                    volume: on_bar.volume,
                });
                number(last_of(Vwma::new(length(0)).unwrap(), weighted))
            }
            "rsi" => number(last_of(Rsi::new(length(0)).unwrap(), first())),
            "stoch" => {
                let kernel = Stoch::new(length(0), length(1), length(2)).unwrap();
                let found = last_of(kernel, bars);
                record(&[("k", found.k), ("d", found.d)])
            }
            "macd" => {
                let kernel = Macd::new(length(0), length(1), length(2)).unwrap();
                let found = last_of(kernel, first());
                record(&[
                    ("macd", found.macd),
                    ("signal", found.signal),
                    ("hist", found.hist),
                ])
            }
            "cci" => number(last_of(Cci::new(length(0)).unwrap(), first())),
            "mfi" => number(last_of(Mfi::new(length(0)).unwrap(), bars)),
            "roc" => number(last_of(Roc::new(length(0)).unwrap(), first())),
            "atr" => number(last_of(Atr::new(length(0)).unwrap(), bars)),
            "stdev" => number(last_of(Stdev::new(length(0)).unwrap(), first())),
            "bbands" => bands(last_of(Bbands::new(length(0), multiple).unwrap(), first())),
            "keltner" => {
                let kernel = Keltner::new(length(0), multiple, length(1)).unwrap();
                let inputs = first().zip(bars).map(|(src, whole_bar)| KeltnerInput {
                    src,
                    bar: whole_bar,
                });
                bands(last_of(kernel, inputs))
            }
            "supertrend" => {
                let found = last_of(Supertrend::new(multiple, length(0)).unwrap(), bars);
                let side = match found.side {
                    TrendSide::Flat => Side::Flat,
                    TrendSide::Long => Side::Long,
                    TrendSide::Short => Side::Short,
                };
                let line = (String::from("line"), number(found.line));
                Value::Record(BTreeMap::from([
                    line,
                    (String::from("side"), Value::Side(side)),
                ]))
            }
            "donchian" => bands(last_of(Donchian::new(length(0)).unwrap(), bars)),
            "adx" => {
                let found = last_of(Adx::new(length(0), length(1)).unwrap(), bars);
                record(&[
                    ("adx", found.adx),
                    ("plus", found.plus),
                    ("minus", found.minus),
                ])
            }
            "ichimoku" => {
                let kernel = Ichimoku::new(length(0), length(1), length(2)).unwrap();
                let found = last_of(kernel, bars);
                record(&[
                    ("conversion", found.conversion),
                    ("base", found.base),
                    ("span_a", found.span_a),
                    ("span_b", found.span_b),
                    ("lagging", found.lagging),
                ])
            }
            "heikin_ashi" => {
                let found = last_of(HeikinAshi::new(), bars);
                record(&[
                    ("open", found.open),
                    ("high", found.high),
                    ("low", found.low),
                    ("close", found.close),
                ])
            }
            "highest" => number(last_of(Highest::new(length(0)).unwrap(), first())),
            "lowest" => number(last_of(Lowest::new(length(0)).unwrap(), first())),
            "sum" => number(last_of(Sum::new(length(0)).unwrap(), first())),
            "change" => number(last_of(Change::new(length(0)).unwrap(), first())),
            "linreg" => number(last_of(Linreg::new(length(0), length(1)).unwrap(), first())),
            "bars_since" => {
                let holds = given.iter().map(|on_bar| on_bar[0].bool());
                number(last_of(BarsSince::new(), holds))
            }
            "value_when" => {
                let src = &given.last().unwrap()[1];
                self.pay(src.size().strict_div(8), at);
                let back = usize::try_from(length(0)).unwrap();
                let held = given.iter().rev().filter(|on_bar| on_bar[0].bool());
                held.map(|on_bar| on_bar[1].clone())
                    .nth(back)
                    .unwrap_or_else(|| src.empty())
            }
            "crossover" => Value::Bool(last_of(Crossover::new(), pairs())),
            "crossunder" => Value::Bool(last_of(Crossunder::new(), pairs())),
            "cross" => Value::Bool(last_of(Cross::new(), pairs())),
            "rising" => Value::Bool(last_of(Rising::new(length(0)).unwrap(), first())),
            "falling" => Value::Bool(last_of(Falling::new(length(0)).unwrap(), first())),
            "pivot_high" => Value::Bool(last_of(
                PivotHigh::new(length(0), length(1)).unwrap(),
                first(),
            )),
            "pivot_low" => Value::Bool(last_of(
                PivotLow::new(length(0), length(1)).unwrap(),
                first(),
            )),
            _ => panic!("the reference doesn't know the indicator `{name}`"),
        }
    }
}
