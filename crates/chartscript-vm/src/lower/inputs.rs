//! Inputs: their types, defaults and the values they take (LANGUAGE.md §6).

use alloc::string::String;
use alloc::vec::Vec;

use chartscript_check::builtins::ValueType;
use chartscript_check::{DeclarationId, Resolution, TypeKind};
use chartscript_maths::negate;
use chartscript_syntax::Span;
use chartscript_syntax::SyntaxKind;
use chartscript_syntax::ast::{
    AstNode, Expr, InputChoices, InputDecl, InputDefault, InputFrom, InputTo, UnaryOp,
};

use super::{Lowered, Lowerer, Stop, all_at};
use crate::ir::{Address, Global, Input, InputKind};
use crate::missing::Missing;
use crate::program::BarField;
use crate::registers::Registers;

impl<'a> Lowerer<'a> {
    /// Notes the input `input`.
    pub(super) fn input(&mut self, input: InputDecl<'a>) -> Lowered<()> {
        let span = input.syntax().span();
        let names = self.checked.names();
        let (id, declaration) = names
            .declared_by(input.syntax().id())
            .and_then(|found| Some((found, names.declaration(found)?)))
            .ok_or(Stop::Bug(span))?;
        let kind = self
            .input_kind(input, id)
            .ok_or(Stop::Bug(declaration.name))?;
        self.input_at.insert(id, self.inputs.len());
        self.inputs.push(Input {
            name: String::from(declaration.name.text(self.checked.tree().source())),
            at: declaration.name,
            kind,
        });
        Ok(())
    }

    fn input_kind(&self, input: InputDecl<'a>, id: DeclarationId) -> Option<InputKind> {
        let default = input.default().and_then(InputDefault::value)?;
        let types = self.checked.types();
        let TypeKind::Value(ty) = types.kind(types.of_declaration(id)?) else {
            return None;
        };
        Some(match ty {
            ValueType::Number | ValueType::Fraction | ValueType::Risk => {
                if let Some(field) = self.bar_field(default) {
                    return Some(InputKind::Column { default: field });
                }
                let from = input
                    .from()
                    .and_then(InputFrom::value)
                    .and_then(written_number);
                let to = input.to().and_then(InputTo::value).and_then(written_number);
                let choices = input.choices().map_or_else(Vec::new, |choices| {
                    InputChoices::values(choices)
                        .filter_map(written_number)
                        .collect()
                });
                InputKind::Number {
                    ty,
                    default: written_number(default)?,
                    range: from.zip(to),
                    choices,
                }
            }
            ValueType::Bool => InputKind::Bool {
                default: written_bool(default)?,
            },
            ValueType::Side => InputKind::Side {
                default: self.written_side(default)?,
            },
            ValueType::Text
            | ValueType::Color
            | ValueType::Dash
            | ValueType::PlotKind
            | ValueType::Shape
            | ValueType::Place
            | ValueType::Timeframe
            | ValueType::Symbol => InputKind::Missing(ty),
            _ => return None,
        })
    }

    /// The word of the side `expr` names, if it names one.
    fn written_side(&self, expr: Expr<'a>) -> Option<u32> {
        let Expr::Name(name) = without_brackets(expr)? else {
            return None;
        };
        match self.checked.meaning(name.syntax().id())? {
            Resolution::Builtin(builtin) => side(builtin.name),
            Resolution::Declared(_) | Resolution::Unresolved | _ => None,
        }
    }

    /// The bar field `expr` names, if it names one.
    fn bar_field(&self, expr: Expr<'a>) -> Option<BarField> {
        let Expr::Name(name) = without_brackets(expr)? else {
            return None;
        };
        match self.checked.meaning(name.syntax().id())? {
            Resolution::Builtin(builtin) => BarField::named(builtin.name),
            Resolution::Declared(_) | Resolution::Unresolved | _ => None,
        }
    }

    /// Where the value of the input `id`, read at `at`, is.
    pub(super) fn input_value(
        &mut self,
        id: DeclarationId,
        at: Span,
    ) -> Lowered<Registers<Address>> {
        let index = *self.input_at.get(&id).ok_or(Stop::Bug(at))?;
        let input = self.inputs.get(index).ok_or(Stop::Bug(at))?;
        match input.kind {
            InputKind::Number { .. } | InputKind::Column { .. } => {
                Ok(all_at(self.globals.num(Global::Input(index)).0))
            }
            InputKind::Bool { .. } | InputKind::Side { .. } => {
                Ok(all_at(self.globals.word(Global::Input(index)).0))
            }
            InputKind::Missing(ty) => self.missing(Missing::Values(ty), at),
        }
    }
}

/// The word of `long`, `short` or `flat` (ADR 0014, "Values").
pub(super) fn side(name: &str) -> Option<u32> {
    match name {
        "flat" => Some(0),
        "long" => Some(1),
        "short" => Some(2),
        _ => None,
    }
}

/// What `expr` is inside its brackets.
pub(super) fn without_brackets(expr: Expr<'_>) -> Option<Expr<'_>> {
    let mut inner = expr;
    while let Expr::Paren(paren) = inner {
        inner = paren.expr()?;
    }
    Some(inner)
}

/// The value of a number written out, with a `-` before it or not, and with or without brackets.
fn written_number(expr: Expr<'_>) -> Option<f64> {
    let inner = without_brackets(expr)?;
    if let Expr::Unary(unary) = inner {
        let is_minus = unary.op() == Some(UnaryOp::Negate);
        let operand = unary.operand().filter(|_| is_minus)?;
        return literal_number(without_brackets(operand)?).map(negate);
    }
    literal_number(inner)
}

/// The value of the literal `expr`, if it's a number.
fn literal_number(expr: Expr<'_>) -> Option<f64> {
    let Expr::Literal(literal) = expr else {
        return None;
    };
    literal.number()
}

/// The value of a bool written out.
fn written_bool(expr: Expr<'_>) -> Option<bool> {
    let Expr::Literal(literal) = without_brackets(expr)? else {
        return None;
    };
    let kind = literal.token()?.kind();
    let is_bool = kind == SyntaxKind::TrueKw || kind == SyntaxKind::FalseKw;
    is_bool.then_some(kind == SyntaxKind::TrueKw)
}
