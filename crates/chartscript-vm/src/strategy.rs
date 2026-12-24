//! What a strategy has that an indicator hasn't: the options of its header (LANGUAGE.md §2), and the account
//! it reads (BUILTINS.md §15).

use chartscript_maths::NA;

use crate::registers::Size;
use crate::settings::Side;

/// The options of a strategy's header. One that the script leaves out is `None`. The host has a default of its
/// own for `capital:`, `fees:` and `slippage:`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct StrategyOptions {
    /// `capital:`, what the account starts with.
    pub capital: Option<f64>,
    /// `fees:`, as a fraction of what's traded: 0.0005 for `0.05%`.
    pub fees: Option<f64>,
    /// `slippage:`, as a fraction of the price.
    pub slippage: Option<f64>,
    /// `pyramiding:`, the most entries a position can have, the first one included. `None` is 1: a second
    /// `enter` on the same side is ignored.
    pub pyramiding: Option<f64>,
}

/// What a strategy's own orders have made of its capital. A script reads it as `position` and `equity`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "a host fills it in, and it has the values of BUILTINS.md §15"
)]
pub struct Account {
    /// `position.side`
    pub side: Side,
    /// `position.size`, the quantity held. Above 0 for a short too: `side` says which it is. 0 without a
    /// position.
    pub size: f64,
    /// `position.entry`, the average fill price. NaN without a position.
    pub entry: f64,
    /// `position.pnl`, the open profit or loss in the account's currency.
    pub pnl: f64,
    /// `equity`, the starting capital plus closed and open profit or loss.
    pub equity: f64,
}

impl Account {
    /// An account without a position (BUILTINS.md §15).
    #[must_use]
    pub const fn flat(equity: f64) -> Self {
        Self {
            side: Side::Flat,
            size: 0.0,
            entry: NA,
            pnl: 0.0,
            equity,
        }
    }
}

/// A value of the [`Account`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum AccountField {
    Entry,
    Pnl,
    /// The one that's a word.
    Side,
    Size,
    Equity,
}

impl AccountField {
    /// The fields of `position` that are numbers, in the order that a record has them: by name.
    pub(crate) const POSITION_NUMS: [Self; 3] = [Self::Entry, Self::Pnl, Self::Size];

    /// The field that `position` calls `name`.
    pub(crate) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "entry" => Self::Entry,
            "pnl" => Self::Pnl,
            "side" => Self::Side,
            "size" => Self::Size,
            _ => return None,
        })
    }

    /// The register it takes.
    pub(crate) fn size(self) -> Size {
        if self == Self::Side {
            Size::WORD
        } else {
            Size::NUM
        }
    }

    /// The number it is in `account`. The side is a word, so here it gives `na`.
    pub(crate) fn num(self, account: &Account) -> f64 {
        chartscript_maths::finite_or_na(match self {
            Self::Entry => account.entry,
            Self::Pnl => account.pnl,
            Self::Size => account.size,
            Self::Equity => account.equity,
            Self::Side => NA,
        })
    }

    /// How the listing writes it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Entry => "position.entry",
            Self::Pnl => "position.pnl",
            Self::Side => "position.side",
            Self::Size => "position.size",
            Self::Equity => "equity",
        }
    }
}
