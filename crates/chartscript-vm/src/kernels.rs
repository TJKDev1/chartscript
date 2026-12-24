//! The built-ins that a kernel of the engine works out (ADR 0012): which there are, what each takes and
//! gives, and a call's own copy of one.
//!
//! To add one:
//! 1. Give [`KernelKind`] and [`Kernel`] a variant, and add the kind to [`KernelKind::ALL`]. A test fails if it's
//!    missing there.
//! 2. Fill in the matches the compiler names. The kernel's docs in the engine say what its windows hold.
//! 3. Test its values in `tests/machine/indicators.rs`, and add it to `Writer::indicator` and
//!    `Reference::indicator`, which compare it with the engine on random scripts.
//!
//! `vwap` needs more: the VM has no calendar yet to say where an `anchor` period starts.

use achart_indicator_maths::{
    Atr, Bar, CrossInput, Crossover, Crossunder, Ema, Indicator, LengthError, Macd, MacdOutput,
    Rsi, Sma,
};
use chartscript_maths::NA;

use crate::machine::Pass;
use crate::registers::Size;

/// The most lengths a kernel has.
pub(crate) const MOST_LENGTHS: usize = 4;

/// The lengths of a kernel, in the order of the built-in's parameters, with 0 after its last one.
pub(crate) type Lengths = [u32; MOST_LENGTHS];

/// A built-in that a kernel works out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    Sma,
    Ema,
    Rsi,
    Macd,
    Atr,
    Crossover,
    Crossunder,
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct KernelCall {
    pub(crate) kind: KernelKind,
    pub(crate) lengths: Lengths,
}

/// A kernel and what it keeps from bar to bar.
#[derive(Clone, Debug)]
pub(crate) enum Kernel {
    Sma(Sma),
    Ema(Ema),
    Rsi(Rsi),
    Macd(Macd),
    Atr(Atr),
    Crossover(Crossover),
    Crossunder(Crossunder),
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

/// A record of this many numbers.
const fn record(nums: u32) -> Size {
    Size { nums, words: 0 }
}

impl KernelKind {
    /// Every kind, in the order of BUILTINS.md.
    pub(crate) const ALL: [Self; 7] = [
        Self::Sma,
        Self::Ema,
        Self::Rsi,
        Self::Macd,
        Self::Atr,
        Self::Crossover,
        Self::Crossunder,
    ];

    /// Its name, its arguments in numbers and words, what it gives, and its lengths with how many of them are
    /// paid for.
    const fn row(self) -> Row {
        match self {
            Self::Sma => row("sma", (1, 0), NUM, (1, 1)),
            Self::Ema => row("ema", (1, 0), NUM, (1, 0)),
            Self::Rsi => row("rsi", (1, 0), NUM, (1, 0)),
            Self::Macd => row("macd", (1, 0), record(3), (3, 0)),
            Self::Atr => row("atr", (0, 0), NUM, (1, 0)),
            Self::Crossover => row("crossover", (2, 0), BOOL, (0, 0)),
            Self::Crossunder => row("crossunder", (2, 0), BOOL, (0, 0)),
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
        let [length, ..] = self.lengths.map(u64::from);
        let values = match self.kind {
            KernelKind::Sma => length,
            KernelKind::Ema
            | KernelKind::Rsi
            | KernelKind::Macd
            | KernelKind::Atr
            | KernelKind::Crossover
            | KernelKind::Crossunder => 0,
        };
        values.saturating_mul(BYTES_PER_VALUE)
    }

    /// The kernel, before its first bar. The compiler has checked the lengths, so an error is a bug.
    pub(crate) fn start(self) -> Result<Kernel, LengthError> {
        let [first, second, third, _] = self.lengths;
        Ok(match self.kind {
            KernelKind::Sma => Kernel::Sma(Sma::new(first)?),
            KernelKind::Ema => Kernel::Ema(Ema::new(first)?),
            KernelKind::Rsi => Kernel::Rsi(Rsi::new(first)?),
            KernelKind::Macd => Kernel::Macd(Macd::new(first, second, third)?),
            KernelKind::Atr => Kernel::Atr(Atr::new(first)?),
            KernelKind::Crossover => Kernel::Crossover(Crossover::new()),
            KernelKind::Crossunder => Kernel::Crossunder(Crossunder::new()),
        })
    }
}

impl Kernel {
    /// Works out a bar. A run that closes it leaves it in the kernel, and any other changes nothing.
    pub(crate) fn run(&mut self, given: &Given, pass: Pass) -> Results {
        let [a, b] = given.nums.map(unless_na);
        let bar = given.bar;
        match self {
            Self::Sma(sma) => numbers([step(sma, a, pass)]),
            Self::Ema(ema) => numbers([step(ema, a, pass)]),
            Self::Rsi(rsi) => numbers([step(rsi, a, pass)]),
            Self::Macd(averages) => {
                let MacdOutput { macd, signal, hist } = step(averages, a, pass);
                numbers([hist, macd, signal])
            }
            Self::Atr(atr) => numbers([step(atr, bar, pass)]),
            Self::Crossover(cross) => a_bool(step(cross, CrossInput { a, b }, pass)),
            Self::Crossunder(cross) => a_bool(step(cross, CrossInput { a, b }, pass)),
        }
    }
}

/// `peek` on a tick, and `push` when the bar closes.
fn step<K: Indicator>(kernel: &mut K, input: K::Input, pass: Pass) -> K::Output {
    match pass {
        Pass::Tick => kernel.peek(input),
        Pass::Close => kernel.push(input),
    }
}

/// A script's number as a kernel takes it: `None` is `na`.
pub(crate) fn unless_na(number: f64) -> Option<f64> {
    Some(number).filter(|known| !known.is_nan())
}

/// These numbers, and no word.
fn numbers<const N: usize>(found: [Option<f64>; N]) -> Results {
    let mut nums = [NA; 5];
    for (place, number) in nums.iter_mut().zip(found) {
        *place = number.unwrap_or(NA);
    }
    Results { nums, word: 0 }
}

/// A bool alone.
fn a_bool(holds: bool) -> Results {
    Results {
        word: u32::from(holds),
        ..numbers([])
    }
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
    const MISSING: &[&str] = &[
        "adx",
        "bars_since",
        "bbands",
        "cci",
        "change",
        "cross",
        "donchian",
        "falling",
        "heikin_ashi",
        "highest",
        "hma",
        "ichimoku",
        "keltner",
        "linreg",
        "lowest",
        "mfi",
        "pivot_high",
        "pivot_low",
        "rising",
        "rma",
        "roc",
        "stdev",
        "stoch",
        "sum",
        "supertrend",
        "value_when",
        "vwap",
        "vwma",
        "wma",
    ];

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
        KernelCall { kind, lengths }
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
    const COSTS: [(KernelKind, &[u32], u32, u64, u32); 7] = [
        (KernelKind::Sma, &[50], 50, 50, 50),
        (KernelKind::Ema, &[50], 0, 0, 0),
        (KernelKind::Rsi, &[50], 0, 0, 0),
        (KernelKind::Macd, &[12, 26, 9], 0, 0, 0),
        (KernelKind::Atr, &[50], 0, 0, 0),
        (KernelKind::Crossover, &[], 0, 0, 0),
        (KernelKind::Crossunder, &[], 0, 0, 0),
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
