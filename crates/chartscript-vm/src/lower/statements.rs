//! Statements and blocks.

use core::mem;

use chartscript_maths::RangeEnd;
use chartscript_syntax::ast::{
    AssignOp, AssignStmt, AstNode, Block, Expr, ForStmt, IfStmt, LetDecl, ReturnStmt, Stmt,
};
use chartscript_syntax::{Span, SyntaxKind};

use super::{Lowered, Lowerer, Stop, all_at};
use crate::instruction::{BinaryOp, Instruction, RANGE_STATE_WORDS};
use crate::ir::{Op, Place, Target, UnrolledLoop};
use crate::missing::Missing;
use crate::prices;
use crate::registers::{Num, Registers, Size};

impl<'a> Lowerer<'a> {
    /// The statements of `block`. The registers of its names are free after it.
    pub(super) fn block(&mut self, block: Block<'a>) -> Lowered<()> {
        let used = self.body.used;
        for statement in block.statements() {
            self.statement(statement)?;
        }
        self.body.used = used;
        Ok(())
    }

    pub(super) fn statement(&mut self, statement: Stmt<'a>) -> Lowered<()> {
        let span = statement.syntax().span();
        match statement {
            Stmt::Let(declaration) => self.let_declaration(declaration),
            Stmt::Assign(assignment) => self.assignment(assignment),
            Stmt::If(choice) => self.if_statement(choice),
            Stmt::For(repeated) => self.for_statement(repeated),
            Stmt::Return(returned) => self.return_statement(returned),
            Stmt::Expr(call) => {
                let used = self.body.used;
                self.value(call.expr(), span)?;
                self.body.used = used;
                Ok(())
            }
            Stmt::State(_) => self.missing(Missing::State, span),
            Stmt::When(_) => self.missing(Missing::When, span),
            _ => Err(Stop::Unreadable(span)),
        }
    }

    fn let_declaration(&mut self, declaration: LetDecl<'a>) -> Lowered<()> {
        let node = declaration.syntax();
        let unreadable = Stop::Unreadable(node.span());
        let checked = self.checked;
        let id = checked.names().declared_by(node.id()).ok_or(unreadable)?;
        let ty = checked.types().of_declaration(id).ok_or(unreadable)?;
        let size = self.size_of(ty, node.span())?;
        let variable = self.fresh(size);
        let used = self.body.used;
        // A `let` can't read itself, so its value can be worked out in place.
        self.value_into(declaration.value(), node.span(), variable, size)?;
        self.body.used = used;
        self.body.names.insert(id, variable);
        self.pay(prices::giving(size.values()), node.span());
        Ok(())
    }

    fn assignment(&mut self, assignment: AssignStmt<'a>) -> Lowered<()> {
        let span = assignment.syntax().span();
        let unreadable = Stop::Unreadable(span);
        let target = assignment.target().ok_or(unreadable)?;
        let used = self.body.used;
        let variable = self.value(Some(target), span)?;
        let ty = self.checked.types().of_expression(target.syntax().id());
        let size = self.size_of(ty.ok_or(unreadable)?, span)?;
        // The value may read the variable, so it's worked out elsewhere and then copied.
        let value = self.value(assignment.value(), span)?;
        self.body.used = used;
        let op = match assignment.op().ok_or(unreadable)? {
            AssignOp::Assign => {
                self.pay(prices::giving(size.values()), span);
                self.copy(variable, value, size, span);
                return Ok(());
            }
            AssignOp::Add => BinaryOp::Add,
            AssignOp::Subtract => BinaryOp::Subtract,
            AssignOp::Multiply => BinaryOp::Multiply,
            AssignOp::Divide => BinaryOp::Divide,
            _ => return Err(unreadable),
        };
        let instruction = Instruction::Binary {
            op,
            to: variable.num,
            a: variable.num,
            b: value.num,
        };
        self.emit(prices::OPERATION, span, instruction);
        Ok(())
    }

    fn if_statement(&mut self, choice: IfStmt<'a>) -> Lowered<()> {
        let span = choice.syntax().span();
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
                to: Target::Label(next),
            };
            self.emit(prices::OPERATION, at, skip);
            self.block(branch.block().ok_or(Stop::Unreadable(at))?)?;
            let to = Target::Label(end);
            self.emit(0, at, Instruction::Jump { to });
            self.step(0, at, Op::Label(next));
        }
        if let Some(otherwise) = choice.else_branch() {
            self.block(otherwise.block().ok_or(Stop::Unreadable(span))?)?;
        }
        self.step(0, span, Op::Label(end));
        Ok(())
    }

    fn for_statement(&mut self, repeated: ForStmt<'a>) -> Lowered<()> {
        let node = repeated.syntax();
        let span = node.span();
        let unreadable = Stop::Unreadable(span);
        let Some(operator) = repeated.range_operator() else {
            return self.missing(Missing::Lists, span);
        };
        let end = if operator.kind() == SyntaxKind::DotDotEquals {
            RangeEnd::Included
        } else {
            RangeEnd::Excluded
        };
        let id = self.checked.names().declared_by(node.id());
        let block = repeated.block().ok_or(unreadable)?;
        let used = self.body.used;
        let variable = self.fresh(Size::NUM);
        self.body.names.insert(id.ok_or(unreadable)?, variable);
        // The bounds are fixed before the loop starts, and its body may assign what they read.
        let from = self.fresh(Size::NUM);
        self.value_into(repeated.range_start(), span, from, Size::NUM)?;
        let to = self.value(repeated.range_end(), span)?;
        let range = Range {
            variable: variable.num,
            from: from.num,
            to: to.num,
            end,
        };
        if self.unrolled.binary_search(&node.id()).is_ok() {
            self.unrolled_loop(&range, block, span)?;
        } else {
            self.range_loop(&range, block, span)?;
        }
        self.body.used = used;
        Ok(())
    }

    fn range_loop(&mut self, range: &Range, block: Block<'a>, span: Span) -> Lowered<()> {
        let state_size = Size {
            nums: 0,
            words: RANGE_STATE_WORDS,
        };
        let state = self.fresh(state_size).word;
        let start = Instruction::RangeStart {
            state,
            from: range.from,
            to: range.to,
            end: range.end,
        };
        self.emit(prices::OPERATION, span, start);
        let (next, done) = (self.new_label(), self.new_label());
        self.step(0, span, Op::Label(next));
        let pass = Instruction::RangeNext {
            state,
            variable: range.variable,
            from: range.from,
            done: Target::Label(done),
        };
        self.emit(0, span, pass);
        self.pay(prices::OPERATION, span);
        self.block(block)?;
        let to = Target::Label(next);
        self.emit(0, span, Instruction::Jump { to });
        self.step(0, span, Op::Label(done));
        Ok(())
    }

    /// A loop whose body keeps state, which gets a copy of the body for each pass (ADR 0014,
    /// "Compiling"). Each copy has labels of its own, so the body's count from 0.
    fn unrolled_loop(&mut self, range: &Range, block: Block<'a>, span: Span) -> Lowered<()> {
        let outer_labels = mem::take(&mut self.body.labels);
        let start = self.body.body.steps.len();
        self.step(prices::OPERATION, span, Op::Pay);
        let written = self.block(block);
        let labels = mem::replace(&mut self.body.labels, outer_labels);
        // The loop may make no pass, so what's missing in its body doesn't stop the code after it.
        if let Err(Stop::Unreadable(at)) = written {
            return Err(Stop::Unreadable(at));
        }
        let end = self.body.body.steps.len();
        self.step(0, span, Op::UnrolledEnd);
        if let Some(step) = self.body.body.steps.get_mut(start) {
            step.op = Op::Unrolled(UnrolledLoop {
                variable: range.variable,
                from: range.from,
                to: range.to,
                range_end: range.end,
                end,
                labels,
            });
        }
        Ok(())
    }

    fn return_statement(&mut self, returned: ReturnStmt<'a>) -> Lowered<()> {
        let span = returned.syntax().span();
        let value = returned.value().ok_or(Stop::Unreadable(span))?;
        let values = self.give_result(value)?;
        self.pay(prices::giving(values), span);
        self.emit(0, span, Instruction::Jump { to: Target::Exit });
        Ok(())
    }

    /// Puts `value` where the function's result goes, and says how many values it is. Nothing in
    /// the function can read that place.
    pub(super) fn give_result(&mut self, value: Expr<'a>) -> Lowered<u32> {
        let span = value.syntax().span();
        let ty = self.checked.types().of_expression(value.syntax().id());
        let size = self.size_of(ty.ok_or(Stop::Unreadable(span))?, span)?;
        let result: Registers<Place> = all_at(Place::Result(0));
        let used = self.body.used;
        self.value_into(Some(value), span, result, size)?;
        self.body.used = used;
        Ok(size.values())
    }
}

/// A loop's range and where its variable is.
struct Range {
    variable: Num<Place>,
    from: Num<Place>,
    to: Num<Place>,
    end: RangeEnd,
}
