//! Statements and blocks.

use core::mem;

use chartscript_check::{DeclarationId, Resolution};
use chartscript_maths::RangeEnd;
use chartscript_syntax::ast::{
    AssignOp, AssignStmt, AstNode, Block, Expr, ForStmt, IfStmt, LetDecl, ReturnStmt, StateDecl,
    Stmt,
};
use chartscript_syntax::{Span, SyntaxKind, SyntaxNode};

use super::expressions::Goal;
use super::{Lowered, Lowerer, Stop, all_at};
use crate::instruction::{BinaryOp, Instruction, RANGE_COUNTER_WORDS};
use crate::ir::{Address, Lasting, Op, State, Target, UnrolledLoop};
use crate::prices;
use crate::registers::{Num, Registers, Size};

impl<'a> Lowerer<'a> {
    /// The statements of `block`, up to a `return`: nothing after one ever runs, so it isn't compiled
    /// and counts nothing (ADR 0023). The registers of its names are free after it.
    pub(super) fn block(&mut self, block: Block<'a>) -> Lowered<()> {
        let mark = self.mark();
        for statement in block.statements() {
            self.statement(statement)?;
            if matches!(statement, Stmt::Return(_)) {
                break;
            }
        }
        self.release(mark);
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
                let mark = self.mark();
                self.value(call.expr(), span)?;
                self.release(mark);
                Ok(())
            }
            Stmt::State(declaration) => self.state_declaration(declaration),
            Stmt::When(event) => self.when(event),
            _ => Err(Stop::Bug(span)),
        }
    }

    fn let_declaration(&mut self, declaration: LetDecl<'a>) -> Lowered<()> {
        let node = declaration.syntax();
        let bug = Stop::Bug(node.span());
        let checked = self.checked;
        let id = checked.names().declared_by(node.id()).ok_or(bug)?;
        let ty = checked.types().of_declaration(id).ok_or(bug)?;
        let value = declaration.value().ok_or(bug)?;
        if let Some(item) = self.item_type(ty) {
            return self.list_declaration(id, item, value, node.span());
        }
        let size = self.size_of(ty, value.syntax().span())?;
        let variable = self.fresh(size);
        let mark = self.mark();
        // A `let` can't read itself, so its value can be worked out in place.
        let goal = Goal::given(variable, size);
        self.value_into(Some(value), node.span(), goal)?;
        self.release(mark);
        self.body.names.insert(id, variable);
        self.forget_if_assigned(id, variable, size, node.span());
        self.declare_colors(id, ty, variable, node.span())?;
        if self.checked.history().depth_of(id).is_some() {
            self.note_keeper(node.span())?;
        }
        Ok(())
    }

    /// `state name = value`, whose value is worked out on every run, and used on the first bar.
    fn state_declaration(&mut self, declaration: StateDecl<'a>) -> Lowered<()> {
        let node = declaration.syntax();
        let span = node.span();
        let bug = Stop::Bug(span);
        let checked = self.checked;
        let id = checked.names().declared_by(node.id()).ok_or(bug)?;
        let ty = checked.types().of_declaration(id).ok_or(bug)?;
        let value = declaration.value().ok_or(bug)?;
        if let Some(item) = self.item_type(ty) {
            return self.list_declaration(id, item, value, span);
        }
        let size = self.kept_size_of(ty, value.syntax().span())?;
        let variable = self.fresh(size);
        let mark = self.mark();
        let first = self.value(Some(value), span)?;
        self.release(mark);
        let slot = self.body.current.state;
        self.body.current.state = slot.plus(size);
        let state = State {
            slot,
            size,
            variable,
        };
        let units = prices::giving(size.values());
        self.step(units, span, Op::Lasting(Lasting::Start(state, first)));
        self.body.names.insert(id, variable);
        self.body.states.push(state);
        self.body.slots.insert(id, slot);
        self.declare_colors(id, ty, variable, span)?;
        self.note_keeper(span)?;
        Ok(())
    }

    /// Forgets the numbers of a name that a statement assigns again, so nothing takes the value
    /// it has here for the one it has later.
    fn forget_if_assigned(
        &mut self,
        id: DeclarationId,
        variable: Registers<Address>,
        size: Size,
        at: Span,
    ) {
        if self.assigned.contains(&id) {
            self.step(0, at, Op::Forget(variable.num, size.nums));
        }
    }

    fn assignment(&mut self, assignment: AssignStmt<'a>) -> Lowered<()> {
        let span = assignment.syntax().span();
        let bug = Stop::Bug(span);
        let target = assignment.target().ok_or(bug)?;
        let mark = self.mark();
        let id = self.assigned_name(target).ok_or(bug)?;
        let variable = *self.body.names.get(&id).ok_or(bug)?;
        let ty = self.checked.types().of_expression(target.syntax().id());
        let size = self.size_of(ty.ok_or(bug)?, span)?;
        // The value may read the variable, so it's worked out elsewhere and then copied.
        let value = self.value(assignment.value(), span)?;
        self.release(mark);
        let op = match assignment.op().ok_or(bug)? {
            AssignOp::Assign => {
                self.pay(prices::giving(size.values()), span);
                self.copy(variable, value, size, span);
                self.step(0, span, Op::Forget(variable.num, size.nums));
                self.assign_colors(id, span);
                return Ok(());
            }
            AssignOp::Add if size == Size::TEXT => {
                let join = Instruction::JoinTexts {
                    to: variable.text,
                    a: variable.text,
                    b: value.text,
                };
                self.emit(prices::OPERATION, span, join);
                return Ok(());
            }
            AssignOp::Add => BinaryOp::Add,
            AssignOp::Subtract => BinaryOp::Subtract,
            AssignOp::Multiply => BinaryOp::Multiply,
            AssignOp::Divide => BinaryOp::Divide,
            _ => return Err(bug),
        };
        if size != Size::NUM {
            // The checker takes no other operator for a text, and none of these for anything but a number.
            return Err(bug);
        }
        let instruction = Instruction::Binary {
            op,
            to: variable.num,
            a: variable.num,
            b: value.num,
        };
        self.emit(prices::OPERATION, span, instruction);
        self.step(0, span, Op::Forget(variable.num, 1));
        Ok(())
    }

    /// The name that an assignment to `target` assigns.
    fn assigned_name(&self, target: Expr<'a>) -> Option<DeclarationId> {
        let Expr::Name(name) = target else {
            return None;
        };
        match self.checked.names().resolution(name.syntax().id())? {
            Resolution::Declared(id) => Some(id),
            Resolution::Builtin(_) | Resolution::Unresolved | _ => None,
        }
    }

    fn if_statement(&mut self, choice: IfStmt<'a>) -> Lowered<()> {
        let span = choice.syntax().span();
        let mark = self.mark();
        let end = self.new_label();
        let mut branches = choice.branches().peekable();
        while let Some(branch) = branches.next() {
            let at = branch.syntax().span();
            let condition = self.value(branch.condition(), at)?.word;
            self.release(mark);
            let next = self.new_label();
            let skip = Instruction::JumpIf {
                condition,
                is: false,
                target: Target::Label(next),
            };
            self.emit(prices::OPERATION, at, skip);
            self.block(branch.block().ok_or(Stop::Bug(at))?)?;
            let returned = self.ends_in_jump();
            // Nothing is left to jump over after the last branch, and a branch that ends in a
            // `return` never gets to its end.
            let is_last = branches.peek().is_none() && choice.else_branch().is_none();
            if !is_last && !returned {
                let target = Target::Label(end);
                self.emit(0, at, Instruction::Jump { target });
            }
            self.step(0, at, Op::Label(next));
        }
        if let Some(otherwise) = choice.else_branch() {
            self.block(otherwise.block().ok_or(Stop::Bug(span))?)?;
        }
        self.step(0, span, Op::Label(end));
        Ok(())
    }

    /// Whether the code so far ends in a jump, so that nothing goes on after it.
    fn ends_in_jump(&self) -> bool {
        let last = self.body.current.steps.last();
        last.is_some_and(|step| matches!(step.op, Op::Run(Instruction::Jump { .. })))
    }

    fn for_statement(&mut self, repeated: ForStmt<'a>) -> Lowered<()> {
        let node = repeated.syntax();
        let span = node.span();
        let bug = Stop::Bug(span);
        let block = repeated.block().ok_or(bug)?;
        let Some(operator) = repeated.range_operator() else {
            return self.list_loop(repeated, block);
        };
        let range_end = if operator.kind() == SyntaxKind::DotDotEquals {
            RangeEnd::Included
        } else {
            RangeEnd::Excluded
        };
        let id = self.checked.names().declared_by(node.id());
        let mark = self.mark();
        let variable = self.fresh(Size::NUM);
        self.body.names.insert(id.ok_or(bug)?, variable);
        // The bounds are fixed before the loop starts, and its body may assign what they read.
        let from = self.fresh(Size::NUM);
        self.value_into(repeated.range_start(), span, Goal::part(from, Size::NUM))?;
        let last = self.value(repeated.range_end(), span)?;
        let range = LoopRange {
            variable: variable.num,
            from: from.num,
            last: last.num,
            range_end,
        };
        if self.unrolled.binary_search(&node.id()).is_ok() {
            self.unrolled_loop(&range, block, node)?;
        } else {
            self.range_loop(&range, block, node)?;
        }
        self.release(mark);
        Ok(())
    }

    fn range_loop(
        &mut self,
        range: &LoopRange,
        block: Block<'a>,
        node: SyntaxNode<'a>,
    ) -> Lowered<()> {
        let span = node.span();
        let counter_size = Size {
            words: RANGE_COUNTER_WORDS,
            ..Size::default()
        };
        let counter = self.fresh(counter_size).word;
        let start = Instruction::RangeStart {
            counter,
            from: range.from,
            last: range.last,
            range_end: range.range_end,
        };
        self.emit(prices::OPERATION, span, start);
        let (next, done) = (self.new_label(), self.new_label());
        self.step(0, span, Op::LoopStart(next));
        let pass = Instruction::RangeNext {
            counter,
            variable: range.variable,
            from: range.from,
            done: Target::Label(done),
        };
        self.emit(0, span, pass);
        self.pay(prices::OPERATION, span);
        self.block(block)?;
        let target = Target::Label(next);
        self.emit(0, span, Instruction::Jump { target });
        self.step(0, span, Op::Label(done));
        Ok(())
    }

    /// A loop whose body keeps state, which gets a copy of the body for each pass (ADR 0014,
    /// "Compiling"). Each copy has labels of its own, so the body's count from 0.
    fn unrolled_loop(
        &mut self,
        range: &LoopRange,
        block: Block<'a>,
        node: SyntaxNode<'a>,
    ) -> Lowered<()> {
        let span = node.span();
        let outer_first_label = mem::take(&mut self.body.labels);
        let start = self.body.current.steps.len();
        // Holds the place of the loop's step until its end is known.
        self.step(prices::OPERATION, span, Op::Pay);
        let before = (self.body.returns, self.body.keepers);
        let written = self.block(block);
        // A `return` in one pass would skip what the passes after it keep. The checker refuses such
        // a loop (LANGUAGE.md §9), and this is the safeguard.
        if self.body.returns > before.0 && self.body.keepers > before.1 {
            return Err(Stop::Bug(span));
        }
        let labels = mem::replace(&mut self.body.labels, outer_first_label);
        // The loop may make no pass, so what's missing in its body doesn't stop the code after it.
        if let Err(Stop::Bug(at)) = written {
            return Err(Stop::Bug(at));
        }
        let end_step = self.body.current.steps.len();
        self.step(0, span, Op::UnrolledEnd);
        if let Some(step) = self.body.current.steps.get_mut(start) {
            step.op = Op::Unrolled(UnrolledLoop {
                variable: range.variable,
                from: range.from,
                last: range.last,
                range_end: range.range_end,
                end_step,
                labels,
            });
        }
        Ok(())
    }

    fn return_statement(&mut self, returned: ReturnStmt<'a>) -> Lowered<()> {
        let span = returned.syntax().span();
        let value = returned.value().ok_or(Stop::Bug(span))?;
        self.give_result(value, span)?;
        let ty = self.checked.types().of_expression(value.syntax().id());
        self.return_colors(ty.ok_or(Stop::Bug(span))?, span)?;
        self.body.returns = self.body.returns.saturating_add(1);
        self.emit(
            0,
            span,
            Instruction::Jump {
                target: Target::Exit,
            },
        );
        Ok(())
    }

    /// Puts `value` where the function's result goes, and pays for that at `at`, a `return` or the
    /// value of a one-line function. Nothing in the function can read that place.
    pub(super) fn give_result(&mut self, value: Expr<'a>, at: Span) -> Lowered<()> {
        let known = self.checked.types().of_expression(value.syntax().id());
        let ty = known.ok_or(Stop::Bug(at))?;
        let size = self.size_of(ty, at)?;
        let mark = self.mark();
        let goal = Goal::given(all_at(Address::Result(0)), size).with_items(self.item_type(ty));
        self.value_into(Some(value), at, goal)?;
        self.release(mark);
        Ok(())
    }
}

/// A loop's range and where its variable is.
struct LoopRange {
    variable: Num<Address>,
    from: Num<Address>,
    last: Num<Address>,
    range_end: RangeEnd,
}
