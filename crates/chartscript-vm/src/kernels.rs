//! The built-ins that a kernel of the engine works out (ADR 0012): which there are, what each takes and
//! gives, and a call's own copy of one.
//!
//! To add one, give [`KernelKind`] and [`Kernel`] a variant, and [`KernelKind::ALL`] its name. The compiler
//! names the matches that need it. The kernel's docs in the engine say what its windows hold.
//!
//! So far this only fits a built-in that takes numbers, the bar and lengths, that pays for all of its lengths
//! or for none, and that gives a number or a bool. What it can't do yet:
//!
//! - give a record, as `macd` does;
//! - take a bool, as `bars_since` does, or a constant that isn't a length, such as `mult`;
//! - leave a length out of the price, as `ichimoku`'s `shift` and `linreg`'s `offset` are;
//! - start again with each day or week, as `vwap` does.

use achart_indicator_maths::{
    Atr, Bar, CrossInput, Crossover, Crossunder, Ema, Indicator, LengthError, Rsi, Sma,
};
use chartscript_maths::NA;

use crate::machine::Pass;
use crate::registers::Size;

/// The most lengths a kernel has.
pub(crate) const MOST_LENGTHS: usize = 4;

/// The lengths of a kernel, in the order of the built-in's parameters, and 0 for those it hasn't.
pub(crate) type Lengths = [u32; MOST_LENGTHS];

/// A built-in that a kernel works out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    Sma,
    Ema,
    Rsi,
    Atr,
    Crossover,
    Crossunder,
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
    Atr(Atr),
    Crossover(Crossover),
    Crossunder(Crossunder),
}

/// What a kernel gets on a bar: the numbers among its arguments, and the bar itself.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Given {
    pub(crate) nums: [f64; 2],
    pub(crate) bar: Bar,
}

/// What a kernel gives on a bar. It has no more of either than [`KernelKind::results`] says.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Results {
    pub(crate) num: f64,
    pub(crate) word: u32,
}

impl KernelKind {
    /// Each with its name, in the order of BUILTINS.md.
    pub(crate) const ALL: [(Self, &'static str); 6] = [
        (Self::Sma, "sma"),
        (Self::Ema, "ema"),
        (Self::Rsi, "rsi"),
        (Self::Atr, "atr"),
        (Self::Crossover, "crossover"),
        (Self::Crossunder, "crossunder"),
    ];

    /// The one a script calls `name`.
    pub(crate) fn named(name: &str) -> Option<Self> {
        let found = Self::ALL.iter().find(|(_, known)| *known == name);
        found.map(|(kind, _)| *kind)
    }

    pub(crate) fn name(self) -> &'static str {
        let found = Self::ALL.iter().find(|(kind, _)| *kind == self);
        found.map_or("", |(_, name)| *name)
    }

    /// The arguments that can change from bar to bar.
    pub(crate) const fn args(self) -> Size {
        let nums = match self {
            Self::Sma | Self::Ema | Self::Rsi => 1,
            Self::Atr => 0,
            Self::Crossover | Self::Crossunder => 2,
        };
        Size { nums, words: 0 }
    }

    /// What it gives.
    pub(crate) const fn results(self) -> Size {
        match self {
            Self::Sma | Self::Ema | Self::Rsi | Self::Atr => Size::NUM,
            Self::Crossover | Self::Crossunder => Size::WORD,
        }
    }

    /// Whether a call costs the bars it looks back over on top (BUILTINS.md §2, "Fuel").
    const fn pays_for_lengths(self) -> bool {
        match self {
            Self::Sma => true,
            Self::Ema | Self::Rsi | Self::Atr | Self::Crossover | Self::Crossunder => false,
        }
    }
}

impl KernelCall {
    /// What a call costs on top of the call itself. It doesn't count towards the 250,000 operations.
    pub(crate) fn extra_units(self) -> u32 {
        if self.kind.pays_for_lengths() {
            self.lengths.into_iter().fold(0, u32::saturating_add)
        } else {
            0
        }
    }

    /// The bytes of the values its windows hold, as the engine's docs say (ADR 0014, "Limits checked before
    /// the first bar"). A kernel without a window holds a few numbers, whatever its lengths.
    pub(crate) fn window_bytes(self) -> u64 {
        const BYTES_PER_VALUE: u64 = 8;
        let [length, ..] = self.lengths;
        let values = match self.kind {
            KernelKind::Sma => length,
            KernelKind::Ema
            | KernelKind::Rsi
            | KernelKind::Atr
            | KernelKind::Crossover
            | KernelKind::Crossunder => 0,
        };
        u64::from(values).saturating_mul(BYTES_PER_VALUE)
    }

    /// The kernel, before its first bar. The compiler has checked the lengths, so an error is a bug.
    pub(crate) fn start(self) -> Result<Kernel, LengthError> {
        let [length, ..] = self.lengths;
        Ok(match self.kind {
            KernelKind::Sma => Kernel::Sma(Sma::new(length)?),
            KernelKind::Ema => Kernel::Ema(Ema::new(length)?),
            KernelKind::Rsi => Kernel::Rsi(Rsi::new(length)?),
            KernelKind::Atr => Kernel::Atr(Atr::new(length)?),
            KernelKind::Crossover => Kernel::Crossover(Crossover::new()),
            KernelKind::Crossunder => Kernel::Crossunder(Crossunder::new()),
        })
    }
}

impl Kernel {
    /// Works out a bar. A run that closes it leaves it in the kernel, and any other changes nothing.
    pub(crate) fn run(&mut self, given: &Given, pass: Pass) -> Results {
        let [a, b] = given.nums.map(unless_na);
        match self {
            Self::Sma(sma) => number_result(step(sma, a, pass)),
            Self::Ema(ema) => number_result(step(ema, a, pass)),
            Self::Rsi(rsi) => number_result(step(rsi, a, pass)),
            Self::Atr(atr) => number_result(step(atr, given.bar, pass)),
            Self::Crossover(cross) => bool_result(step(cross, CrossInput { a, b }, pass)),
            Self::Crossunder(cross) => bool_result(step(cross, CrossInput { a, b }, pass)),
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

fn number_result(found: Option<f64>) -> Results {
    Results {
        num: found.unwrap_or(NA),
        word: 0,
    }
}

fn bool_result(holds: bool) -> Results {
    Results {
        num: NA,
        word: u32::from(holds),
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use achart_indicator_maths::MAX_LENGTH;
    use chartscript_check::builtins::{
        self, BUILTINS, Builtin, Constancy, ParamType, Returns, Role, ValueType,
    };

    use super::{KernelCall, KernelKind, MOST_LENGTHS};
    use crate::registers::Size;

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

    // ADR 0012, "Lengths": the checker's table of ranges is the engine's.
    #[test]
    fn the_checker_and_the_engine_take_the_same_lengths() {
        assert_eq!(builtins::MAX_LENGTH, MAX_LENGTH);
        for (kind, name) in KernelKind::ALL {
            let least = least_lengths(kind);
            call(kind, &least).start().unwrap();
            for place in 0..least.len() {
                let mut most = least.clone();
                most[place] = MAX_LENGTH;
                call(kind, &most).start().unwrap();
                most[place] = MAX_LENGTH + 1;
                let too_long = call(kind, &most).start().unwrap_err();
                assert_eq!(too_long.max, MAX_LENGTH, "`{name}`");
                let mut short = least.clone();
                short[place] = least[place].checked_sub(1).unwrap();
                let too_short = call(kind, &short).start().unwrap_err();
                assert_eq!(too_short.min, least[place], "`{name}`");
            }
        }
    }

    // BUILTINS.md §2 and §6 to §10: what each takes and gives, and that it keeps something.
    #[test]
    fn a_kernel_suits_its_built_in() {
        for (kind, name) in KernelKind::ALL {
            let builtin = builtin_of(kind);
            let signature = builtin.signature.unwrap();
            assert_eq!(builtin.role, Role::Stateful, "`{name}`");
            let nums = signature.params.iter().filter(|param| {
                param.constancy == Constancy::Varies
                    && param.ty == ParamType::Value(ValueType::Number)
            });
            let args = Size {
                nums: u32::try_from(nums.count()).unwrap(),
                words: 0,
            };
            assert_eq!(kind.args(), args, "`{name}`");
            let gives = if kind.results() == Size::NUM {
                ValueType::Number
            } else {
                ValueType::Bool
            };
            assert_eq!(signature.returns, Returns::Value(gives), "`{name}`");
        }
    }

    /// How many values a `peek` or a `push` of `kind` reads from its windows, as the engine's docs say. Beside those
    /// it does a few operations. Read the docs again when the pin of the engine's crate moves.
    fn values_read(kind: KernelKind, length: u32) -> u32 {
        match kind {
            KernelKind::Sma => length,
            KernelKind::Ema
            | KernelKind::Rsi
            | KernelKind::Atr
            | KernelKind::Crossover
            | KernelKind::Crossunder => 0,
        }
    }

    // ADR 0012, "Fuel", and ADR 0014: the price of a call covers the work of its kernel.
    #[test]
    fn a_call_pays_for_the_work_of_its_kernel() {
        for (kind, name) in KernelKind::ALL {
            for length in [1, 2, 50, MAX_LENGTH] {
                let lengths = least_lengths(kind).len();
                let price = call(kind, &vec![length; lengths]).extra_units();
                assert!(values_read(kind, length) <= price, "`{name}` of {length}");
            }
        }
    }

    // BUILTINS.md §2, "Fuel": a window costs its lengths, and one that runs doesn't.
    #[test]
    fn a_window_costs_its_length() {
        for (kind, extra, bytes) in [
            (KernelKind::Sma, 50, 400),
            (KernelKind::Ema, 0, 0),
            (KernelKind::Rsi, 0, 0),
            (KernelKind::Atr, 0, 0),
        ] {
            let found = call(kind, &[50]);
            assert_eq!(found.extra_units(), extra, "{kind:?}");
            assert_eq!(found.window_bytes(), bytes, "{kind:?}");
        }
    }
}
