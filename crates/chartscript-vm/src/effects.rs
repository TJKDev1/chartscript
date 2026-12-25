//! Alerts and orders (BUILTINS.md §14): the calls in a `when` that fire at most once per bar, which are fixed
//! when the script is compiled, and what a run fires.
//!
//! `label`, `segment` and `box` are effects too (LANGUAGE.md §3), but they draw each time they run and roll back
//! (ADR 0018), so they don't belong here.

use alloc::string::String;

use chartscript_syntax::Span;

use crate::outputs::{Values, from};
use crate::registers::Size;
use crate::settings::Side;

/// A call of `alert`, `enter`, `exit` or `cancel`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Signal {
    /// The call.
    pub(crate) span: Span,
    pub(crate) kind: SignalKind,
    /// Where the values it fires with start among those of all signals in each file.
    pub(crate) first: Size,
}

/// Which it is, and what doesn't change from bar to bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SignalKind {
    /// `alert(…)`
    Alert { message: Message },
    /// `enter(…)`, with the units of its amounts.
    Enter(EnterUnits),
    /// `exit(…)`
    Exit { side: ExitSide, size: Unit },
    /// `cancel()`
    Cancel,
}

/// The message of an alert.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Message {
    /// Without a `{…}`.
    Literal(String),
    /// With a `{…}`. The run printed it just before the alert.
    Printed,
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
    /// Whether the bar arrived after history was loaded
    /// ([`Machine::set_live_from`](crate::Machine::set_live_from)). Never send an alert or an order without
    /// it. It doesn't say that the user turned on live trading (LANGUAGE.md §11): a host checks that itself.
    pub is_live: bool,
    /// What it is.
    pub effect: Effect<'a>,
}

/// An alert or an order.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Effect<'a> {
    /// `alert(…)`, which sends a message through the user's alert settings.
    Alert {
        /// The message.
        message: &'a str,
    },
    /// `enter(…)`. The host first closes a position on the other side, and ignores the order if there's
    /// already one on this side, unless
    /// [`StrategyOptions::pyramiding`](crate::StrategyOptions::pyramiding) allows another (BUILTINS.md §14).
    Enter(Entry),
    /// `exit(…)`, which closes all or part of a position, and never opens one. With [`ExitSide::All`], `size`
    /// applies to each side.
    Exit {
        /// Which position.
        side: ExitSide,
        /// How much of it: a quantity, or a fraction of the position. It's as the script worked it out, so it
        /// can be 0 or negative. NaN if it's `na`: such an order has no size, so don't place it.
        size: Amount,
    },
    /// `cancel()`, which removes the strategy's waiting orders.
    Cancel,
}

/// The order of an `enter` (BUILTINS.md §14).
///
/// An optional argument that's left out or `na` is `None`. The numbers are as the script worked them out, so a
/// size, distance or price can be 0 or negative. Check them before placing the order.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Entry {
    /// The side to be on: long or short. An `enter(flat, …)` is no order, so it never fires.
    pub side: Side,
    /// A quantity, or a fraction of equity. NaN if it's `na`: such an order has no size, so don't place it.
    pub size: Amount,
    /// The distance from the fill price to the stop. `None` if the script gives none, or if it's `na` on this
    /// bar, as `atr(14) * 2` is on the first bars: the order then has no stop, unless `stop_price` is given.
    /// At most one of the two is `Some`.
    pub stop: Option<Amount>,
    /// The distance from the fill price at which to take profit. `None` if the script gives none, or if it's
    /// `na` on this bar. At most one of this and `take_price` is `Some`.
    pub take: Option<Amount>,
    /// The price of the stop. `None` if the script gives none, or if it's `na` on this bar.
    pub stop_price: Option<f64>,
    /// The price to take profit at. `None` if the script gives none, or if it's `na` on this bar.
    pub take_price: Option<f64>,
    /// How far a stop trails the price.
    pub trail: Option<Amount>,
    /// The price of a limit order. `None` is a market order, also when the script gave a limit that is `na` on
    /// this bar.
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
    /// A multiple of the distance from the fill price to the stop, 3 for `3R`, whether the stop is a distance or
    /// a price ([ADR 0020]). If the stop was `na`, both `stop` and `stop_price` are `None` and this has no
    /// value: don't treat it as 0.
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

impl Signal {
    /// What it does when it fires with its part of `values`, which are in the order of the built-in's
    /// parameters. `printed` is the message, if a run printed it.
    pub(crate) fn effect<'a>(&'a self, values: &Values, printed: &'a str) -> Effect<'a> {
        let mut nums = from(&values.nums, self.first.nums).iter().copied();
        let mut num = || nums.next().unwrap_or(chartscript_maths::NA);
        match &self.kind {
            SignalKind::Alert { message } => Effect::Alert {
                message: match message {
                    Message::Literal(text) => text,
                    Message::Printed => printed,
                },
            },
            SignalKind::Enter(units) => {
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
            SignalKind::Exit { side, size } => Effect::Exit {
                side: *side,
                size: size.of(num()),
            },
            SignalKind::Cancel => Effect::Cancel,
        }
    }

    /// How many values it fires with.
    pub(crate) const fn size(&self) -> Size {
        self.kind.size()
    }
}

impl SignalKind {
    /// Whether it fires with `word`, its first word: an `enter` with `flat` is no order (BUILTINS.md §14).
    pub(crate) fn fires_with(&self, word: u32) -> bool {
        match self {
            Self::Enter(_) => Side::of_word(word) != Side::Flat,
            Self::Alert { .. } | Self::Exit { .. } | Self::Cancel => true,
        }
    }

    /// Whether it fires with a text that the run printed.
    pub(crate) const fn takes_printed(&self) -> bool {
        matches!(
            self,
            Self::Alert {
                message: Message::Printed
            }
        )
    }

    /// How many values it fires with.
    pub(crate) const fn size(&self) -> Size {
        let (nums, words) = match self {
            Self::Alert { .. } | Self::Cancel => (0, 0),
            // `size`, `stop`, `take`, `stop_price`, `take_price`, `trail` and `limit`, and the side.
            Self::Enter(_) => (7, 1),
            Self::Exit { .. } => (1, 0),
        };
        Size {
            nums,
            words,
            texts: 0,
        }
    }
}
