//! What a script does outside itself, in a `when` (LANGUAGE.md §8, BUILTINS.md §14): its statements,
//! which are fixed when it's compiled, and what a run fires.

use alloc::string::String;

use chartscript_syntax::Span;

use crate::outputs::{Values, from};
use crate::registers::Size;
use crate::settings::Side;

/// A statement of the script that fires at most once on each bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Statement {
    /// The call.
    pub(crate) span: Span,
    pub(crate) kind: StatementKind,
    /// Where the values it fires with start among those of all statements in each file.
    pub(crate) first: Size,
}

/// Which it is, and what doesn't change from bar to bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StatementKind {
    /// Its message is a literal until a run can make text (#25).
    Alert { message: String },
    /// `enter(…)`, with the units of its amounts.
    Enter(EnterUnits),
    /// `exit(…)`
    Exit { side: ExitSide, size: Unit },
    /// `cancel()`
    Cancel,
}

/// The units of the amounts of an `enter`. Their types say them, so they're the same on every bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EnterUnits {
    pub(crate) size: Unit,
    pub(crate) stop: Unit,
    pub(crate) take: Unit,
    pub(crate) trail: Unit,
}

/// What an amount counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    Number,
    Fraction,
    Risk,
}

/// Something a run fired.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Fired<'a> {
    /// The call that fired it. Each fires at most once on a bar, however many ticks it has.
    pub span: Span,
    /// Whether the bar arrived live ([`Machine::set_live_from`](crate::Machine::set_live_from)). An
    /// alert is sent, and an order placed with a broker, only if it did. The orders of other bars are for a
    /// backtest (LANGUAGE.md §3).
    pub is_live: bool,
    /// What it is.
    pub effect: Effect<'a>,
}

/// What a script does outside itself.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Effect<'a> {
    /// `alert(…)`, which sends a message through the user's alert settings.
    Alert {
        /// The message.
        message: &'a str,
    },
    /// `enter(…)`, which opens a position or adds to one.
    Enter(Entry),
    /// `exit(…)`, which closes all or part of a position.
    Exit {
        /// Which position.
        side: ExitSide,
        /// How much of it: a quantity, or a fraction of the position. `na` is NaN.
        size: Amount,
    },
    /// `cancel()`, which removes the strategy's waiting orders.
    Cancel,
}

/// The order of an `enter` (BUILTINS.md §14). What the script leaves out, or gives as `na`, is `None`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Entry {
    /// The side to be on. `flat` is none, so such an order opens nothing.
    pub side: Side,
    /// A quantity, or a fraction of equity. `na` is NaN.
    pub size: Amount,
    /// How far from the fill price the stop is.
    pub stop: Option<Amount>,
    /// How far from the fill price to take profit.
    pub take: Option<Amount>,
    /// The price of the stop.
    pub stop_price: Option<f64>,
    /// The price to take profit at.
    pub take_price: Option<f64>,
    /// How far a stop trails the price.
    pub trail: Option<Amount>,
    /// The price of a limit order. A market order has none.
    pub limit: Option<f64>,
}

/// An amount in the unit the script gives it in.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Amount {
    /// A plain number: a quantity for a size, and a price distance for a stop, a target or a trail.
    Number(f64),
    /// A fraction, 0.25 for `25%`: of equity or of the position for a size, and of the fill price for the
    /// others.
    Fraction(f64),
    /// A multiple of the distance to the stop, 3 for `3R` ([ADR 0020]).
    ///
    /// [ADR 0020]: https://github.com/TJKDev1/chartscript/blob/main/docs/adr/0020-risk-inputs.md
    Risk(f64),
}

/// The positions that an `exit` closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ExitSide {
    /// `exit(long)`
    Long,
    /// `exit(short)`
    Short,
    /// `exit(all)`
    All,
}

impl ExitSide {
    /// The one a script calls `name`.
    pub(crate) fn named(name: &str) -> Option<Self> {
        match name {
            "long" => Some(Self::Long),
            "short" => Some(Self::Short),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

impl Unit {
    const fn of(self, amount: f64) -> Amount {
        match self {
            Self::Number => Amount::Number(amount),
            Self::Fraction => Amount::Fraction(amount),
            Self::Risk => Amount::Risk(amount),
        }
    }

    /// The amount, unless it's `na`.
    fn known(self, amount: f64) -> Option<Amount> {
        known(amount).map(|found| self.of(found))
    }
}

fn known(number: f64) -> Option<f64> {
    Some(number).filter(|found| !found.is_nan())
}

impl Statement {
    /// What it does when it fires with its part of `values`, which are in the order of the built-in's
    /// parameters.
    pub(crate) fn effect(&self, values: &Values) -> Effect<'_> {
        let mut nums = from(&values.nums, self.first.nums).iter().copied();
        let mut num = || nums.next().unwrap_or(chartscript_maths::NA);
        match &self.kind {
            StatementKind::Alert { message } => Effect::Alert { message },
            StatementKind::Enter(units) => {
                let side = from(&values.words, self.first.words).first();
                Effect::Enter(Entry {
                    side: Side::of_word(side.copied().unwrap_or_default()),
                    size: units.size.of(num()),
                    stop: units.stop.known(num()),
                    take: units.take.known(num()),
                    stop_price: known(num()),
                    take_price: known(num()),
                    trail: units.trail.known(num()),
                    limit: known(num()),
                })
            }
            StatementKind::Exit { side, size } => Effect::Exit {
                side: *side,
                size: size.of(num()),
            },
            StatementKind::Cancel => Effect::Cancel,
        }
    }

    /// How many values it fires with.
    pub(crate) const fn size(&self) -> Size {
        self.kind.size()
    }
}

impl StatementKind {
    /// How many values it fires with.
    pub(crate) const fn size(&self) -> Size {
        let (nums, words) = match self {
            Self::Alert { .. } | Self::Cancel => (0, 0),
            Self::Enter(_) => (7, 1),
            Self::Exit { .. } => (1, 0),
        };
        Size { nums, words }
    }
}
