//! The built-ins that a kernel of the engine works out (ADR 0012): which there are, what each takes and
//! gives, and a call's own copy of one.
//!
//! To add one:
//! 1. Give [`KernelKind`] and [`Kernel`] a variant, and add the kind to [`KernelKind::ALL`]. A test fails if it's
//!    missing there.
//! 2. Fill in the matches the compiler names, and its line in `COSTS`. The kernel's docs in the engine say what
//!    its windows hold.
//! 3. Test its values in `tests/machine/indicators.rs`, and add it to `Writer::indicator_number` or
//!    `Writer::event`, and to `Reference::indicator`, which compare it with the engine on random scripts.
//!
//! `vwap` needs more: the VM has no calendar yet to say where an `anchor` period starts.

use achart_indicator_maths::{
    Adx, AdxOutput, Atr, BandsOutput, Bar, BarsSince, Bbands, Cci, Change, Cross, CrossInput,
    Crossover, Crossunder, Donchian, Ema, Falling, HeikinAshi, HeikinAshiOutput, Highest, Hma,
    Ichimoku, IchimokuOutput, Indicator, Keltner, KeltnerInput, LengthError, Linreg, Lowest, Macd,
    MacdOutput, Mfi, PivotHigh, PivotLow, Rising, Rma, Roc, Rsi, Side as TrendSide, Sma, Stdev,
    Stoch, StochOutput, Sum, Supertrend, SupertrendOutput, Vwma, VwmaInput, Wma,
};
use chartscript_maths::NA;

use crate::machine::Pass;
use crate::registers::Size;
use crate::settings::Side;

/// The most lengths a kernel has.
pub(crate) const MOST_LENGTHS: usize = 4;

/// The lengths of a kernel, in the order of the built-in's parameters, with 0 after its last one.
pub(crate) type Lengths = [u32; MOST_LENGTHS];

/// A built-in that a kernel works out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    HeikinAshi,
    Sma,
    Ema,
    Rma,
    Wma,
    Vwma,
    Hma,
    Rsi,
    Stoch,
    Macd,
    Cci,
    Mfi,
    Roc,
    Atr,
    Stdev,
    Bbands,
    Keltner,
    Donchian,
    Adx,
    Supertrend,
    Ichimoku,
    Highest,
    Lowest,
    Sum,
    Change,
    Linreg,
    BarsSince,
    Crossover,
    Crossunder,
    Cross,
    Rising,
    Falling,
    PivotHigh,
    PivotLow,
}

/// What's the same for every call of a built-in.
struct Row {
    name: &'static str,
    /// The arguments that can change from bar to bar.
    args: Size,
    /// What it gives: a value, or the fields of a record.
    results: Size,
    /// How many lengths it has.
    lengths: usize,
    /// How many of those, from the first on, a call pays for (BUILTINS.md §2, "Fuel"). `ichimoku`'s `shift` and
    /// `linreg`'s `offset` come last and cost nothing.
    paid_lengths: usize,
}

/// The kernel of one call, in one copy of the code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KernelCall {
    pub(crate) kind: KernelKind,
    pub(crate) lengths: Lengths,
    /// `mult` or `factor`: how many deviations or ranges away the bands are. `None` for a kind without bands.
    pub(crate) multiple: Option<f64>,
}

/// A kernel and what it keeps from bar to bar.
#[derive(Clone, Debug)]
pub(crate) enum Kernel {
    HeikinAshi(HeikinAshi),
    Sma(Sma),
    Ema(Ema),
    Rma(Rma),
    Wma(Wma),
    Vwma(Vwma),
    Hma(Hma),
    Rsi(Rsi),
    Stoch(Stoch),
    Macd(Macd),
    Cci(Cci),
    Mfi(Mfi),
    Roc(Roc),
    Atr(Atr),
    Stdev(Stdev),
    Bbands(Bbands),
    Keltner(Keltner),
    Donchian(Donchian),
    Adx(Adx),
    Supertrend(Supertrend),
    Ichimoku(Ichimoku),
    Highest(Highest),
    Lowest(Lowest),
    Sum(Sum),
    Change(Change),
    Linreg(Linreg),
    BarsSince(BarsSince),
    Crossover(Crossover),
    Crossunder(Crossunder),
    Cross(Cross),
    Rising(Rising),
    Falling(Falling),
    PivotHigh(PivotHigh),
    PivotLow(PivotLow),
}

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
    pub(crate) nums: [f64; 5],
    pub(crate) word: u32,
}

const fn row(
    name: &'static str,
    (nums, words): (u32, u32),
    results: Size,
    (lengths, paid_lengths): (usize, usize),
) -> Row {
    Row {
        name,
        args: Size { nums, words },
        results,
        lengths,
        paid_lengths,
    }
}

const NUM: Size = Size::NUM;
const BOOL: Size = Size::WORD;
/// `supertrend`'s `line` and `side`.
const LINE_AND_SIDE: Size = Size { nums: 1, words: 1 };

/// A record of this many numbers.
const fn record(nums: u32) -> Size {
    Size { nums, words: 0 }
}

impl KernelKind {
    /// Every kind, in the order of BUILTINS.md.
    pub(crate) const ALL: [Self; 34] = [
        Self::HeikinAshi,
        Self::Sma,
        Self::Ema,
        Self::Rma,
        Self::Wma,
        Self::Vwma,
        Self::Hma,
        Self::Rsi,
        Self::Stoch,
        Self::Macd,
        Self::Cci,
        Self::Mfi,
        Self::Roc,
        Self::Atr,
        Self::Stdev,
        Self::Bbands,
        Self::Keltner,
        Self::Donchian,
        Self::Adx,
        Self::Supertrend,
        Self::Ichimoku,
        Self::Highest,
        Self::Lowest,
        Self::Sum,
        Self::Change,
        Self::Linreg,
        Self::BarsSince,
        Self::Crossover,
        Self::Crossunder,
        Self::Cross,
        Self::Rising,
        Self::Falling,
        Self::PivotHigh,
        Self::PivotLow,
    ];

    /// Its name, its arguments in numbers and words, what it gives, and its lengths with how many of them are
    /// paid for.
    const fn row(self) -> Row {
        match self {
            Self::HeikinAshi => row("heikin_ashi", (0, 0), record(4), (0, 0)),
            Self::Sma => row("sma", (1, 0), NUM, (1, 1)),
            Self::Ema => row("ema", (1, 0), NUM, (1, 0)),
            Self::Rma => row("rma", (1, 0), NUM, (1, 0)),
            Self::Wma => row("wma", (1, 0), NUM, (1, 1)),
            Self::Vwma => row("vwma", (1, 0), NUM, (1, 1)),
            Self::Hma => row("hma", (1, 0), NUM, (1, 1)),
            Self::Rsi => row("rsi", (1, 0), NUM, (1, 0)),
            Self::Stoch => row("stoch", (0, 0), record(2), (3, 3)),
            Self::Macd => row("macd", (1, 0), record(3), (3, 0)),
            Self::Cci => row("cci", (1, 0), NUM, (1, 1)),
            Self::Mfi => row("mfi", (0, 0), NUM, (1, 1)),
            Self::Roc => row("roc", (1, 0), NUM, (1, 1)),
            Self::Atr => row("atr", (0, 0), NUM, (1, 0)),
            Self::Stdev => row("stdev", (1, 0), NUM, (1, 1)),
            Self::Bbands => row("bbands", (1, 0), record(3), (1, 1)),
            Self::Keltner => row("keltner", (1, 0), record(3), (2, 0)),
            Self::Donchian => row("donchian", (0, 0), record(3), (1, 1)),
            Self::Adx => row("adx", (0, 0), record(3), (2, 0)),
            Self::Supertrend => row("supertrend", (0, 0), LINE_AND_SIDE, (1, 0)),
            Self::Ichimoku => row("ichimoku", (0, 0), record(5), (4, 3)),
            Self::Highest => row("highest", (1, 0), NUM, (1, 1)),
            Self::Lowest => row("lowest", (1, 0), NUM, (1, 1)),
            Self::Sum => row("sum", (1, 0), NUM, (1, 1)),
            Self::Change => row("change", (1, 0), NUM, (1, 1)),
            Self::Linreg => row("linreg", (1, 0), NUM, (2, 1)),
            Self::BarsSince => row("bars_since", (0, 1), NUM, (0, 0)),
            Self::Crossover => row("crossover", (2, 0), BOOL, (0, 0)),
            Self::Crossunder => row("crossunder", (2, 0), BOOL, (0, 0)),
            Self::Cross => row("cross", (2, 0), BOOL, (0, 0)),
            Self::Rising => row("rising", (1, 0), BOOL, (1, 1)),
            Self::Falling => row("falling", (1, 0), BOOL, (1, 1)),
            Self::PivotHigh => row("pivot_high", (1, 0), BOOL, (2, 2)),
            Self::PivotLow => row("pivot_low", (1, 0), BOOL, (2, 2)),
        }
    }

    /// The one a script calls `name`.
    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    pub(crate) const fn name(self) -> &'static str {
        self.row().name
    }

    pub(crate) const fn args(self) -> Size {
        self.row().args
    }

    pub(crate) const fn results(self) -> Size {
        self.row().results
    }
}

impl KernelCall {
    /// Its lengths, without the 0s after the last one.
    pub(crate) fn own_lengths(self) -> impl Iterator<Item = u32> {
        self.lengths.into_iter().take(self.kind.row().lengths)
    }

    /// What a call costs on top of the call itself. It doesn't count towards the 250,000 operations.
    pub(crate) fn extra_units(self) -> u32 {
        let paid = self.lengths.into_iter().take(self.kind.row().paid_lengths);
        paid.fold(0, u32::saturating_add)
    }

    /// The bytes of the values its windows hold, as the engine's docs say (ADR 0014, "Limits checked before
    /// the first bar"). A kernel without a window holds a few numbers, whatever its lengths.
    pub(crate) fn window_bytes(self) -> u64 {
        const BYTES_PER_VALUE: u64 = 8;
        let both = u64::saturating_add;
        let twice = |count: u64| count.saturating_mul(2);
        let [length, second, third, _] = self.lengths.map(u64::from);
        let values = match self.kind {
            KernelKind::Sma
            | KernelKind::Wma
            | KernelKind::Cci
            | KernelKind::Stdev
            | KernelKind::Bbands
            | KernelKind::Highest
            | KernelKind::Lowest
            | KernelKind::Sum
            | KernelKind::Linreg => length,
            KernelKind::Vwma | KernelKind::Mfi | KernelKind::Donchian => twice(length),
            KernelKind::Hma => both(
                length,
                both(length.checked_div(2).unwrap_or(0), length.isqrt()),
            ),
            KernelKind::Stoch => both(twice(length), both(second, third)),
            KernelKind::Roc | KernelKind::Change | KernelKind::Rising | KernelKind::Falling => {
                length.saturating_add(1)
            }
            KernelKind::Ichimoku => twice(both(length, both(second, third))),
            KernelKind::PivotHigh | KernelKind::PivotLow => both(length, second).saturating_add(1),
            KernelKind::HeikinAshi
            | KernelKind::Ema
            | KernelKind::Rma
            | KernelKind::Rsi
            | KernelKind::Macd
            | KernelKind::Atr
            | KernelKind::Keltner
            | KernelKind::Adx
            | KernelKind::Supertrend
            | KernelKind::BarsSince
            | KernelKind::Crossover
            | KernelKind::Crossunder
            | KernelKind::Cross => 0,
        };
        values.saturating_mul(BYTES_PER_VALUE)
    }

    /// The kernel, before its first bar. The compiler has checked the lengths, so an error is a bug.
    pub(crate) fn start(self) -> Result<Kernel, LengthError> {
        let [first, second, third, _] = self.lengths;
        let multiple = self.multiple.unwrap_or(NA);
        Ok(match self.kind {
            KernelKind::HeikinAshi => Kernel::HeikinAshi(HeikinAshi::new()),
            KernelKind::Sma => Kernel::Sma(Sma::new(first)?),
            KernelKind::Ema => Kernel::Ema(Ema::new(first)?),
            KernelKind::Rma => Kernel::Rma(Rma::new(first)?),
            KernelKind::Wma => Kernel::Wma(Wma::new(first)?),
            KernelKind::Vwma => Kernel::Vwma(Vwma::new(first)?),
            KernelKind::Hma => Kernel::Hma(Hma::new(first)?),
            KernelKind::Rsi => Kernel::Rsi(Rsi::new(first)?),
            KernelKind::Stoch => Kernel::Stoch(Stoch::new(first, second, third)?),
            KernelKind::Macd => Kernel::Macd(Macd::new(first, second, third)?),
            KernelKind::Cci => Kernel::Cci(Cci::new(first)?),
            KernelKind::Mfi => Kernel::Mfi(Mfi::new(first)?),
            KernelKind::Roc => Kernel::Roc(Roc::new(first)?),
            KernelKind::Atr => Kernel::Atr(Atr::new(first)?),
            KernelKind::Stdev => Kernel::Stdev(Stdev::new(first)?),
            KernelKind::Bbands => Kernel::Bbands(Bbands::new(first, multiple)?),
            KernelKind::Keltner => Kernel::Keltner(Keltner::new(first, multiple, second)?),
            KernelKind::Donchian => Kernel::Donchian(Donchian::new(first)?),
            KernelKind::Adx => Kernel::Adx(Adx::new(first, second)?),
            KernelKind::Supertrend => Kernel::Supertrend(Supertrend::new(multiple, first)?),
            KernelKind::Ichimoku => Kernel::Ichimoku(Ichimoku::new(first, second, third)?),
            KernelKind::Highest => Kernel::Highest(Highest::new(first)?),
            KernelKind::Lowest => Kernel::Lowest(Lowest::new(first)?),
            KernelKind::Sum => Kernel::Sum(Sum::new(first)?),
            KernelKind::Change => Kernel::Change(Change::new(first)?),
            KernelKind::Linreg => Kernel::Linreg(Linreg::new(first, second)?),
            KernelKind::BarsSince => Kernel::BarsSince(BarsSince::new()),
            KernelKind::Crossover => Kernel::Crossover(Crossover::new()),
            KernelKind::Crossunder => Kernel::Crossunder(Crossunder::new()),
            KernelKind::Cross => Kernel::Cross(Cross::new()),
            KernelKind::Rising => Kernel::Rising(Rising::new(first)?),
            KernelKind::Falling => Kernel::Falling(Falling::new(first)?),
            KernelKind::PivotHigh => Kernel::PivotHigh(PivotHigh::new(first, second)?),
            KernelKind::PivotLow => Kernel::PivotLow(PivotLow::new(first, second)?),
        })
    }
}

impl Kernel {
    /// Works out a bar. A run that closes it leaves it in the kernel, and any other changes nothing.
    pub(crate) fn run(&mut self, given: &Given, pass: Pass) -> Results {
        let [a, b] = given.nums.map(unless_na);
        let pair = CrossInput { a, b };
        let holds = given.word != 0;
        let bar = given.bar;
        let weighted = VwmaInput {
            src: a,
            volume: bar.volume,
        };
        match self {
            Self::HeikinAshi(kernel) => step(kernel, bar, pass),
            Self::Sma(kernel) => step(kernel, a, pass),
            Self::Ema(kernel) => step(kernel, a, pass),
            Self::Rma(kernel) => step(kernel, a, pass),
            Self::Wma(kernel) => step(kernel, a, pass),
            Self::Vwma(kernel) => step(kernel, weighted, pass),
            Self::Hma(kernel) => step(kernel, a, pass),
            Self::Rsi(kernel) => step(kernel, a, pass),
            Self::Stoch(kernel) => step(kernel, bar, pass),
            Self::Macd(kernel) => step(kernel, a, pass),
            Self::Cci(kernel) => step(kernel, a, pass),
            Self::Mfi(kernel) => step(kernel, bar, pass),
            Self::Roc(kernel) => step(kernel, a, pass),
            Self::Atr(kernel) => step(kernel, bar, pass),
            Self::Stdev(kernel) => step(kernel, a, pass),
            Self::Bbands(kernel) => step(kernel, a, pass),
            Self::Keltner(kernel) => step(kernel, KeltnerInput { src: a, bar }, pass),
            Self::Donchian(kernel) => step(kernel, bar, pass),
            Self::Adx(kernel) => step(kernel, bar, pass),
            Self::Supertrend(kernel) => step(kernel, bar, pass),
            Self::Ichimoku(kernel) => step(kernel, bar, pass),
            Self::Highest(kernel) => step(kernel, a, pass),
            Self::Lowest(kernel) => step(kernel, a, pass),
            Self::Sum(kernel) => step(kernel, a, pass),
            Self::Change(kernel) => step(kernel, a, pass),
            Self::Linreg(kernel) => step(kernel, a, pass),
            Self::BarsSince(kernel) => step(kernel, holds, pass),
            Self::Crossover(kernel) => step(kernel, pair, pass),
            Self::Crossunder(kernel) => step(kernel, pair, pass),
            Self::Cross(kernel) => step(kernel, pair, pass),
            Self::Rising(kernel) => step(kernel, a, pass),
            Self::Falling(kernel) => step(kernel, a, pass),
            Self::PivotHigh(kernel) => step(kernel, a, pass),
            Self::PivotLow(kernel) => step(kernel, a, pass),
        }
    }
}

/// `peek` on a tick, and `push` when the bar closes.
fn step<K: Indicator>(kernel: &mut K, input: K::Input, pass: Pass) -> Results
where
    Results: From<K::Output>,
{
    Results::from(match pass {
        Pass::Tick => kernel.peek(input),
        Pass::Close => kernel.push(input),
    })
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
        let own = match side {
            TrendSide::Flat => Side::Flat,
            TrendSide::Long => Side::Long,
            TrendSide::Short => Side::Short,
        };
        Self {
            word: own.word(),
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
    let mut nums = [NA; 5];
    for (place, number) in nums.iter_mut().zip(found) {
        *place = number.unwrap_or(NA);
    }
    Results { nums, word: 0 }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use achart_indicator_maths::MAX_LENGTH;
    use chartscript_check::builtins::{
        self, BUILTINS, Builtin, Constancy, DocFile, ParamType, Returns, Role, ValueType,
    };

    use super::{KernelCall, KernelKind, MOST_LENGTHS};
    use crate::prices;
    use crate::registers::Size;

    /// The stateful built-ins of BUILTINS.md §4 and §6 to §10 that no kernel works out yet.
    const MISSING: &[&str] = &["value_when", "vwap"];

    fn builtin_of(kind: KernelKind) -> &'static Builtin {
        let found = BUILTINS.iter().find(|builtin| builtin.name == kind.name());
        found.unwrap()
    }

    /// The least that each length of `kind` can be, as the checker has it.
    fn least_lengths(kind: KernelKind) -> Vec<u32> {
        let params = builtin_of(kind).signature.unwrap().params.iter();
        params
            .filter_map(|param| {
                if let Constancy::Length { from } = param.constancy {
                    Some(from)
                } else {
                    None
                }
            })
            .collect()
    }

    fn call(kind: KernelKind, given: &[u32]) -> KernelCall {
        let mut lengths = [0; MOST_LENGTHS];
        lengths[..given.len()].copy_from_slice(given);
        KernelCall {
            kind,
            lengths,
            multiple: None,
        }
    }

    #[test]
    fn every_stateful_built_in_has_a_kernel_or_is_missing() {
        let stateful = BUILTINS.iter().filter(|builtin| {
            builtin.role == Role::Stateful && builtin.doc.file == DocFile::Builtins
        });
        let mut without: Vec<&str> = stateful
            .map(|builtin| builtin.name)
            .filter(|name| KernelKind::named(name).is_none())
            .collect();
        without.sort_unstable();
        assert_eq!(without, MISSING);
    }

    // ADR 0012, "Lengths": the checker's table of ranges is the engine's.
    #[test]
    fn the_checker_and_the_engine_take_the_same_lengths() {
        assert_eq!(builtins::MAX_LENGTH, MAX_LENGTH);
        for kind in KernelKind::ALL {
            let name = kind.name();
            let least = least_lengths(kind);
            assert_eq!(least.len(), kind.row().lengths, "`{name}`");
            call(kind, &least).start().unwrap();
            for place in 0..least.len() {
                // Only the chart uses `shift`, so the engine doesn't check it.
                if name == "ichimoku" && place == 3 {
                    continue;
                }
                let mut most = least.clone();
                most[place] = MAX_LENGTH;
                call(kind, &most).start().unwrap();
                most[place] = MAX_LENGTH + 1;
                let too_long = call(kind, &most).start().unwrap_err();
                assert_eq!(too_long.max, MAX_LENGTH, "`{name}`");
                let Some(below) = least[place].checked_sub(1) else {
                    continue;
                };
                let mut short = least.clone();
                short[place] = below;
                let too_short = call(kind, &short).start().unwrap_err();
                assert_eq!(too_short.min, least[place], "`{name}`");
            }
        }
    }

    /// The registers that a value of type `ty` takes.
    fn size_of_type(ty: ValueType) -> Size {
        if ty == ValueType::Number {
            Size::NUM
        } else {
            Size::WORD
        }
    }

    // BUILTINS.md §2 and §6 to §10: what each takes and gives, and that it keeps something.
    #[test]
    fn a_kernel_suits_its_built_in() {
        for kind in KernelKind::ALL {
            let name = kind.name();
            let builtin = builtin_of(kind);
            let signature = builtin.signature.unwrap();
            assert_eq!(builtin.role, Role::Stateful, "`{name}`");
            let varying = signature
                .params
                .iter()
                .filter(|param| param.constancy == Constancy::Varies);
            let args = varying.fold(Size::default(), |size, param| {
                let ParamType::Value(ty) = param.ty else {
                    panic!("`{name}` takes something else");
                };
                size.plus(size_of_type(ty))
            });
            assert_eq!(kind.args(), args, "`{name}`");
            let results = match signature.returns {
                Returns::Value(ty) => size_of_type(ty),
                Returns::Record(fields) => fields.iter().fold(Size::default(), |size, (_, ty)| {
                    size.plus(size_of_type(*ty))
                }),
                Returns::Nothing
                | Returns::ListOfRecords(_)
                | Returns::SameAsArgument(_)
                | Returns::NewList
                | Returns::NewRecord
                | Returns::Item
                | _ => panic!("`{name}` gives something else"),
            };
            assert_eq!(kind.results(), results, "`{name}`");
        }
    }

    /// For each kind some lengths, what BUILTINS.md §2, "Fuel", adds to the price for them, and what the
    /// engine's docs say of its windows: how many values they hold, and how many a `peek` or a `push` reads. Read
    /// those docs again when the pin of the engine's crate moves.
    const COSTS: [(KernelKind, &[u32], u32, u64, u32); 34] = [
        (KernelKind::HeikinAshi, &[], 0, 0, 0),
        (KernelKind::Sma, &[50], 50, 50, 50),
        (KernelKind::Ema, &[50], 0, 0, 0),
        (KernelKind::Rma, &[50], 0, 0, 0),
        (KernelKind::Wma, &[50], 50, 50, 50),
        (KernelKind::Vwma, &[50], 50, 100, 100),
        (KernelKind::Hma, &[50], 50, 25 + 50 + 7, 25 + 50 + 7),
        (KernelKind::Rsi, &[50], 0, 0, 0),
        (
            KernelKind::Stoch,
            &[14, 1, 3],
            18,
            14 * 2 + 1 + 3,
            14 * 2 + 1 + 3,
        ),
        (KernelKind::Macd, &[12, 26, 9], 0, 0, 0),
        (KernelKind::Cci, &[20], 20, 20, 40),
        (KernelKind::Mfi, &[14], 14, 28, 28),
        (KernelKind::Roc, &[50], 50, 51, 2),
        (KernelKind::Atr, &[50], 0, 0, 0),
        (KernelKind::Stdev, &[50], 50, 50, 100),
        (KernelKind::Bbands, &[20], 20, 20, 40),
        (KernelKind::Keltner, &[20, 10], 0, 0, 0),
        (KernelKind::Donchian, &[20], 20, 40, 40),
        (KernelKind::Adx, &[14, 14], 0, 0, 0),
        (KernelKind::Supertrend, &[10], 0, 0, 0),
        (
            KernelKind::Ichimoku,
            &[9, 26, 52, 26],
            87,
            (9 + 26 + 52) * 2,
            (9 + 26 + 52) * 2,
        ),
        (KernelKind::Highest, &[50], 50, 50, 50),
        (KernelKind::Lowest, &[50], 50, 50, 50),
        (KernelKind::Sum, &[50], 50, 50, 50),
        (KernelKind::Change, &[50], 50, 51, 2),
        (KernelKind::Linreg, &[50, 3], 50, 50, 50),
        (KernelKind::BarsSince, &[], 0, 0, 0),
        (KernelKind::Crossover, &[], 0, 0, 0),
        (KernelKind::Crossunder, &[], 0, 0, 0),
        (KernelKind::Cross, &[], 0, 0, 0),
        (KernelKind::Rising, &[50], 50, 51, 51),
        (KernelKind::Falling, &[50], 50, 51, 51),
        (KernelKind::PivotHigh, &[5, 7], 12, 13, 26),
        (KernelKind::PivotLow, &[5, 7], 12, 13, 26),
    ];

    #[test]
    fn each_kernel_has_its_price_and_its_room() {
        let kinds = COSTS.map(|(kind, ..)| kind);
        assert_eq!(kinds, KernelKind::ALL);
        for (kind, lengths, extra, held, read) in COSTS {
            let name = kind.name();
            let found = call(kind, lengths);
            assert!(found.own_lengths().eq(lengths.iter().copied()), "`{name}`");
            assert_eq!(found.extra_units(), extra, "`{name}`");
            assert_eq!(found.window_bytes(), held * 8, "`{name}`");
            // ADR 0014, "Fuel": a unit covers reading 2 values, and the call the few beside its windows.
            let units = prices::call(0) + extra;
            assert!(read <= units * 2, "`{name}` reads {read} for {units}");
        }
    }
}
