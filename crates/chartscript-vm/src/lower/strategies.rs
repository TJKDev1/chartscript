//! What only a strategy has: the options of its header, and the account it reads (LANGUAGE.md §2,
//! BUILTINS.md §15).

use chartscript_maths::{add, divide, multiply, negate, remainder, subtract};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{AstNode, BinaryOp, Expr, StrategyHeader, UnaryOp};

use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop, all_at};
use crate::ir::{Address, Global, History, ReadOf};
use crate::registers::{Num, Registers, Size};
use crate::strategy::{AccountField, StrategyOptions};

/// The options of `header`.
pub(super) fn options_of(header: StrategyHeader<'_>) -> Lowered<StrategyOptions> {
    let mut options = StrategyOptions::default();
    for option in header.options() {
        let bug = Stop::Bug(option.syntax().span());
        let name = option.name().ok_or(bug)?.text();
        // The checker takes constants only, and `na` is the same as leaving the option out.
        let value = constant(option.value().ok_or(bug)?).ok_or(bug)?;
        let place = match name {
            "capital" => &mut options.capital,
            "fees" => &mut options.fees,
            "slippage" => &mut options.slippage,
            "pyramiding" => &mut options.pyramiding,
            _ => return Err(bug),
        };
        *place = Some(value).filter(|number| !number.is_nan());
    }
    Ok(options)
}

impl Lowerer<'_> {
    /// Where the value `field` of the account is.
    pub(super) fn account_value(&mut self, field: AccountField) -> Registers<Address> {
        all_at(if field == AccountField::Side {
            self.globals.word(Global::Account(field)).0
        } else {
            self.globals.num(Global::Account(field)).0
        })
    }

    /// `position` as a whole: a record with its fields in the order of their names.
    pub(super) fn position(
        &mut self,
        hint: Option<Registers<Address>>,
        at: Span,
    ) -> Registers<Address> {
        let nums = u32::try_from(AccountField::POSITION_NUMS.len()).unwrap_or(u32::MAX);
        let place = self.hint_or_fresh(hint, Size { nums, words: 1 });
        for (by, field) in (0..).zip(AccountField::POSITION_NUMS) {
            let from = self.account_value(field);
            let to = Registers {
                num: Num(place.num.0.after(by)),
                word: place.word,
            };
            self.copy(to, from, Size::NUM, at);
        }
        let side = self.account_value(AccountField::Side);
        self.copy(place, side, Size::WORD, at);
        place
    }

    /// The history of the value `field` of the account, which the whole script shares.
    pub(super) fn account_read(&mut self, field: AccountField) -> ReadOf {
        if let Some(known) = self.account_history_at.get(&field) {
            return ReadOf::Input(*known);
        }
        let now = self.account_value(field);
        let position = self.input_histories.len();
        self.input_histories.push(History { now, state: None });
        self.account_history_at.insert(field, position);
        ReadOf::Input(position)
    }
}

/// The value of the constant `expr`, which has no names in it (LANGUAGE.md §6).
fn constant(expr: Expr<'_>) -> Option<f64> {
    match without_brackets(expr)? {
        Expr::Literal(literal) => Some(literal.number().unwrap_or(chartscript_maths::NA)),
        Expr::Unary(unary) if unary.op() == Some(UnaryOp::Negate) => {
            constant(unary.operand()?).map(negate)
        }
        Expr::Binary(binary) => {
            let mut value = constant(binary.first()?)?;
            for step in binary.steps() {
                let right = constant(step.operand?)?;
                value = match step.op()? {
                    BinaryOp::Add => add(value, right),
                    BinaryOp::Subtract => subtract(value, right),
                    BinaryOp::Multiply => multiply(value, right),
                    BinaryOp::Divide => divide(value, right),
                    BinaryOp::Mod => remainder(value, right),
                    BinaryOp::Or
                    | BinaryOp::And
                    | BinaryOp::Equal
                    | BinaryOp::NotEqual
                    | BinaryOp::Less
                    | BinaryOp::LessOrEqual
                    | BinaryOp::Greater
                    | BinaryOp::GreaterOrEqual
                    | BinaryOp::Coalesce
                    | _ => return None,
                };
            }
            Some(value)
        }
        Expr::Unary(_)
        | Expr::IsNa(_)
        | Expr::If(_)
        | Expr::Postfix(_)
        | Expr::Paren(_)
        | Expr::Name(_)
        | Expr::Text(_)
        | _ => None,
    }
}
