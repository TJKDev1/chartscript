//! The built-ins that a kernel of the engine works out (ADR 0012): which there are, what each takes and
//! gives, and a call's own copy of one.
//!
//! To add one:
//! 1. Add its name to `kernels!`.
//! 2. Fill in the matches the compiler names, and its line in `COSTS`. The kernel's docs in the engine say what
//!    its windows hold.
//! 3. Test its values in `tests/machine/indicators.rs`. Then add it to the random scripts that compare the VM
//!    with the engine: `Writer::indicator_number` or `Writer::bool_indicator`, `described` and
//!    `Reference::indicator`, and `paid_lengths` in `tests/compiler/properties.rs`.
//!
//! `vwap` needs more: the VM has no calendar yet to say where an `anchor` period starts.

mod values;

use achart_indicator_maths::{
    Adx, Atr, BarsSince, Bbands, Cci, Change, Cross, Crossover, Crossunder, Donchian, Ema, Falling,
    HeikinAshi, Highest, Hma, Ichimoku, Indicator, Keltner, LengthError, Linreg, Lowest, Macd, Mfi,
    PivotHigh, PivotLow, Rising, Rma, Roc, Rsi, Sma, Stdev, Stoch, Sum, Supertrend, Vwma, Wma,
};
use chartscript_check::builtins::ValueType;
use chartscript_maths::NA;

pub(crate) use self::values::{Given, Results, unless_na};
use crate::machine::Pass;
use crate::registers::Size;

/// The most lengths a kernel has.
pub(crate) const MOST_LENGTHS: usize = 4;

/// The lengths of a kernel, in the order of the built-in's parameters, with 0 after its last one.
pub(crate) type Lengths = [u32; MOST_LENGTHS];

/// Declares the kinds of kernel, in the order of BUILTINS.md. Each is named after its type in the engine.
macro_rules! kernels {
    ($($name:ident),* $(,)?) => {
        /// A built-in that a kernel works out.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum KernelKind {
            $($name),*
        }

        /// A kernel and what it keeps from bar to bar.
        #[derive(Clone, Debug)]
        pub(crate) enum Kernel {
            $($name($name)),*
        }

        impl KernelKind {
            /// Every kind, in the order of BUILTINS.md.
            pub(crate) const ALL: &'static [Self] = &[$(Self::$name),*];
        }

        impl Kernel {
            /// Works out a bar. A run that closes it leaves it in the kernel, and any other changes nothing.
            pub(crate) fn run(&mut self, given: Given, pass: Pass) -> Results {
                match self {
                    $(Self::$name(kernel) => step(kernel, given, pass)),*
                }
            }
        }
    };
}

kernels! {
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
    lengths: LengthCount,
    /// Whether it has a `mult` or a `factor`.
    has_multiple: bool,
}

/// How many lengths a built-in has, and how many of those, from the first on, a call pays for (BUILTINS.md §2,
/// "Fuel"). `ichimoku`'s `shift` and `linreg`'s `offset` come last and cost nothing.
struct LengthCount {
    all: usize,
    paid: usize,
}

/// The kernel of one call, in one copy of the code.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct KernelCall {
    pub(crate) kind: KernelKind,
    pub(crate) lengths: Lengths,
    /// `mult` or `factor`: how many deviations or ranges away the bands are. `None` for a kind without bands.
    pub(crate) multiple: Option<f64>,
}

const fn row(name: &'static str, args: Size, results: Size, lengths: LengthCount) -> Row {
    Row {
        name,
        args,
        results,
        lengths,
        has_multiple: false,
    }
}

/// The same built-in, with bands that a constant puts further away or closer.
const fn with_multiple(row: Row) -> Row {
    Row {
        has_multiple: true,
        ..row
    }
}

const NO_ARGS: Size = Size {
    nums: 0,
    words: 0,
    texts: 0,
};
const NUM: Size = Size::NUM;
const TWO_NUMS: Size = Size {
    nums: 2,
    words: 0,
    texts: 0,
};
const BOOL: Size = Size::WORD;
/// `supertrend`'s `line` and `side`.
const LINE_AND_SIDE: Size = Size {
    nums: 1,
    words: 1,
    texts: 0,
};

/// A record of this many numbers.
const fn record(nums: u32) -> Size {
    Size {
        nums,
        words: 0,
        texts: 0,
    }
}

const NO_LENGTHS: LengthCount = LengthCount { all: 0, paid: 0 };

/// This many lengths, all of them paid for.
const fn paid(count: usize) -> LengthCount {
    LengthCount {
        all: count,
        paid: count,
    }
}

/// This many lengths that cost nothing.
const fn free(count: usize) -> LengthCount {
    LengthCount {
        all: count,
        paid: 0,
    }
}

impl KernelKind {
    /// Its name, the arguments that change from bar to bar, what it gives, and its lengths.
    const fn row(self) -> Row {
        match self {
            Self::HeikinAshi => row("heikin_ashi", NO_ARGS, record(4), NO_LENGTHS),
            Self::Sma => row("sma", NUM, NUM, paid(1)),
            Self::Ema => row("ema", NUM, NUM, free(1)),
            Self::Rma => row("rma", NUM, NUM, free(1)),
            Self::Wma => row("wma", NUM, NUM, paid(1)),
            Self::Vwma => row("vwma", NUM, NUM, paid(1)),
            Self::Hma => row("hma", NUM, NUM, paid(1)),
            Self::Rsi => row("rsi", NUM, NUM, free(1)),
            Self::Stoch => row("stoch", NO_ARGS, record(2), paid(3)),
            Self::Macd => row("macd", NUM, record(3), free(3)),
            Self::Cci => row("cci", NUM, NUM, paid(1)),
            Self::Mfi => row("mfi", NO_ARGS, NUM, paid(1)),
            Self::Roc => row("roc", NUM, NUM, paid(1)),
            Self::Atr => row("atr", NO_ARGS, NUM, free(1)),
            Self::Stdev => row("stdev", NUM, NUM, paid(1)),
            Self::Bbands => with_multiple(row("bbands", NUM, record(3), paid(1))),
            Self::Keltner => with_multiple(row("keltner", NUM, record(3), free(2))),
            Self::Donchian => row("donchian", NO_ARGS, record(3), paid(1)),
            Self::Adx => row("adx", NO_ARGS, record(3), free(2)),
            Self::Supertrend => with_multiple(row("supertrend", NO_ARGS, LINE_AND_SIDE, free(1))),
            Self::Ichimoku => row(
                "ichimoku",
                NO_ARGS,
                record(5),
                LengthCount { all: 4, paid: 3 },
            ),
            Self::Highest => row("highest", NUM, NUM, paid(1)),
            Self::Lowest => row("lowest", NUM, NUM, paid(1)),
            Self::Sum => row("sum", NUM, NUM, paid(1)),
            Self::Change => row("change", NUM, NUM, paid(1)),
            Self::Linreg => row("linreg", NUM, NUM, LengthCount { all: 2, paid: 1 }),
            Self::BarsSince => row("bars_since", BOOL, NUM, NO_LENGTHS),
            Self::Crossover => row("crossover", TWO_NUMS, BOOL, NO_LENGTHS),
            Self::Crossunder => row("crossunder", TWO_NUMS, BOOL, NO_LENGTHS),
            Self::Cross => row("cross", TWO_NUMS, BOOL, NO_LENGTHS),
            Self::Rising => row("rising", NUM, BOOL, paid(1)),
            Self::Falling => row("falling", NUM, BOOL, paid(1)),
            Self::PivotHigh => row("pivot_high", NUM, BOOL, paid(2)),
            Self::PivotLow => row("pivot_low", NUM, BOOL, paid(2)),
        }
    }

    /// The one a script calls `name`.
    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|kind| kind.name() == name)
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
        self.lengths.into_iter().take(self.kind.row().lengths.all)
    }

    /// Whether it has a multiple exactly if its kind takes one, and that's a number.
    pub(crate) fn has_its_multiple(self) -> bool {
        match self.multiple {
            Some(multiple) => self.kind.row().has_multiple && !multiple.is_nan(),
            None => !self.kind.row().has_multiple,
        }
    }

    /// What a call costs on top of the call itself. It doesn't count towards the 250,000 operations.
    pub(crate) fn extra_units(self) -> u32 {
        let paid = self.lengths.into_iter().take(self.kind.row().lengths.paid);
        paid.fold(0, u32::saturating_add)
    }

    /// The bytes of the values its windows hold, as the engine's docs say (ADR 0014, "Limits checked before
    /// the first bar"). A kernel without a window holds a few numbers, whatever its lengths.
    pub(crate) fn window_bytes(self) -> u64 {
        const BYTES_PER_VALUE: u64 = 8;
        let sum = |parts: &[u64]| parts.iter().copied().fold(0, u64::saturating_add);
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
            KernelKind::Vwma | KernelKind::Mfi | KernelKind::Donchian => sum(&[length, length]),
            // A `wma` over half the length, one over all of it, and one over its square root.
            KernelKind::Hma => sum(&[length.checked_div(2).unwrap_or(0), length, length.isqrt()]),
            KernelKind::Stoch => sum(&[length, length, second, third]),
            KernelKind::Roc | KernelKind::Change | KernelKind::Rising | KernelKind::Falling => {
                sum(&[length, 1])
            }
            KernelKind::Ichimoku => sum(&[length, second, third]).saturating_mul(2),
            KernelKind::PivotHigh | KernelKind::PivotLow => sum(&[length, second, 1]),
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

/// The size of a number, a bool or a side, which is all that a kernel takes or gives.
pub(crate) fn size_of_value(ty: ValueType) -> Size {
    if ty == ValueType::Number {
        Size::NUM
    } else {
        Size::WORD
    }
}

/// `peek` on a tick, and `push` when the bar closes.
fn step<K: Indicator>(kernel: &mut K, given: Given, pass: Pass) -> Results
where
    K::Input: From<Given>,
    Results: From<K::Output>,
{
    let input = given.into();
    Results::from(match pass {
        Pass::Tick => kernel.peek(input),
        Pass::Close => kernel.push(input),
    })
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use achart_indicator_maths::MAX_LENGTH;
    use chartscript_check::builtins::{
        self, BUILTINS, Builtin, Constancy, DocFile, Param, ParamType, Returns, Role,
    };

    use super::{KernelCall, KernelKind, MOST_LENGTHS, size_of_value};
    use crate::prices;
    use crate::registers::Size;

    /// The stateful built-ins of BUILTINS.md §4 and §6 to §10 that no kernel works out: `vwap` is missing, and
    /// `value_when` is the VM's own.
    const WITHOUT_KERNEL: &[&str] = &["value_when", "vwap"];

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
    fn every_other_stateful_built_in_has_a_kernel() {
        let stateful = BUILTINS.iter().filter(|builtin| {
            builtin.role == Role::Stateful && builtin.doc.file == DocFile::Builtins
        });
        let mut without: Vec<&str> = stateful
            .map(|builtin| builtin.name)
            .filter(|name| KernelKind::named(name).is_none())
            .collect();
        without.sort_unstable();
        assert_eq!(without, WITHOUT_KERNEL);
    }

    // ADR 0012, "Lengths": the checker's table of ranges is the engine's.
    #[test]
    fn the_checker_and_the_engine_take_the_same_lengths() {
        assert_eq!(builtins::MAX_LENGTH, MAX_LENGTH);
        for kind in KernelKind::ALL.iter().copied() {
            let name = kind.name();
            let least = least_lengths(kind);
            assert_eq!(least.len(), kind.row().lengths.all, "`{name}`");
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
                // The engine takes one value as well, and then never gives anything.
                if kind == KernelKind::Linreg && place == 0 {
                    call(kind, &short).start().unwrap();
                    continue;
                }
                let too_short = call(kind, &short).start().unwrap_err();
                assert_eq!(too_short.min, least[place], "`{name}`");
            }
        }
    }

    // BUILTINS.md §2, §4 and §6 to §10: what each takes and gives, and that it keeps something.
    #[test]
    fn each_row_matches_the_checkers_signature() {
        for kind in KernelKind::ALL.iter().copied() {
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
                size.plus(size_of_value(ty))
            });
            assert_eq!(kind.args(), args, "`{name}`");
            let results = match signature.returns {
                Returns::Value(ty) => size_of_value(ty),
                Returns::Record(fields) => fields.iter().fold(Size::default(), |size, (_, ty)| {
                    size.plus(size_of_value(*ty))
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
            let of_constants = |param: &&Param| param.constancy == Constancy::Constant;
            let multiples = signature.params.iter().filter(of_constants).count();
            assert_eq!(multiples, usize::from(kind.row().has_multiple), "`{name}`");
        }
    }

    /// For each kind some lengths, what BUILTINS.md §2, "Fuel", adds to the price for them, and what the
    /// engine's docs say of its windows: how many values they hold, and how many a `peek` or a `push` reads. Read
    /// those docs again when the pin of the engine's crate moves.
    const COSTS: [(KernelKind, &[u32], u32, u64, u32); 34] = [
        // The kind, its lengths, the extra units, the values held, and the values read.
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
