//! The types of expressions: names, literals, text and operators (LANGUAGE.md §5 and §7).

use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AstNode, BinaryExpr, BinaryOp, BinaryStep, ElseExprBranch, Expr, IfExpr, IsNaExpr, Literal,
    NameExpr, Text, TextPart, UnaryExpr, UnaryOp,
};
use chartscript_syntax::{Span, SyntaxKind, SyntaxToken};

use super::checker::{Checker, Expect, Place, Typed, constant_named, span_of};
use super::table::{Slot, TypeTable};
use super::{Field, Type};
use crate::builtins::{Builtin, BuiltinKind, Returns, ValueType};
use crate::errors::{Arity, Keyword, Operator, TypeError};
use crate::names::{DeclarationId, DeclarationKind, Resolution};
use crate::work::{Counted as _, count_steps};

/// A value and the source it spans, for an error about it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spanned {
    pub(super) typed: Typed,
    pub(super) span: Span,
}

/// An operator between two values. An error names it as an [`Operator`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BinaryOperator {
    And,
    Or,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Coalesce,
    Add,
    Subtract,
    Multiply,
    Divide,
    Mod,
}

/// What a postfix expression has so far: a value, or something to call.
#[derive(Clone, Copy, Debug)]
pub(super) enum Operand {
    Value(Typed),
    /// A built-in function, before its call.
    Builtin(&'static Builtin),
    /// A function the script declares, before its call.
    Function(DeclarationId),
    /// A library's name, before `.` and one of its functions.
    Library,
    /// A function from a library, whose type isn't known until libraries are (#43).
    LibraryFunction,
    /// A list method, before its call.
    Method {
        list: Type,
        method: &'static Builtin,
    },
}

impl Operand {
    pub(super) const fn unknown() -> Self {
        Self::Value(Typed::unknown())
    }
}

impl<'a> Checker<'a> {
    /// The type of `value`, or unknown when it's missing. A call that gives no value is an error
    /// here, as everywhere a value is needed.
    pub(super) fn expr(&mut self, value: Option<Expr<'a>>, expect: Expect) -> Typed {
        count_steps(1);
        let Some(expr) = value else {
            return Typed::unknown();
        };
        let typed = match expr {
            Expr::Binary(binary) => self.binary(binary),
            Expr::Unary(unary) => self.unary(unary, expect),
            Expr::IsNa(test) => self.is_na(test),
            Expr::If(choice) => self.if_expr(choice, expect),
            Expr::Postfix(postfix) => self.postfix(postfix, Place::Value),
            Expr::Paren(paren) => self.expr(paren.expr(), expect),
            Expr::Name(name) => {
                let operand = self.name(name, expect);
                self.value_of(operand, name.syntax().span())
            }
            Expr::Literal(literal) => self.literal(literal, expect),
            Expr::Text(text) => self.text(text),
            _ => Typed::unknown(),
        };
        self.note_expression_type(expr.syntax().id(), typed.ty);
        typed
    }

    /// What the name `name` means: a value, or a function or library to call.
    pub(super) fn name(&mut self, name: NameExpr<'a>, expect: Expect) -> Operand {
        let node = name.syntax().id();
        let span = name.syntax().span();
        match self.names.resolution(node) {
            Some(Resolution::Builtin(builtin)) => match builtin.kind {
                BuiltinKind::Function => Operand::Builtin(builtin),
                BuiltinKind::Constant(_) | BuiltinKind::Value => match builtin.signature {
                    Some(signature) => Operand::Value(Typed::of(self.returned(signature.returns))),
                    None => Operand::unknown(),
                },
                BuiltinKind::Method | BuiltinKind::Reserved => Operand::unknown(),
            },
            Some(Resolution::Declared(id)) => {
                let text = name.name().map_or("", |token| token.text());
                if let Some(expected) = expect.ty
                    && let Some(constant) = constant_named(text, self.version)
                    && let BuiltinKind::Constant(ty) = constant.kind
                    && self.table.is(expected, ty.value_type())
                {
                    self.constants.push((node, constant));
                    return Operand::Value(Typed::of(TypeTable::value(ty.value_type())));
                }
                self.declared_name(id, span, expect)
            }
            Some(Resolution::Unresolved) | None => Operand::unknown(),
        }
    }

    /// The value an operand stands for, with an error for a function or a library that isn't
    /// called.
    pub(super) fn value_of(&mut self, operand: Operand, span: Span) -> Typed {
        let error = match operand {
            Operand::Value(typed) => return typed,
            Operand::LibraryFunction => return Typed::unknown(),
            Operand::Builtin(builtin) => {
                let takes_nothing = builtin.signature.is_some_and(|signature| {
                    signature.params.is_empty() && signature.returns != Returns::NewRecord
                });
                let arguments = if takes_nothing {
                    Arity::None
                } else {
                    Arity::Some
                };
                TypeError::FunctionAsValue { arguments }
            }
            Operand::Function(_) => TypeError::FunctionAsValue {
                arguments: Arity::Some,
            },
            Operand::Library => TypeError::LibraryAsValue,
            Operand::Method { .. } => TypeError::MethodNotCalled,
        };
        self.type_error(span, error);
        Typed::unknown()
    }

    /// What a name the script declares means.
    fn declared_name(&mut self, id: DeclarationId, span: Span, expect: Expect) -> Operand {
        let Some(declaration) = self.names.declaration(id) else {
            return Operand::unknown();
        };
        if declaration.skipped {
            return Operand::unknown();
        }
        match declaration.kind {
            DeclarationKind::Function => Operand::Function(id),
            DeclarationKind::Library => Operand::Library,
            DeclarationKind::Input
            | DeclarationKind::Let
            | DeclarationKind::State
            | DeclarationKind::Parameter
            | DeclarationKind::LoopVariable => {
                let typed = self.declared(id).unwrap_or_else(Typed::unknown);
                if self.table.is(typed.ty, ValueType::Risk) && !expect.risk {
                    self.type_error(span, TypeError::RiskOutsideOrder);
                    return Operand::unknown();
                }
                Operand::Value(typed)
            }
        }
    }

    /// The type a built-in gives, for one that needs nothing from its arguments.
    pub(super) fn returned(&mut self, returns: Returns) -> Type {
        match returns {
            Returns::Nothing => TypeTable::nothing(),
            Returns::Value(value) => TypeTable::value(value),
            Returns::Record(fields) => self.fixed_record(fields),
            Returns::ListOfRecords(fields) => {
                let item = self.fixed_record(fields);
                self.table.list(item)
            }
            Returns::NewList => {
                let item = self.table.var(false);
                self.table.list(item)
            }
            Returns::SameAsArgument(_) | Returns::NewRecord | Returns::Item => TypeTable::unknown(),
        }
    }

    fn fixed_record(&mut self, written: &[(&str, ValueType)]) -> Type {
        let fields = written
            .iter()
            .map(|(name, ty)| Field {
                name: self.table.field_name(name),
                ty: TypeTable::value(*ty),
            })
            .collect();
        self.table.record(fields)
    }

    fn literal(&mut self, literal: Literal<'a>, expect: Expect) -> Typed {
        let value = match literal.token().map(SyntaxToken::kind) {
            Some(SyntaxKind::Number) => ValueType::Number,
            Some(SyntaxKind::Percent) => ValueType::Fraction,
            Some(SyntaxKind::Timeframe) => ValueType::Timeframe,
            Some(SyntaxKind::Color) => ValueType::Color,
            Some(SyntaxKind::TrueKw | SyntaxKind::FalseKw) => ValueType::Bool,
            Some(SyntaxKind::Risk) if expect.risk => ValueType::Risk,
            Some(SyntaxKind::Risk) => {
                self.type_error(literal.syntax().span(), TypeError::RiskOutsideOrder);
                return Typed::unknown();
            }
            Some(SyntaxKind::NaKw) => {
                return Typed {
                    ty: self.table.var(true),
                    constant: true,
                };
            }
            _ => return Typed::unknown(),
        };
        Typed {
            ty: TypeTable::value(value),
            constant: true,
        }
    }

    /// Text, and the values put in it (LANGUAGE.md §4).
    fn text(&mut self, text: Text<'a>) -> Typed {
        let mut constant = true;
        for part in text.parts().counted() {
            let TextPart::Interpolation(interpolation) = part else {
                continue;
            };
            constant = false;
            let value = interpolation.expr();
            let typed = self.expr(value, Expect::default());
            if let Some(decimals) = interpolation.decimals()
                && !self.accepts(typed.ty, ValueType::Number)
            {
                self.type_error_with(decimals.span(), |table, kept| {
                    let found = table.describe(typed.ty, kept);
                    TypeError::DecimalsOnNonNumber { found }
                });
            } else if !self.prints(typed.ty) {
                self.type_error_with(span_of(value), |table, kept| {
                    let found = table.describe(typed.ty, kept);
                    TypeError::NotPrintable { found }
                });
            }
        }
        Typed {
            ty: TypeTable::value(ValueType::Text),
            constant,
        }
    }

    /// Whether a value of type `ty` prints in text: a number, text, a bool or a timeframe.
    fn prints(&self, ty: Type) -> bool {
        if self.table.is_var(ty) || self.table.is_unknown(ty) {
            return true;
        }
        matches!(
            self.value_type(ty),
            Some(ValueType::Number | ValueType::Text | ValueType::Bool | ValueType::Timeframe)
        )
    }

    fn unary(&mut self, unary: UnaryExpr<'a>, expect: Expect) -> Typed {
        let operand = unary.operand();
        // `-3R` is a multiple of the stop wherever `3R` may be one.
        let inner = Expect {
            ty: None,
            risk: expect.risk && unary.op() == Some(UnaryOp::Negate),
        };
        let typed = self.expr(operand, inner);
        let side = Spanned {
            typed,
            span: span_of(operand),
        };
        match unary.op() {
            Some(UnaryOp::Not) => {
                self.bool_operand(side, Operator::Not);
                Typed::of(TypeTable::value(ValueType::Bool))
            }
            Some(UnaryOp::Negate) => {
                let negatable = self.table.is(typed.ty, ValueType::Risk)
                    || self.number_or_fraction(typed.ty, ValueType::Number);
                if negatable {
                    typed
                } else {
                    self.operand_error(side, Operator::Negate);
                    Typed::unknown()
                }
            }
            Some(_) | None => Typed::unknown(),
        }
    }

    fn is_na(&mut self, test: IsNaExpr<'a>) -> Typed {
        let operand = test.operand();
        let typed = self.expr(operand, Expect::default());
        let operator = if test.is_negated() {
            Operator::IsNotNa
        } else {
            Operator::IsNa
        };
        let side = Spanned {
            typed,
            span: span_of(operand),
        };
        self.can_be_na(side, operator);
        Typed::of(TypeTable::value(ValueType::Bool))
    }

    /// Checks a value can be `na`: a number or a colour (ADR 0005).
    fn can_be_na(&mut self, side: Spanned, operator: Operator) {
        let na = self.table.var(true);
        if self.table.unify(side.typed.ty, na).is_err() {
            self.type_error_with(side.span, |table, kept| {
                let found = table.describe(side.typed.ty, kept);
                TypeError::NeverNa { operator, found }
            });
        }
    }

    fn if_expr(&mut self, choice: IfExpr<'a>, expect: Expect) -> Typed {
        let mut values: Vec<Option<Expr<'a>>> = Vec::new();
        for branch in choice.branches().counted() {
            self.condition(branch.condition(), Keyword::If);
            values.push(branch.value());
        }
        values.push(choice.else_branch().and_then(ElseExprBranch::value));
        let inner = Expect {
            ty: expect.ty,
            risk: false,
        };
        // ADR 0004: with nothing expected from outside, the branches that aren't the script's own
        // names go first, and give the type the others expect.
        let mut types: Vec<Option<Typed>> = core::iter::repeat_n(None, values.len()).collect();
        for (value, slot) in values.iter().zip(types.iter_mut()) {
            if expect.ty.is_some() || !self.names_a_constant(*value) {
                *slot = Some(self.expr(*value, inner));
            }
        }
        let first = types.iter().flatten().next().map(|typed| typed.ty);
        let rest = Expect {
            ty: expect.ty.or(first),
            risk: false,
        };
        for (value, slot) in values.iter().zip(types.iter_mut()) {
            if slot.is_none() {
                *slot = Some(self.expr(*value, rest));
            }
        }
        self.branches(&values, &types)
    }

    /// The type the branches of an `if` share, with an error for each that has another.
    fn branches(&mut self, values: &[Option<Expr<'a>>], types: &[Option<Typed>]) -> Typed {
        let mut branches = values.iter().zip(types.iter().flatten());
        let Some((_, first)) = branches.next() else {
            return Typed::unknown();
        };
        let result = first.ty;
        for (value, typed) in branches {
            if let Err(mismatch) = self.table.unify(result, typed.ty) {
                let span = span_of(*value);
                if !self.report_if_too_large(mismatch, span) {
                    self.type_error_with(span, |table, kept| TypeError::BranchesDiffer {
                        first: table.describe(result, kept),
                        found: table.describe(typed.ty, kept),
                    });
                }
            }
        }
        Typed::of(result)
    }

    /// Whether `value` is a name the script declares that a constant has too, which an expected
    /// type may turn into the constant (ADR 0004).
    pub(super) fn names_a_constant(&self, value: Option<Expr<'a>>) -> bool {
        let Some(Expr::Name(name)) = value else {
            return false;
        };
        let declared = matches!(
            self.names.resolution(name.syntax().id()),
            Some(Resolution::Declared(_))
        );
        let text = name.name().map_or("", |token| token.text());
        declared && constant_named(text, self.version).is_some()
    }

    fn binary(&mut self, binary: BinaryExpr<'a>) -> Typed {
        let steps: Vec<BinaryStep<'a>> = binary.steps().counted().collect();
        let first = binary.first();
        if let [step] = steps.as_slice()
            && let Some(operator @ (BinaryOperator::Equal | BinaryOperator::NotEqual)) =
                step.op().and_then(operator_of)
        {
            return self.equality(first, step.operand, operator);
        }
        let mut left = Spanned {
            typed: self.expr(first, Expect::default()),
            span: span_of(first),
        };
        for step in steps {
            let right = Spanned {
                typed: self.expr(step.operand, Expect::default()),
                span: span_of(step.operand),
            };
            let typed = match step.op().and_then(operator_of) {
                Some(operator) => self.apply(operator, left, right),
                None => Typed::unknown(),
            };
            left = Spanned {
                typed,
                span: Span::new(left.span.start, right.span.end),
            };
        }
        left.typed
    }

    fn apply(&mut self, operator: BinaryOperator, left: Spanned, right: Spanned) -> Typed {
        match operator {
            BinaryOperator::And | BinaryOperator::Or => {
                self.bool_operand(left, operator.named());
                self.bool_operand(right, operator.named());
                Typed::of(TypeTable::value(ValueType::Bool))
            }
            BinaryOperator::Less
            | BinaryOperator::LessOrEqual
            | BinaryOperator::Greater
            | BinaryOperator::GreaterOrEqual => {
                for side in [left, right] {
                    if !self.number_or_fraction(side.typed.ty, ValueType::Number) {
                        self.operand_error(side, operator.named());
                    }
                }
                Typed::of(TypeTable::value(ValueType::Bool))
            }
            BinaryOperator::Coalesce => self.coalesce(left, right),
            BinaryOperator::Equal | BinaryOperator::NotEqual => {
                self.check_equality_sides(operator, left, right);
                Typed::of(TypeTable::value(ValueType::Bool))
            }
            BinaryOperator::Add
            | BinaryOperator::Subtract
            | BinaryOperator::Multiply
            | BinaryOperator::Divide
            | BinaryOperator::Mod => self.arithmetic(operator, left, right),
        }
    }

    /// `==` or `!=`, checking a side that's a constant's name after the other (ADR 0004). When
    /// both are, the order makes no difference: a script can't give a constant's name to a value
    /// of the constant's type, so neither side can turn the other into a constant.
    fn equality(
        &mut self,
        first: Option<Expr<'a>>,
        second: Option<Expr<'a>>,
        operator: BinaryOperator,
    ) -> Typed {
        let flipped = self.names_a_constant(first);
        let (before, after) = if flipped {
            (second, first)
        } else {
            (first, second)
        };
        let checked = self.expr(before, Expect::default());
        let expect = Expect {
            ty: Some(checked.ty),
            risk: false,
        };
        let other = self.expr(after, expect);
        let (left_typed, right_typed) = if flipped {
            (other, checked)
        } else {
            (checked, other)
        };
        let left = Spanned {
            typed: left_typed,
            span: span_of(first),
        };
        let right = Spanned {
            typed: right_typed,
            span: span_of(second),
        };
        self.check_equality_sides(operator, left, right);
        Typed::of(TypeTable::value(ValueType::Bool))
    }

    /// Checks the two sides of `==` or `!=` have one type that it compares (LANGUAGE.md §7).
    fn check_equality_sides(&mut self, operator: BinaryOperator, left: Spanned, right: Spanned) {
        for side in [left, right] {
            if matches!(
                self.table.slot(side.typed.ty),
                Slot::Record(_) | Slot::List(_)
            ) {
                self.type_error_with(side.span, |table, kept| TypeError::NotComparable {
                    operator: operator.named(),
                    found: table.describe(side.typed.ty, kept),
                });
                return;
            }
        }
        self.unify_sides(operator, left, right);
    }

    /// Checks two sides have one type, with an error at the right side if not.
    fn unify_sides(&mut self, operator: BinaryOperator, left: Spanned, right: Spanned) -> bool {
        match self.table.unify(left.typed.ty, right.typed.ty) {
            Ok(()) => true,
            Err(mismatch) => {
                if !self.report_if_too_large(mismatch, right.span) {
                    let span = Span::new(left.span.start, right.span.end);
                    self.type_error_with(span, |table, kept| TypeError::SidesDiffer {
                        operator: operator.named(),
                        left: table.describe(left.typed.ty, kept),
                        right: table.describe(right.typed.ty, kept),
                    });
                }
                false
            }
        }
    }

    /// `x ?? y`: `y` when `x` is `na`. Both sides are numbers or both colours.
    fn coalesce(&mut self, left: Spanned, right: Spanned) -> Typed {
        if self.unify_sides(BinaryOperator::Coalesce, left, right) {
            self.can_be_na(left, Operator::Coalesce);
        }
        Typed::of(left.typed.ty)
    }

    /// Checks a side of `and`, `or` or `not` is a bool.
    fn bool_operand(&mut self, side: Spanned, operator: Operator) {
        if !self.accepts(side.typed.ty, ValueType::Bool) {
            self.operand_error(side, operator);
        }
    }

    pub(super) fn operand_error(&mut self, side: Spanned, operator: Operator) {
        self.type_error_with(side.span, |table, kept| {
            let found = table.describe(side.typed.ty, kept);
            TypeError::OperandType { operator, found }
        });
    }

    /// Whether `ty` is a number or a fraction, making it `default` if it isn't known yet.
    fn number_or_fraction(&mut self, ty: Type, default: ValueType) -> bool {
        if self.table.is_var(ty) {
            return self.accepts(ty, default);
        }
        self.table.is_unknown(ty)
            || matches!(
                self.value_type(ty),
                Some(ValueType::Number | ValueType::Fraction)
            )
    }

    /// `+`, `-`, `*`, `/` and `mod` (LANGUAGE.md §5, "fraction"; §7).
    pub(super) fn arithmetic(
        &mut self,
        operator: BinaryOperator,
        left: Spanned,
        right: Spanned,
    ) -> Typed {
        if operator == BinaryOperator::Add
            && let Some(joined) = self.join_text(left, right)
        {
            return joined;
        }
        // A side not known yet takes the other's type, or is a number.
        for (side, other) in [(left, right), (right, left)] {
            let default = if self.table.is(other.typed.ty, ValueType::Fraction)
                && matches!(operator, BinaryOperator::Add | BinaryOperator::Subtract)
            {
                ValueType::Fraction
            } else {
                ValueType::Number
            };
            if !self.number_or_fraction(side.typed.ty, default) {
                self.operand_error(side, operator.named());
                return Typed::unknown();
            }
        }
        if self.table.is_unknown(left.typed.ty) || self.table.is_unknown(right.typed.ty) {
            return Typed::unknown();
        }
        let result = self.fraction_rule(operator, left, right);
        result.map_or_else(Typed::unknown, |ty| Typed {
            ty: TypeTable::value(ty),
            constant: left.typed.constant && right.typed.constant,
        })
    }

    /// The type of `left operator right`, with numbers and fractions on both sides, or `None`
    /// after an error. A fraction times or divided by a constant stays a fraction, and by any
    /// other number is a number (LANGUAGE.md §5).
    fn fraction_rule(
        &mut self,
        operator: BinaryOperator,
        left: Spanned,
        right: Spanned,
    ) -> Option<ValueType> {
        let left_fraction = self.table.is(left.typed.ty, ValueType::Fraction);
        let right_fraction = self.table.is(right.typed.ty, ValueType::Fraction);
        let whole = Span::new(left.span.start, right.span.end);
        let error = match (operator, left_fraction, right_fraction) {
            (_, false, false) => return Some(ValueType::Number),
            (BinaryOperator::Add | BinaryOperator::Subtract, true, true) => {
                return Some(ValueType::Fraction);
            }
            (BinaryOperator::Add | BinaryOperator::Subtract, _, _) => TypeError::FractionAndNumber,
            (BinaryOperator::Multiply, true, false) => return Some(scaled(right.typed)),
            (BinaryOperator::Multiply, false, true) | (BinaryOperator::Divide, true, false) => {
                let number = if left_fraction { right } else { left };
                return Some(scaled(number.typed));
            }
            (BinaryOperator::Multiply | BinaryOperator::Divide, true, true) => {
                TypeError::FractionProduct
            }
            (BinaryOperator::Divide, false, true) => TypeError::DivideByFraction,
            _ => {
                let side = if left_fraction { left } else { right };
                self.operand_error(side, operator.named());
                return None;
            }
        };
        self.type_error(whole, error);
        None
    }

    /// `+` on text: text joins only text (LANGUAGE.md §7).
    fn join_text(&mut self, left: Spanned, right: Spanned) -> Option<Typed> {
        let text = TypeTable::value(ValueType::Text);
        let left_text = self.table.is(left.typed.ty, ValueType::Text);
        let right_text = self.table.is(right.typed.ty, ValueType::Text);
        if !left_text && !right_text {
            return None;
        }
        let other = if left_text { right } else { left };
        if self.table.unify(other.typed.ty, text).is_err() {
            self.type_error(other.span, TypeError::TextJoin);
            return Some(Typed::unknown());
        }
        Some(Typed::of(text))
    }
}

impl BinaryOperator {
    /// The operator as an error names it.
    pub(super) const fn named(self) -> Operator {
        match self {
            Self::And => Operator::And,
            Self::Or => Operator::Or,
            Self::Equal => Operator::Equal,
            Self::NotEqual => Operator::NotEqual,
            Self::Less => Operator::Less,
            Self::LessOrEqual => Operator::LessOrEqual,
            Self::Greater => Operator::Greater,
            Self::GreaterOrEqual => Operator::GreaterOrEqual,
            Self::Coalesce => Operator::Coalesce,
            Self::Add => Operator::Add,
            Self::Subtract => Operator::Subtract,
            Self::Multiply => Operator::Multiply,
            Self::Divide => Operator::Divide,
            Self::Mod => Operator::Mod,
        }
    }
}

/// A fraction times or divided by `number`: a fraction when `number` is a constant, and a plain
/// number when it's a series (LANGUAGE.md §5).
const fn scaled(number: Typed) -> ValueType {
    if number.constant {
        ValueType::Fraction
    } else {
        ValueType::Number
    }
}

/// The operator of a step in a chain.
const fn operator_of(op: BinaryOp) -> Option<BinaryOperator> {
    let operator = match op {
        BinaryOp::Or => BinaryOperator::Or,
        BinaryOp::And => BinaryOperator::And,
        BinaryOp::Equal => BinaryOperator::Equal,
        BinaryOp::NotEqual => BinaryOperator::NotEqual,
        BinaryOp::Less => BinaryOperator::Less,
        BinaryOp::LessOrEqual => BinaryOperator::LessOrEqual,
        BinaryOp::Greater => BinaryOperator::Greater,
        BinaryOp::GreaterOrEqual => BinaryOperator::GreaterOrEqual,
        BinaryOp::Coalesce => BinaryOperator::Coalesce,
        BinaryOp::Add => BinaryOperator::Add,
        BinaryOp::Subtract => BinaryOperator::Subtract,
        BinaryOp::Multiply => BinaryOperator::Multiply,
        BinaryOp::Divide => BinaryOperator::Divide,
        BinaryOp::Mod => BinaryOperator::Mod,
        _ => return None,
    };
    Some(operator)
}
