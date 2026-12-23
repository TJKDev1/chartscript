//! Expressions.
//!
//! Each operation is paid for where a run in source order gets to it: after its operands, and
//! before the jump that skips the side `and`, `or` and `if` leave out.

use chartscript_check::builtins::{Builtin, BuiltinKind, ConstantType, ValueType};
use chartscript_check::{DeclarationKind, Resolution, TypeKind};
use chartscript_maths::NA;
use chartscript_syntax::ast::{
    self, AstNode, BinaryExpr, ElseExprBranch, Expr, IfExpr, IsNaExpr, Literal, NameExpr, UnaryExpr,
};
use chartscript_syntax::{Span, SyntaxKind, SyntaxToken};

use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop, all_at};
use crate::instruction::{BinaryOp, Comparison, Equality, Instruction, UnaryOp};
use crate::ir::{Address, Global, Op, Target};
use crate::missing::Missing;
use crate::prices;
use crate::program::BarField;
use crate::registers::{Num, Registers, Size, Word};

/// The file an operand of a comparison is in, or what's missing for its type.
enum Compared {
    Nums,
    Words,
    Missing(Missing),
}

/// Where a value goes. The expression that gives it may not read that place, because part of the
/// value can get there before the rest is worked out.
#[derive(Clone, Copy, Debug)]
pub(super) struct Goal {
    pub(super) into: Registers<Address>,
    pub(super) size: Size,
    /// What putting it there costs.
    pub(super) units: u32,
}

impl Goal {
    /// The place `into` of a value of `size` that's part of another, which pays for it.
    pub(super) const fn part(into: Registers<Address>, size: Size) -> Self {
        Self {
            into,
            size,
            units: 0,
        }
    }

    /// The place `into` of a value of `size` that an assignment or a `return` gives.
    pub(super) const fn given(into: Registers<Address>, size: Size) -> Self {
        Self {
            into,
            size,
            units: prices::giving(size.values()),
        }
    }
}

impl<'a> Lowerer<'a> {
    /// Works out `expr` and says where its value is: where a name's value already is, or in fresh
    /// registers. `span` is where the expression would be if it's missing, which is a bug.
    pub(super) fn value(
        &mut self,
        expr: Option<Expr<'a>>,
        span: Span,
    ) -> Lowered<Registers<Address>> {
        self.evaluate(expr, span, None)
    }

    /// Works out `expr`, pays for what's done with it, and puts it where `goal` says.
    pub(super) fn value_into(
        &mut self,
        expr: Option<Expr<'a>>,
        span: Span,
        goal: Goal,
    ) -> Lowered<()> {
        let found = self.evaluate(expr, span, Some(goal.into))?;
        if goal.units > 0 {
            self.pay(goal.units, span);
        }
        self.copy(goal.into, found, goal.size, span);
        Ok(())
    }

    /// Works out `expr`, in `into` if that's as easy as elsewhere, and says where its value is.
    fn evaluate(
        &mut self,
        written: Option<Expr<'a>>,
        span: Span,
        into: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let bug = Stop::Bug(span);
        let expr = written.and_then(without_brackets).ok_or(bug)?;
        match expr {
            Expr::Binary(binary) => self.binary(binary, into),
            Expr::Unary(unary) => self.unary(unary, into),
            Expr::IsNa(test) => self.is_na(test, into),
            Expr::If(choice) => self.if_expression(choice, into),
            Expr::Postfix(postfix) => self.postfix(postfix, into),
            Expr::Name(name) => self.name(name),
            Expr::Literal(literal) => self.literal(literal),
            Expr::Text(text) => self.missing(Missing::Text, text.syntax().span()),
            Expr::Paren(_) | _ => Err(bug),
        }
    }

    /// `into`, or fresh registers of `size`.
    pub(super) fn hint_or_fresh(
        &mut self,
        into: Option<Registers<Address>>,
        size: Size,
    ) -> Registers<Address> {
        into.unwrap_or_else(|| self.fresh(size))
    }

    fn literal(&mut self, literal: Literal<'a>) -> Lowered<Registers<Address>> {
        let span = literal.syntax().span();
        let kind = literal.token().ok_or(Stop::Bug(span))?.kind();
        if kind == SyntaxKind::TrueKw || kind == SyntaxKind::FalseKw {
            return Ok(self.constant_word(u32::from(kind == SyntaxKind::TrueKw)));
        }
        if kind == SyntaxKind::NaKw {
            let is_color = self.type_of(Expr::Literal(literal)) == Some(ValueType::Color);
            return Ok(if is_color {
                self.constant_word(0)
            } else {
                self.constant_num(NA)
            });
        }
        if kind == SyntaxKind::Color {
            return self.missing(Missing::Colors, span);
        }
        if kind == SyntaxKind::Timeframe {
            return self.missing(Missing::Timeframes, span);
        }
        let number = literal.number().ok_or(Stop::Bug(span))?;
        Ok(self.constant_num(number))
    }

    pub(super) fn constant_num(&mut self, value: f64) -> Registers<Address> {
        all_at(self.globals.num(Global::Constant(value)).0)
    }

    fn constant_word(&mut self, value: u32) -> Registers<Address> {
        all_at(self.globals.word(Global::Constant(value)).0)
    }

    fn name(&mut self, name: NameExpr<'a>) -> Lowered<Registers<Address>> {
        let span = name.syntax().span();
        let bug = Stop::Bug(span);
        match self.checked.meaning(name.syntax().id()) {
            Some(Resolution::Declared(id)) => {
                let kind = self.checked.names().declaration(id).map(|found| found.kind);
                match kind {
                    Some(DeclarationKind::Input) => self.input_value(id, span),
                    Some(DeclarationKind::Library) => self.missing(Missing::Libraries, span),
                    _ => self.body.names.get(&id).copied().ok_or(bug),
                }
            }
            Some(Resolution::Builtin(builtin)) => self.builtin_name(builtin, span),
            Some(Resolution::Unresolved | _) | None => Err(bug),
        }
    }

    /// A value of the bar, or a constant such as `long`.
    fn builtin_name(
        &mut self,
        builtin: &'static Builtin,
        span: Span,
    ) -> Lowered<Registers<Address>> {
        if let BuiltinKind::Constant(ty) = builtin.kind {
            return match ty {
                ConstantType::Color => self.missing(Missing::Colors, span),
                ConstantType::Side => Ok(self.constant_word(side(builtin.name))),
                ConstantType::Dash
                | ConstantType::PlotKind
                | ConstantType::Shape
                | ConstantType::Place
                | _ => self.missing(Missing::Builtin(builtin), span),
            };
        }
        match BarField::named(builtin.name) {
            Some(BarField::IsClosed) => {
                let global = Global::Bar(BarField::IsClosed);
                Ok(all_at(self.globals.word(global).0))
            }
            Some(field) => Ok(all_at(self.globals.num(Global::Bar(field)).0)),
            None => self.missing(Missing::Builtin(builtin), span),
        }
    }

    /// `-x` or `not x`.
    fn unary(
        &mut self,
        unary: UnaryExpr<'a>,
        into: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = unary.syntax().span();
        let op = unary.op().ok_or(Stop::Bug(span))?;
        let at = unary.operator().map_or(span, SyntaxToken::span);
        let size = match op {
            ast::UnaryOp::Not => Size::WORD,
            ast::UnaryOp::Negate | _ => Size::NUM,
        };
        let result = self.hint_or_fresh(into, size);
        let used = self.body.used;
        let x = self.value(unary.operand(), span)?;
        self.body.used = used;
        let instruction = match op {
            ast::UnaryOp::Not => Instruction::Not {
                to: result.word,
                x: x.word,
            },
            ast::UnaryOp::Negate | _ => Instruction::Unary {
                op: UnaryOp::Negate,
                to: result.num,
                x: x.num,
            },
        };
        self.emit(prices::OPERATION, at, instruction);
        Ok(result)
    }

    /// `x is na` or `x is not na`.
    fn is_na(
        &mut self,
        test: IsNaExpr<'a>,
        into: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = test.syntax().span();
        let operand = test.operand();
        if operand.and_then(|found| self.type_of(found)) == Some(ValueType::Color) {
            return self.missing(Missing::Colors, span);
        }
        let result = self.hint_or_fresh(into, Size::WORD);
        let used = self.body.used;
        let x = self.value(operand, span)?;
        self.body.used = used;
        let is_na = Instruction::IsNa {
            to: result.word,
            x: x.num,
        };
        self.emit(prices::OPERATION, span, is_na);
        if test.is_negated() {
            let not = Instruction::Not {
                to: result.word,
                x: result.word,
            };
            self.emit(0, span, not);
        }
        Ok(result)
    }

    /// A chain of operators of one precedence, from the left: `a - b - c` is `(a - b) - c`.
    fn binary(
        &mut self,
        binary: BinaryExpr<'a>,
        into: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = binary.syntax().span();
        let first = binary.first();
        let first_op = binary.steps().next().and_then(|step| step.op());
        match first_op.ok_or(Stop::Bug(span))? {
            ast::BinaryOp::Or | ast::BinaryOp::And => self.logic(binary, into),
            ast::BinaryOp::Equal
            | ast::BinaryOp::NotEqual
            | ast::BinaryOp::Less
            | ast::BinaryOp::LessOrEqual
            | ast::BinaryOp::Greater
            | ast::BinaryOp::GreaterOrEqual => self.comparison(binary, into),
            ast::BinaryOp::Coalesce
            | ast::BinaryOp::Add
            | ast::BinaryOp::Subtract
            | ast::BinaryOp::Multiply
            | ast::BinaryOp::Divide
            | ast::BinaryOp::Mod
            | _ => {
                match self.type_of(Expr::Binary(binary)) {
                    Some(ValueType::Text) => return self.missing(Missing::Text, span),
                    Some(ValueType::Color) => return self.missing(Missing::Colors, span),
                    _ => {}
                }
                let result = self.hint_or_fresh(into, Size::NUM);
                let used = self.body.used;
                let mut left = self.value(first, span)?.num;
                for step in binary.steps() {
                    let right = self.value(step.operand, span)?.num;
                    self.body.used = used;
                    let op = step.op().and_then(arithmetic).ok_or(Stop::Bug(span))?;
                    let instruction = Instruction::Binary {
                        op,
                        to: result.num,
                        a: left,
                        b: right,
                    };
                    self.emit(prices::OPERATION, step.operator.span(), instruction);
                    left = result.num;
                }
                Ok(result)
            }
        }
    }

    /// `a and b` or `a or b`, which leave out what's on the right when the left decides. Every
    /// operator costs its unit, also one whose right side is left out.
    fn logic(
        &mut self,
        binary: BinaryExpr<'a>,
        into: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = binary.syntax().span();
        let result = self.hint_or_fresh(into, Size::WORD);
        let used = self.body.used;
        self.value_into(binary.first(), span, Goal::part(result, Size::WORD))?;
        self.body.used = used;
        for step in binary.steps() {
            let decided = self.new_label();
            let skip = Instruction::JumpIf {
                condition: result.word,
                is: step.op() == Some(ast::BinaryOp::Or),
                target: Target::Label(decided),
            };
            self.emit(prices::OPERATION, step.operator.span(), skip);
            self.value_into(step.operand, span, Goal::part(result, Size::WORD))?;
            self.body.used = used;
            self.step(0, span, Op::Label(decided));
        }
        Ok(result)
    }

    /// `a < b`, `a == b` and the like, which never chain (GRAMMAR.md §4).
    fn comparison(
        &mut self,
        binary: BinaryExpr<'a>,
        into: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = binary.syntax().span();
        let first = binary.first();
        let step = binary.steps().next().ok_or(Stop::Bug(span))?;
        let file = match first.and_then(|operand| self.type_of(operand)) {
            None | Some(ValueType::Number | ValueType::Fraction | ValueType::Risk) => {
                Compared::Nums
            }
            Some(ValueType::Text) => Compared::Missing(Missing::Text),
            Some(ValueType::Color) => Compared::Missing(Missing::Colors),
            Some(_) => Compared::Words,
        };
        if let Compared::Missing(what) = file {
            return self.missing(what, span);
        }
        let result = self.hint_or_fresh(into, Size::WORD);
        let used = self.body.used;
        let a = self.value(first, span)?;
        let b = self.value(step.operand, span)?;
        self.body.used = used;
        let op = step.op().ok_or(Stop::Bug(span))?;
        let instruction = if matches!(file, Compared::Words) {
            Instruction::CompareWords {
                op: if op == ast::BinaryOp::NotEqual {
                    Equality::NotEqual
                } else {
                    Equality::Equal
                },
                to: result.word,
                a: a.word,
                b: b.word,
            }
        } else {
            compare_nums(op, result.word, a.num, b.num).ok_or(Stop::Bug(span))?
        };
        self.emit(prices::OPERATION, step.operator.span(), instruction);
        Ok(result)
    }

    /// `if a then b else c`, whose `else if`s are each an `if` expression in the `else` of the one
    /// before (GRAMMAR.md §4), so each pays for itself and for the value it gives.
    fn if_expression(
        &mut self,
        choice: IfExpr<'a>,
        into: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = choice.syntax().span();
        let ty = self.checked.types().of_expression(choice.syntax().id());
        let size = self.size_of(ty.ok_or(Stop::Bug(span))?, span)?;
        let result = self.hint_or_fresh(into, size);
        let used = self.body.used;
        let end = self.new_label();
        for branch in choice.branches() {
            let at = branch.syntax().span();
            let condition = self.value(branch.condition(), at)?.word;
            self.body.used = used;
            let next = self.new_label();
            let skip = Instruction::JumpIf {
                condition,
                is: false,
                target: Target::Label(next),
            };
            self.emit(prices::giving(size.values()), at, skip);
            self.value_into(branch.value(), at, Goal::part(result, size))?;
            self.body.used = used;
            let target = Target::Label(end);
            self.emit(0, at, Instruction::Jump { target });
            self.step(0, at, Op::Label(next));
        }
        let otherwise = choice.else_branch().and_then(ElseExprBranch::value);
        self.value_into(otherwise, span, Goal::part(result, size))?;
        self.body.used = used;
        self.step(0, span, Op::Label(end));
        self.step(0, span, Op::Forget(result.num, size.nums));
        Ok(result)
    }

    /// What kind of value `expr` is, or `None` for a record, a list or a bare `na` that nothing
    /// fixes the type of.
    pub(super) fn type_of(&self, expr: Expr<'a>) -> Option<ValueType> {
        let types = self.checked.types();
        match types.kind(types.of_expression(expr.syntax().id())?) {
            TypeKind::Value(ty) => Some(ty),
            TypeKind::Record(_) | TypeKind::List(_) | TypeKind::Nothing | TypeKind::Unknown | _ => {
                None
            }
        }
    }
}

/// The comparison `a op b` of two numbers. `a > b` is `b < a`.
fn compare_nums(
    op: ast::BinaryOp,
    to: Word<Address>,
    a: Num<Address>,
    b: Num<Address>,
) -> Option<Instruction<Address, Target>> {
    let (comparison, left, right) = match op {
        ast::BinaryOp::Less => (Comparison::Less, a, b),
        ast::BinaryOp::LessOrEqual => (Comparison::LessOrEqual, a, b),
        ast::BinaryOp::Greater => (Comparison::Less, b, a),
        ast::BinaryOp::GreaterOrEqual => (Comparison::LessOrEqual, b, a),
        ast::BinaryOp::Equal => (Comparison::Equal, a, b),
        ast::BinaryOp::NotEqual => (Comparison::NotEqual, a, b),
        ast::BinaryOp::Or
        | ast::BinaryOp::And
        | ast::BinaryOp::Coalesce
        | ast::BinaryOp::Add
        | ast::BinaryOp::Subtract
        | ast::BinaryOp::Multiply
        | ast::BinaryOp::Divide
        | ast::BinaryOp::Mod
        | _ => return None,
    };
    Some(Instruction::Compare {
        op: comparison,
        to,
        a: left,
        b: right,
    })
}

/// The instruction of an operator that gives a number.
fn arithmetic(op: ast::BinaryOp) -> Option<BinaryOp> {
    match op {
        ast::BinaryOp::Add => Some(BinaryOp::Add),
        ast::BinaryOp::Subtract => Some(BinaryOp::Subtract),
        ast::BinaryOp::Multiply => Some(BinaryOp::Multiply),
        ast::BinaryOp::Divide => Some(BinaryOp::Divide),
        ast::BinaryOp::Mod => Some(BinaryOp::Remainder),
        ast::BinaryOp::Coalesce => Some(BinaryOp::Coalesce),
        ast::BinaryOp::Or
        | ast::BinaryOp::And
        | ast::BinaryOp::Equal
        | ast::BinaryOp::NotEqual
        | ast::BinaryOp::Less
        | ast::BinaryOp::LessOrEqual
        | ast::BinaryOp::Greater
        | ast::BinaryOp::GreaterOrEqual
        | _ => None,
    }
}

/// The word of `long`, `short` or `flat` (ADR 0014, "Values").
fn side(name: &str) -> u32 {
    match name {
        "long" => 1,
        "short" => 2,
        _ => 0,
    }
}
