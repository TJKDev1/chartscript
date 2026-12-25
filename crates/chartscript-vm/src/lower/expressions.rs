//! Expressions.
//!
//! Each operation is paid for where a run in source order gets to it: after its operands, and
//! before the jump that skips the side `and`, `or` and `if` leave out.

use chartscript_check::builtins::{Builtin, BuiltinKind, ConstantType, ValueType};
use chartscript_check::{DeclarationKind, Resolution, Type, TypeKind};
use chartscript_maths::NA;
use chartscript_syntax::ast::{
    self, AstNode, BinaryExpr, ElseExprBranch, Expr, IfExpr, IsNaExpr, Literal, NameExpr, UnaryExpr,
};
use chartscript_syntax::{Span, SyntaxKind, SyntaxToken};

use super::inputs::{side, without_brackets};
use super::{Lowered, Lowerer, Stop, all_at};
use crate::colors::{Role, WrittenColor};
use crate::instruction::{BinaryOp, Comparison, Equality, Instruction, UnaryOp};
use crate::ir::{Address, Global, Op, Target};
use crate::missing::Missing;
use crate::outputs::{Dash, Named, Place, PlotKind, Shape};
use crate::prices;
use crate::program::BarField;
use crate::registers::{Num, Registers, Size, Word};
use crate::settings::Side;
use crate::strategy::AccountField;

/// The file an operand of a comparison is in.
enum Compared {
    Nums,
    Words,
    Texts,
    /// The word file too, where `na` is the same as nothing.
    Colors,
}

/// Where a value goes. The expression that gives it may not read that place, because part of the
/// value can get there before the rest is worked out.
#[derive(Clone, Copy, Debug)]
pub(super) struct Goal {
    pub(super) into: Registers<Address>,
    pub(super) size: Size,
    /// What putting it there costs, unless that's paid for elsewhere.
    pub(super) units: Option<u32>,
    /// If the value is a list, the type of its items. The place is then an entry to make stand for it.
    pub(super) items: Option<Type>,
}

impl Goal {
    /// The place `into` of a value of `size` that's part of another, which pays for it.
    pub(super) const fn part(into: Registers<Address>, size: Size) -> Self {
        Self {
            into,
            size,
            units: None,
            items: None,
        }
    }

    /// The place `into` of a value of `size` that an assignment or a `return` gives.
    pub(super) const fn given(into: Registers<Address>, size: Size) -> Self {
        Self {
            into,
            size,
            units: Some(prices::giving(size.values())),
            items: None,
        }
    }

    /// The same for a value whose items have type `item` if it's a list.
    pub(super) const fn with_items(self, item: Option<Type>) -> Self {
        Self {
            items: item,
            ..self
        }
    }
}

impl<'a> Lowerer<'a> {
    /// Works out `expr` and says where its value is: where a name's value already is, or in fresh
    /// registers. `span` is where to report a bug if the tree has no expression here.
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
        if let Some(units) = goal.units {
            self.pay(units, span);
        }
        if let Some(item) = goal.items {
            return self.choose_list(goal.into, found, item, span);
        }
        self.copy(goal.into, found, goal.size, span);
        Ok(())
    }

    /// Works out `expr` and says where its value is. It may use `hint` for the result, or not: the
    /// caller checks where the value is.
    fn evaluate(
        &mut self,
        written: Option<Expr<'a>>,
        span: Span,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        match written.and_then(without_brackets) {
            Some(Expr::Binary(binary)) => self.binary(binary, hint),
            Some(Expr::Unary(unary)) => self.unary(unary, hint),
            Some(Expr::IsNa(test)) => self.is_na(test, hint),
            Some(Expr::If(choice)) => self.if_expression(choice, hint),
            Some(Expr::Postfix(postfix)) => self.postfix(postfix, hint),
            Some(leaf @ (Expr::Name(_) | Expr::Literal(_) | Expr::Text(_))) => {
                self.evaluate_leaf(leaf, hint)
            }
            Some(Expr::Paren(_) | _) | None => Err(Stop::Bug(span)),
        }
    }

    /// Works out a name, a literal or a text. `evaluate` takes native stack at every level of nesting, so this is a
    /// function of its own.
    fn evaluate_leaf(
        &mut self,
        leaf: Expr<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        match leaf {
            Expr::Name(name) => self.name(name, hint),
            Expr::Literal(literal) => self.literal(literal),
            Expr::Text(text) => self.text(text, hint),
            Expr::Binary(_)
            | Expr::Unary(_)
            | Expr::IsNa(_)
            | Expr::If(_)
            | Expr::Postfix(_)
            | Expr::Paren(_)
            | _ => Err(Stop::Bug(leaf.syntax().span())),
        }
    }

    /// `hint`, or fresh registers of `size`.
    pub(super) fn hint_or_fresh(
        &mut self,
        hint: Option<Registers<Address>>,
        size: Size,
    ) -> Registers<Address> {
        hint.unwrap_or_else(|| self.fresh(size))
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
            let text = literal.token().map(SyntaxToken::text);
            let color = text.and_then(WrittenColor::literal);
            return Ok(self.constant_color(color.ok_or(Stop::Bug(span))?));
        }
        if kind == SyntaxKind::Timeframe {
            return self.missing(Missing::Values(ValueType::Timeframe), span);
        }
        let number = literal.number().ok_or(Stop::Bug(span))?;
        Ok(self.constant_num(number))
    }

    pub(super) fn constant_num(&mut self, value: f64) -> Registers<Address> {
        all_at(self.globals.num(Global::Constant(value)).0)
    }

    pub(super) fn constant_word(&mut self, value: u32) -> Registers<Address> {
        all_at(self.globals.word(Global::Constant(value)).0)
    }

    /// Where the value of a name is. Only `position`, which is worked out, uses the hint.
    fn name(
        &mut self,
        name: NameExpr<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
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
            Some(Resolution::Builtin(builtin)) if builtin.name == "position" => {
                Ok(self.position(hint, span))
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
            let name = builtin.name;
            let word = match ty {
                ConstantType::Color => {
                    let role = Role::named(name).ok_or(Stop::Bug(span))?;
                    return Ok(self.constant_color(WrittenColor::role(role)));
                }
                ConstantType::Side => side(name).map(Side::word),
                ConstantType::Dash => Dash::named(name).map(Named::word),
                ConstantType::PlotKind => PlotKind::named(name).map(Named::word),
                ConstantType::Shape => Shape::named(name).map(Named::word),
                ConstantType::Place => Place::named(name).map(Named::word),
                _ => None,
            };
            return Ok(self.constant_word(word.ok_or(Stop::Bug(span))?));
        }
        if builtin.name == "equity" {
            return Ok(self.account_value(AccountField::Equity));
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
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = unary.syntax().span();
        let op = unary.op().ok_or(Stop::Bug(span))?;
        let at = unary.operator().map_or(span, SyntaxToken::span);
        let size = match op {
            ast::UnaryOp::Not => Size::WORD,
            ast::UnaryOp::Negate => Size::NUM,
            _ => return Err(Stop::Bug(span)),
        };
        let result = self.hint_or_fresh(hint, size);
        let mark = self.mark();
        let x = self.value(unary.operand(), span)?;
        self.release(mark);
        let instruction = if op == ast::UnaryOp::Not {
            Instruction::Not {
                to: result.word,
                x: x.word,
            }
        } else {
            Instruction::Unary {
                op: UnaryOp::Negate,
                to: result.num,
                x: x.num,
            }
        };
        self.emit(prices::OPERATION, at, instruction);
        Ok(result)
    }

    /// `x is na` or `x is not na`.
    fn is_na(
        &mut self,
        test: IsNaExpr<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = test.syntax().span();
        let operand = test.operand();
        let is_color = operand.and_then(|found| self.type_of(found)) == Some(ValueType::Color);
        let result = self.hint_or_fresh(hint, Size::WORD);
        let mark = self.mark();
        let x = self.value(operand, span)?;
        self.release(mark);
        let is_na = if is_color {
            // The word of `na` is 0, and so is that of `false`.
            Instruction::Not {
                to: result.word,
                x: x.word,
            }
        } else {
            Instruction::IsNa {
                to: result.word,
                x: x.num,
            }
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
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = binary.syntax().span();
        let first_op = binary.steps().next().and_then(|step| step.op());
        match first_op.ok_or(Stop::Bug(span))? {
            ast::BinaryOp::Or | ast::BinaryOp::And => self.logic(binary, hint),
            ast::BinaryOp::Equal
            | ast::BinaryOp::NotEqual
            | ast::BinaryOp::Less
            | ast::BinaryOp::LessOrEqual
            | ast::BinaryOp::Greater
            | ast::BinaryOp::GreaterOrEqual => self.comparison(binary, hint),
            ast::BinaryOp::Coalesce
            | ast::BinaryOp::Add
            | ast::BinaryOp::Subtract
            | ast::BinaryOp::Multiply
            | ast::BinaryOp::Divide
            | ast::BinaryOp::Mod => self.arithmetic_chain(binary, hint),
            _ => Err(Stop::Bug(span)),
        }
    }

    /// `a + b - c`, `a * b` or `a ?? b`, on numbers, `a ?? b` on colours, and `a + b` on texts.
    fn arithmetic_chain(
        &mut self,
        binary: BinaryExpr<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = binary.syntax().span();
        let ty = self.type_of(Expr::Binary(binary));
        let size = match ty {
            // Nothing fixes the type of a bare `na`, which is a number then.
            None | Some(ValueType::Number | ValueType::Fraction | ValueType::Risk) => Size::NUM,
            Some(ValueType::Color) => Size::WORD,
            Some(ValueType::Text) => Size::TEXT,
            Some(_) => return Err(Stop::Bug(span)),
        };
        let result = self.hint_or_fresh(hint, size);
        let mark = self.mark();
        let mut left = self.value(binary.first(), span)?;
        for step in binary.steps() {
            let right = self.value(step.operand, span)?;
            self.release(mark);
            let op = step.op().and_then(arithmetic).ok_or(Stop::Bug(span))?;
            let instruction = operator_on(ty, op, result, (left, right)).ok_or(Stop::Bug(span))?;
            self.emit(prices::OPERATION, step.operator.span(), instruction);
            left = result;
        }
        Ok(result)
    }

    /// `a and b` or `a or b`, which leave out what's on the right when the left decides. Every
    /// operator costs its unit, also one whose right side is left out.
    fn logic(
        &mut self,
        binary: BinaryExpr<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = binary.syntax().span();
        let result = self.hint_or_fresh(hint, Size::WORD);
        let mark = self.mark();
        self.value_into(binary.first(), span, Goal::part(result, Size::WORD))?;
        self.release(mark);
        for step in binary.steps() {
            let decided = self.new_label();
            let skip = Instruction::JumpIf {
                condition: result.word,
                is: step.op() == Some(ast::BinaryOp::Or),
                target: Target::Label(decided),
            };
            self.emit(prices::OPERATION, step.operator.span(), skip);
            self.value_into(step.operand, span, Goal::part(result, Size::WORD))?;
            self.release(mark);
            self.step(0, span, Op::Label(decided));
        }
        Ok(result)
    }

    /// What a comparison at `span` whose first operand is `first` compares.
    fn compared(&mut self, first: Option<Expr<'a>>, span: Span) -> Lowered<Compared> {
        Ok(match first.and_then(|operand| self.type_of(operand)) {
            None | Some(ValueType::Number | ValueType::Fraction | ValueType::Risk) => {
                Compared::Nums
            }
            Some(
                ValueType::Bool
                | ValueType::Side
                | ValueType::Dash
                | ValueType::PlotKind
                | ValueType::Shape
                | ValueType::Place,
            ) => Compared::Words,
            Some(ValueType::Color) => Compared::Colors,
            Some(ValueType::Text) => Compared::Texts,
            Some(ty @ (ValueType::Timeframe | ValueType::Symbol)) => {
                return self.missing(Missing::Values(ty), span);
            }
            Some(_) => return Err(Stop::Bug(span)),
        })
    }

    /// `a < b`, `a == b` and the like, which never chain (GRAMMAR.md §4).
    fn comparison(
        &mut self,
        binary: BinaryExpr<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = binary.syntax().span();
        let first = binary.first();
        let step = binary.steps().next().ok_or(Stop::Bug(span))?;
        let file = self.compared(first, span)?;
        let result = self.hint_or_fresh(hint, Size::WORD);
        let mark = self.mark();
        let a = self.value(first, span)?;
        let b = self.value(step.operand, span)?;
        self.release(mark);
        let op = step.op().ok_or(Stop::Bug(span))?;
        let equality = if op == ast::BinaryOp::NotEqual {
            Equality::NotEqual
        } else {
            Equality::Equal
        };
        let to = result.word;
        let instruction = match file {
            Compared::Nums => compare_nums(op, to, a.num, b.num).ok_or(Stop::Bug(span))?,
            Compared::Words => Instruction::CompareWords {
                op: equality,
                to,
                a: a.word,
                b: b.word,
            },
            Compared::Texts => Instruction::CompareTexts {
                op: equality,
                to,
                a: a.text,
                b: b.text,
            },
            Compared::Colors => Instruction::CompareColors {
                op: equality,
                to,
                a: a.word,
                b: b.word,
            },
        };
        self.emit(prices::OPERATION, step.operator.span(), instruction);
        Ok(result)
    }

    /// `if a then b else c`, whose `else if`s are each an `if` expression in the `else` of the one
    /// before (GRAMMAR.md §4), so each pays for itself and for the value it gives.
    fn if_expression(
        &mut self,
        choice: IfExpr<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let span = choice.syntax().span();
        let known = self.checked.types().of_expression(choice.syntax().id());
        let ty = known.ok_or(Stop::Bug(span))?;
        let size = self.size_of(ty, span)?;
        let result = self.place_for(ty, size, hint, span)?;
        let goal = Goal::part(result, size).with_items(self.item_type(ty));
        let colors = self.new_choice(ty, size, span);
        let mark = self.mark();
        let end = self.new_label();
        for branch in choice.branches() {
            let at = branch.syntax().span();
            let condition = self.value(branch.condition(), at)?.word;
            self.release(mark);
            let next = self.new_label();
            let skip = Instruction::JumpIf {
                condition,
                is: false,
                target: Target::Label(next),
            };
            self.emit(prices::giving(size.values()), at, skip);
            self.value_into(branch.value(), at, goal)?;
            self.add_choice(colors, result.word, at);
            self.release(mark);
            let target = Target::Label(end);
            self.emit(0, at, Instruction::Jump { target });
            self.step(0, at, Op::Label(next));
        }
        let otherwise = choice.else_branch().and_then(ElseExprBranch::value);
        self.value_into(otherwise, span, goal)?;
        self.add_choice(colors, result.word, span);
        self.release(mark);
        self.step(0, span, Op::Label(end));
        self.end_choice(colors, result.word, span);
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

/// `to = a op b`, where `ty` is the type of all three, or `None` for a bare `na`, which is a number. Gives `None` if no
/// value of that type has the operator. The checker refuses those. Without this, such a value would be read as a number
/// from a register that belongs to another value.
fn operator_on(
    ty: Option<ValueType>,
    op: BinaryOp,
    to: Registers<Address>,
    (a, b): (Registers<Address>, Registers<Address>),
) -> Option<Instruction<Address, Target>> {
    match (ty, op) {
        (None | Some(ValueType::Number | ValueType::Fraction | ValueType::Risk), _) => {
            Some(Instruction::Binary {
                op,
                to: to.num,
                a: a.num,
                b: b.num,
            })
        }
        (Some(ValueType::Text), BinaryOp::Add) => Some(Instruction::JoinTexts {
            to: to.text,
            a: a.text,
            b: b.text,
        }),
        (Some(ValueType::Color), BinaryOp::Coalesce) => Some(Instruction::CoalesceColors {
            to: to.word,
            a: a.word,
            b: b.word,
        }),
        _ => None,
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

#[cfg(test)]
mod tests {
    use chartscript_check::builtins::ValueType;

    use super::operator_on;
    use crate::instruction::{BinaryOp, Instruction};
    use crate::ir::Address;
    use crate::lower::all_at;
    use crate::registers::{Num, Text, Word};

    // LANGUAGE.md §7: numbers have every operator, colours `??` and texts `+`. No script gets here with another, because
    // the checker refuses it.
    #[test]
    fn a_type_has_its_own_operators() {
        let [to, a, b] = [1, 2, 3].map(Address::Local);
        let on = |ty, op| operator_on(ty, op, all_at(to), (all_at(a), all_at(b)));
        let numbers = [
            None,
            Some(ValueType::Number),
            Some(ValueType::Fraction),
            Some(ValueType::Risk),
        ];
        for op in [
            BinaryOp::Add,
            BinaryOp::Subtract,
            BinaryOp::Multiply,
            BinaryOp::Divide,
            BinaryOp::Remainder,
            BinaryOp::Coalesce,
        ] {
            for ty in numbers {
                let expected = Instruction::Binary {
                    op,
                    to: Num(to),
                    a: Num(a),
                    b: Num(b),
                };
                assert_eq!(on(ty, op), Some(expected), "{op:?} on {ty:?}");
            }
            let join = Instruction::JoinTexts {
                to: Text(to),
                a: Text(a),
                b: Text(b),
            };
            let expected = (op == BinaryOp::Add).then_some(join);
            assert_eq!(on(Some(ValueType::Text), op), expected, "{op:?} on texts");
            let coalesce = Instruction::CoalesceColors {
                to: Word(to),
                a: Word(a),
                b: Word(b),
            };
            let of_colors = (op == BinaryOp::Coalesce).then_some(coalesce);
            assert_eq!(
                on(Some(ValueType::Color), op),
                of_colors,
                "{op:?} on colours"
            );
            assert_eq!(on(Some(ValueType::Bool), op), None, "{op:?} on bools");
        }
    }
}
