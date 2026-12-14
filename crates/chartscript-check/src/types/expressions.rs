//! The types of expressions: names, literals, text and operators (LANGUAGE.md §5 and §7).

use alloc::vec::Vec;

use chartscript_syntax::ast::{
    AstNode, BinaryExpr, BinaryOp, BinaryStep, ElseExprBranch, Expr, IfExpr, IsNaExpr, Literal,
    NameExpr, Text, TextPart, UnaryExpr, UnaryOp,
};
use chartscript_syntax::{Span, SyntaxKind, SyntaxToken};

use super::Type;
use super::checker::{Checker, Expect, Typed, constant_named, span_of};
use super::table::TypeTable;
use crate::builtins::{Builtin, BuiltinKind, Returns, ValueType};
use crate::errors::{Keyword, Operator, TypeError};
use crate::names::{DeclarationId, DeclarationKind, Resolution};

/// A value and the source it spans, for an error about it.
type Spanned = (Typed, Span);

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
    /// The type of `expr`, which a missing expression doesn't have. A call that gives no value is
    /// an error here, as everywhere a value is needed.
    pub(super) fn expr(&mut self, value: Option<Expr<'a>>, expect: Expect) -> Typed {
        let Some(expr) = value else {
            return Typed::unknown();
        };
        let typed = match expr {
            Expr::Binary(binary) => self.binary(binary),
            Expr::Unary(unary) => self.unary(unary),
            Expr::IsNa(test) => self.is_na(test),
            Expr::If(choice) => self.if_expr(choice, expect),
            Expr::Postfix(postfix) => self.postfix(postfix, false),
            Expr::Paren(paren) => self.expr(paren.expr(), expect),
            Expr::Name(name) => {
                let operand = self.name(name, expect);
                self.value_of(operand, name.syntax().span())
            }
            Expr::Literal(literal) => self.literal(literal, expect),
            Expr::Text(text) => self.text(text),
            _ => Typed::unknown(),
        };
        self.record_type(expr.syntax().id(), typed.ty);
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
            Operand::Builtin(builtin) => TypeError::FunctionAsValue {
                takes_nothing: builtin.signature.is_some_and(|signature| {
                    signature.params.is_empty() && signature.returns != Returns::NewRecord
                }),
            },
            Operand::Function(_) => TypeError::FunctionAsValue {
                takes_nothing: false,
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
            Returns::ListOf(fields) => {
                let item = self.fixed_record(fields);
                self.table.list(item)
            }
            Returns::NewList => {
                let item = self.table.var(false);
                self.table.list(item)
            }
            Returns::SameAs(_) | Returns::NewRecord | Returns::Item => TypeTable::unknown(),
        }
    }

    fn fixed_record(&mut self, written: &[(&str, ValueType)]) -> Type {
        let fields = written
            .iter()
            .map(|(name, ty)| super::Field {
                name: alloc::string::String::from(*name),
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
        for part in text.parts() {
            let TextPart::Interpolation(interpolation) = part else {
                continue;
            };
            constant = false;
            let value = interpolation.expr();
            let typed = self.expr(value, Expect::default());
            if let Some(decimals) = interpolation.decimals()
                && !self.accepts(typed.ty, ValueType::Number)
            {
                let found = self.table.describe(typed.ty);
                self.type_error(decimals.span(), TypeError::Decimals { found });
            } else if !self.prints(typed.ty) {
                let found = self.table.describe(typed.ty);
                self.type_error(span_of(value), TypeError::NotPrintable { found });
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

    fn unary(&mut self, unary: UnaryExpr<'a>) -> Typed {
        let operand = unary.operand();
        let typed = self.expr(operand, Expect::default());
        let span = span_of(operand);
        match unary.op() {
            Some(UnaryOp::Not) => {
                self.bool_operand((typed, span), Operator::Not);
                Typed::of(TypeTable::value(ValueType::Bool))
            }
            Some(UnaryOp::Negate) => {
                let numeric = self.number_or_fraction(typed.ty, ValueType::Number);
                if numeric {
                    typed
                } else {
                    self.operand_error((typed, span), Operator::Negate);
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
        self.can_be_na((typed, span_of(operand)), operator);
        Typed::of(TypeTable::value(ValueType::Bool))
    }

    /// Checks a value can be `na`: a number or a colour (ADR 0005).
    fn can_be_na(&mut self, (typed, span): Spanned, operator: Operator) {
        let na = self.table.var(true);
        if self.table.unify(typed.ty, na).is_err() {
            let found = self.table.describe(typed.ty);
            self.type_error(span, TypeError::NeverNa { operator, found });
        }
    }

    fn if_expr(&mut self, choice: IfExpr<'a>, expect: Expect) -> Typed {
        let mut values: Vec<Option<Expr<'a>>> = Vec::new();
        for branch in choice.branches() {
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
            if expect.ty.is_some() || !self.is_constant_name(*value) {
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
                if !self.too_large(mismatch, span) {
                    let error = TypeError::Branches {
                        first: self.table.describe(result),
                        found: self.table.describe(typed.ty),
                    };
                    self.type_error(span, error);
                }
            }
        }
        Typed::of(result)
    }

    /// Whether `value` is a name the script declares that a constant has too, which an expected
    /// type may turn into the constant (ADR 0004).
    pub(super) fn is_constant_name(&self, value: Option<Expr<'a>>) -> bool {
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
        let steps: Vec<BinaryStep<'a>> = binary.steps().collect();
        let first = binary.first();
        if let [step] = steps.as_slice()
            && let Some(operator @ (Operator::Equal | Operator::NotEqual)) =
                step.op().and_then(operator_of)
        {
            return self.equality(first, step.operand, operator);
        }
        let mut left = (self.expr(first, Expect::default()), span_of(first));
        for step in steps {
            let right_typed = self.expr(step.operand, Expect::default());
            let right = (right_typed, span_of(step.operand));
            let typed = match step.op().and_then(operator_of) {
                Some(operator) => self.apply(operator, left, right),
                None => Typed::unknown(),
            };
            left = (typed, Span::new(left.1.start, right.1.end));
        }
        left.0
    }

    fn apply(&mut self, operator: Operator, left: Spanned, right: Spanned) -> Typed {
        match operator {
            Operator::And | Operator::Or => {
                self.bool_operand(left, operator);
                self.bool_operand(right, operator);
                Typed::of(TypeTable::value(ValueType::Bool))
            }
            Operator::Less
            | Operator::LessOrEqual
            | Operator::Greater
            | Operator::GreaterOrEqual => {
                for side in [left, right] {
                    if !self.number_or_fraction(side.0.ty, ValueType::Number) {
                        self.operand_error(side, operator);
                    }
                }
                Typed::of(TypeTable::value(ValueType::Bool))
            }
            Operator::Coalesce => self.coalesce(left, right),
            Operator::Equal | Operator::NotEqual => {
                self.same_sides(operator, left, right);
                Typed::of(TypeTable::value(ValueType::Bool))
            }
            Operator::Add
            | Operator::Subtract
            | Operator::Multiply
            | Operator::Divide
            | Operator::Mod
            | Operator::Not
            | Operator::Negate
            | Operator::IsNa
            | Operator::IsNotNa => self.arithmetic(operator, left, right),
        }
    }

    /// `==` or `!=`, checking a side that's a constant's name after the other (ADR 0004). When
    /// both are, the order makes no difference: a script can't give a constant's name to a value
    /// of the constant's type, so neither side can turn the other into a constant.
    fn equality(
        &mut self,
        first: Option<Expr<'a>>,
        second: Option<Expr<'a>>,
        operator: Operator,
    ) -> Typed {
        let flipped = self.is_constant_name(first);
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
        let (left, right) = if flipped {
            ((other, span_of(first)), (checked, span_of(second)))
        } else {
            ((checked, span_of(first)), (other, span_of(second)))
        };
        self.same_sides(operator, left, right);
        Typed::of(TypeTable::value(ValueType::Bool))
    }

    /// Checks the two sides of `==` or `!=` have one type that it compares (LANGUAGE.md §7).
    fn same_sides(&mut self, operator: Operator, left: Spanned, right: Spanned) {
        for side in [left, right] {
            if matches!(
                self.table.slot(side.0.ty),
                super::table::Slot::Record(_) | super::table::Slot::List(_)
            ) {
                let found = self.table.describe(side.0.ty);
                self.type_error(side.1, TypeError::NotComparable { operator, found });
                return;
            }
        }
        self.sides(operator, left, right);
    }

    /// Checks two sides have one type, with an error at the right side if not.
    fn sides(&mut self, operator: Operator, left: Spanned, right: Spanned) -> bool {
        match self.table.unify(left.0.ty, right.0.ty) {
            Ok(()) => true,
            Err(mismatch) => {
                if !self.too_large(mismatch, right.1) {
                    let error = TypeError::Sides {
                        operator,
                        left: self.table.describe(left.0.ty),
                        right: self.table.describe(right.0.ty),
                    };
                    self.type_error(Span::new(left.1.start, right.1.end), error);
                }
                false
            }
        }
    }

    /// `x ?? y`: `y` when `x` is `na`. Both sides are numbers or both colours.
    fn coalesce(&mut self, left: Spanned, right: Spanned) -> Typed {
        if self.sides(Operator::Coalesce, left, right) {
            self.can_be_na(left, Operator::Coalesce);
        }
        Typed {
            ty: left.0.ty,
            constant: false,
        }
    }

    /// Checks a side of `and`, `or` or `not` is a bool.
    fn bool_operand(&mut self, side: Spanned, operator: Operator) {
        if !self.accepts(side.0.ty, ValueType::Bool) {
            self.operand_error(side, operator);
        }
    }

    pub(super) fn operand_error(&mut self, (typed, span): Spanned, operator: Operator) {
        let found = self.table.describe(typed.ty);
        self.type_error(span, TypeError::Operand { operator, found });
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
        operator: Operator,
        left: Spanned,
        right: Spanned,
    ) -> Typed {
        if operator == Operator::Add
            && let Some(joined) = self.join_text(left, right)
        {
            return joined;
        }
        let sides = [left, right];
        // A side not known yet takes the other's type, or is a number.
        for (index, side) in sides.iter().enumerate() {
            let other = sides
                .get(1_usize.saturating_sub(index))
                .map_or(side.0.ty, |o| o.0.ty);
            let default = if self.table.is(other, ValueType::Fraction)
                && matches!(operator, Operator::Add | Operator::Subtract)
            {
                ValueType::Fraction
            } else {
                ValueType::Number
            };
            if !self.number_or_fraction(side.0.ty, default) {
                self.operand_error(*side, operator);
                return Typed::unknown();
            }
        }
        if self.table.is_unknown(left.0.ty) || self.table.is_unknown(right.0.ty) {
            return Typed::unknown();
        }
        let left_fraction = self.table.is(left.0.ty, ValueType::Fraction);
        let right_fraction = self.table.is(right.0.ty, ValueType::Fraction);
        let result = self.fraction_rule(operator, (left, left_fraction), (right, right_fraction));
        result.map_or_else(Typed::unknown, |ty| Typed {
            ty: TypeTable::value(ty),
            constant: left.0.constant && right.0.constant,
        })
    }

    /// The type of `left operator right`, with numbers and fractions on both sides, or `None`
    /// after an error. A fraction times or divided by a constant stays a fraction, and by any
    /// other number is a number (LANGUAGE.md §5).
    fn fraction_rule(
        &mut self,
        operator: Operator,
        (left, left_fraction): (Spanned, bool),
        (right, right_fraction): (Spanned, bool),
    ) -> Option<ValueType> {
        let whole = Span::new(left.1.start, right.1.end);
        let error = match (operator, left_fraction, right_fraction) {
            (_, false, false) => return Some(ValueType::Number),
            (Operator::Add | Operator::Subtract, true, true) => return Some(ValueType::Fraction),
            (Operator::Add | Operator::Subtract, _, _) => TypeError::FractionAndNumber,
            (Operator::Multiply, true, false) => return Some(scaled(right.0)),
            (Operator::Multiply, false, true) | (Operator::Divide, true, false) => {
                let number = if left_fraction { right.0 } else { left.0 };
                return Some(scaled(number));
            }
            (Operator::Multiply | Operator::Divide, true, true) => TypeError::FractionProduct,
            (Operator::Divide, false, true) => TypeError::DivideByFraction,
            _ => {
                let side = if left_fraction { left } else { right };
                self.operand_error(side, operator);
                return None;
            }
        };
        self.type_error(whole, error);
        None
    }

    /// `+` on text: text joins only text (LANGUAGE.md §7).
    fn join_text(&mut self, left: Spanned, right: Spanned) -> Option<Typed> {
        let text = TypeTable::value(ValueType::Text);
        let left_text = self.table.is(left.0.ty, ValueType::Text);
        let right_text = self.table.is(right.0.ty, ValueType::Text);
        if !left_text && !right_text {
            return None;
        }
        let other = if left_text { right } else { left };
        if self.table.unify(other.0.ty, text).is_err() {
            self.type_error(other.1, TypeError::TextJoin);
            return Some(Typed::unknown());
        }
        Some(Typed::of(text))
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
const fn operator_of(op: BinaryOp) -> Option<Operator> {
    let operator = match op {
        BinaryOp::Or => Operator::Or,
        BinaryOp::And => Operator::And,
        BinaryOp::Equal => Operator::Equal,
        BinaryOp::NotEqual => Operator::NotEqual,
        BinaryOp::Less => Operator::Less,
        BinaryOp::LessOrEqual => Operator::LessOrEqual,
        BinaryOp::Greater => Operator::Greater,
        BinaryOp::GreaterOrEqual => Operator::GreaterOrEqual,
        BinaryOp::Coalesce => Operator::Coalesce,
        BinaryOp::Add => Operator::Add,
        BinaryOp::Subtract => Operator::Subtract,
        BinaryOp::Multiply => Operator::Multiply,
        BinaryOp::Divide => Operator::Divide,
        BinaryOp::Mod => Operator::Mod,
        _ => return None,
    };
    Some(operator)
}
