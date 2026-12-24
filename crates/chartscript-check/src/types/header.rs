//! The header (LANGUAGE.md §2): `strategy "s", capital: 10_000`. All of it is written out, so a host
//! can read it before the first bar. Each option has a range.

use alloc::vec::Vec;

use chartscript_syntax::ast::{Arg, AstNode, Expr, Header};

use super::calls::{Callee, Values};
use super::checker::{Checker, Typed, is_written_part};
use crate::builtins::{Param, ParamType, STRATEGY_OPTIONS, ValueType};
use crate::constants::fold::is_whole;
use crate::errors::{TypeError, shown_number, shown_percent};
use crate::work::Counted as _;
use crate::written::written_number;

/// The largest `pyramiding:`, which keeps the entries a host holds for a position to a sensible number.
const MAX_ENTRIES: f64 = 1_000.0;

impl<'a> Checker<'a> {
    /// Checks the script's name, and the options of a strategy.
    pub(super) fn header(&mut self, header: Header<'a>) {
        let (node, name) = match header {
            Header::Indicator(indicator) => (indicator.syntax(), indicator.title()),
            Header::Strategy(strategy) => (strategy.syntax(), strategy.title()),
            Header::Library(library) => (library.syntax(), library.name()),
            _ => return,
        };
        if self.is_broken(node.id()) {
            return;
        }
        if let Some(text) = name.filter(|text| !is_written_part(Expr::Text(*text))) {
            self.type_error(text.syntax().span(), TypeError::ScriptNameNotWrittenOut);
        }
        if let Header::Strategy(strategy) = header {
            self.header_options(strategy.options().counted().collect());
        }
    }

    fn header_options(&mut self, options: Vec<Arg<'a>>) {
        let callee = Callee::options("strategy", &STRATEGY_OPTIONS);
        let mut values = Values::options(callee, options);
        self.check_values(&mut values);
        self.suffix_result(values);
    }

    /// Reports a value of the option `param` that isn't written out, and gives whether it is.
    pub(super) fn check_option_written(&mut self, param: &'static Param, value: Expr<'a>) -> bool {
        let written = is_written_part(value);
        if !written {
            let span = value.syntax().span();
            self.type_error(span, TypeError::OptionNotWrittenOut { param });
        }
        written
    }

    /// Checks that `value`, given to the option `param`, is in its range. One of another type has an
    /// error already.
    pub(super) fn option_range(&mut self, param: &'static Param, value: Expr<'a>, typed: Typed) {
        let Some(number) = written_number(value) else {
            return;
        };
        let given = self.value_type(typed.ty);
        if given.map(ParamType::Value) != Some(param.ty) || is_in_range(param, number) {
            return;
        }
        let shown = if given == Some(ValueType::Fraction) {
            shown_percent(number)
        } else {
            shown_number(number)
        };
        let span = value.syntax().span();
        let error = TypeError::OptionOutOfRange {
            param,
            value: shown,
        };
        self.type_error(span, error);
    }
}

/// Whether the option `param` takes `value`: a capital above 0, fees and slippage from 0% to 100%, and a
/// whole number of entries from 1 to [`MAX_ENTRIES`].
fn is_in_range(param: &Param, value: f64) -> bool {
    match param.name {
        "capital" => value > 0.0,
        "pyramiding" => (1.0..=MAX_ENTRIES).contains(&value) && is_whole(value),
        _ => (0.0..=1.0).contains(&value),
    }
}
