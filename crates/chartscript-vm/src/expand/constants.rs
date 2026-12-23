//! The numbers known before the first bar: constants (BUILTINS.md §2), and the least and the most a
//! number can be when it's worked out from constants and the variables of loops, which bounds how
//! far back an index reads (ADR 0024).
//!
//! The expander notes them for each register an instruction writes. What it can't know, it doesn't
//! note: a value a call or an `if` chooses, and a name that a statement assigns again, which the
//! lowered code says to forget. So a note holds wherever its register is read.

use alloc::boxed::Box;
use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Param};
use chartscript_check::{
    CheckError, CheckErrorKind, ValueFrom, check_argument_value, check_index_value,
};
use chartscript_maths::{
    RangeEnd, add, divide, equal, max, min, multiply, negate, remainder, subtract, whole_index,
};
use chartscript_syntax::Span;

use crate::error::CompileErrorKind;
use crate::instruction::{Access, BinaryOp, File, Final, Instruction, UnaryOp};
use crate::ir::Global;
use crate::program::Fill;
use crate::settings::InputValue;

/// What's known of a number before the first bar: the least and the most it can be, and what it's
/// made from. The ends of a number that isn't a constant are never `na`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Known {
    least: f64,
    most: f64,
    /// Whether it's a whole number, whichever it is.
    is_whole: bool,
    made_from: MadeFrom,
}

/// What a known number is made from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MadeFrom {
    /// Constants alone, so it's one, with the least and the most the same (BUILTINS.md §2).
    Constants(ValueFrom),
    /// The variable of a loop too, which isn't a constant, even in the copies of an unrolled loop
    /// (LANGUAGE.md §9).
    LoopVariable,
}

impl MadeFrom {
    /// What a result of two numbers is made from.
    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Constants(a), Self::Constants(b)) => Self::Constants(a.max(b)),
            (Self::LoopVariable, _) | (_, Self::LoopVariable) => Self::LoopVariable,
        }
    }
}

impl Known {
    /// A constant, which may be `na`.
    fn constant(value: f64, from: ValueFrom) -> Self {
        Self::only(value, MadeFrom::Constants(from))
    }

    /// The number `value`, made from `made_from`.
    fn only(value: f64, made_from: MadeFrom) -> Self {
        Self {
            least: value,
            most: value,
            is_whole: equal(remainder(value, 1.0), 0.0),
            made_from,
        }
    }

    /// Its value and what that comes from, if it's a constant.
    const fn value(self) -> Option<(f64, ValueFrom)> {
        match self.made_from {
            MadeFrom::Constants(from) => Some((self.least, from)),
            MadeFrom::LoopVariable => None,
        }
    }
}

/// What's known of each register of the `num` file.
#[derive(Debug)]
pub(super) struct Constants {
    known: Vec<Option<Known>>,
    /// The variable of the loop whose start was noted last, for its first pass.
    variable: Option<Known>,
}

impl Constants {
    /// The constants among the registers `globals` fills, with the inputs at `inputs`.
    pub(super) fn new(globals: &[Global<f64>], inputs: &[Option<InputValue>]) -> Self {
        let known = globals.iter().map(|global| match global {
            Global::Constant(value) => Some(Known::constant(*value, ValueFrom::Literals)),
            Global::Input(index) => match inputs.get(*index).copied().flatten() {
                Some(InputValue::Number(value)) => {
                    Some(Known::constant(value, ValueFrom::Settings))
                }
                Some(InputValue::Bool(_) | InputValue::Side(_) | InputValue::Column(_)) | None => {
                    None
                }
            },
            Global::Bar(_) => None,
        });
        Self {
            known: known.collect(),
            variable: None,
        }
    }

    /// The constant in `register`, if it holds one.
    pub(super) fn value(&self, register: u32) -> Option<f64> {
        Some(self.at(register)?.value()?.0)
    }

    /// The most bars back an index in `register` reads, or `None` if nothing bounds it.
    pub(super) fn reach(&self, register: u32) -> Option<u32> {
        // Below 0, it never reads an earlier bar.
        let most = max(self.at(register)?.most, 0.0);
        if most.is_nan() {
            return Some(0);
        }
        // Past a `u32`, it's more than any script has memory for.
        Some(whole_index(most).unwrap_or(u32::MAX))
    }

    /// Forgets the `count` registers from `first` on.
    pub(super) fn forget(&mut self, first: u32, count: u32) {
        for by in 0..count {
            self.set(first.saturating_add(by), None);
        }
    }

    fn at(&self, register: u32) -> Option<Known> {
        let index = usize::try_from(register).ok()?;
        self.known.get(index).copied().flatten()
    }

    fn set(&mut self, register: u32, known: Option<Known>) {
        let Ok(index) = usize::try_from(register) else {
            return;
        };
        if index >= self.known.len() {
            if known.is_none() {
                return;
            }
            self.known.resize(index.saturating_add(1), None);
        }
        if let Some(place) = self.known.get_mut(index) {
            *place = known;
        }
    }

    /// Notes what `instruction` leaves in the registers it writes.
    pub(super) fn note(&mut self, instruction: Final) {
        if let Instruction::CopyNums { to, from, count } = instruction {
            for by in 0..count {
                let known = self.at(from.0.saturating_add(by));
                self.set(to.0.saturating_add(by), known);
            }
            return;
        }
        if let Instruction::RangeStart {
            from,
            last,
            range_end,
            ..
        } = instruction
        {
            let bounds = self.at(from.0).zip(self.at(last.0));
            self.variable = bounds.and_then(|(start, stop)| variable_of(start, stop, range_end));
        }
        let result = self.result_of(instruction);
        let written = instruction
            .uses()
            .filter(|used| used.file == File::Num && used.access == Access::Write);
        for used in written {
            for by in 0..used.count {
                self.set(used.first.saturating_add(by), result);
            }
        }
    }

    /// What's known of the number `instruction` works out, if it works out one.
    fn result_of(&self, instruction: Final) -> Option<Known> {
        if let Instruction::Unary {
            op: UnaryOp::Negate,
            x,
            ..
        } = instruction
        {
            return self.at(x.0).map(|known| Known {
                least: negate(known.most),
                most: negate(known.least),
                ..known
            });
        }
        if let Instruction::Binary { op, a, b, .. } = instruction {
            return combined(op, self.at(a.0)?, self.at(b.0)?);
        }
        if let Instruction::SetNum { value, .. } = instruction {
            return Some(Known::only(value, MadeFrom::LoopVariable));
        }
        if let Instruction::RangeNext { .. } = instruction {
            return self.variable;
        }
        None
    }

    /// Why the parameter `param` of `builtin` doesn't take the constant in `register`, written at
    /// `span`, if it doesn't.
    pub(super) fn refusal(
        &self,
        register: u32,
        builtin: &'static Builtin,
        param: &'static Param,
        span: Span,
    ) -> Option<CompileErrorKind> {
        let Some((value, from)) = self.at(register).and_then(Known::value) else {
            // The checker lets nothing but a constant through to here.
            return Some(CompileErrorKind::Internal);
        };
        // The calls that led here say which argument it comes from, so the message doesn't.
        let error = check_argument_value(builtin, param, value, from, None)?;
        let refused = CheckError::new(span, CheckErrorKind::Constant(error));
        Some(CompileErrorKind::Constant(Box::new(refused)))
    }

    /// Why the index in `register`, written at `span`, can't be one. An index needn't be a constant,
    /// and only a constant is refused: a call may pass a parameter used as one any number.
    pub(super) fn index_refusal(&self, register: u32, span: Span) -> Option<CompileErrorKind> {
        let error = check_index_value(self.value(register)?)?;
        let refused = CheckError::new(span, CheckErrorKind::History(error));
        Some(CompileErrorKind::Constant(Box::new(refused)))
    }
}

/// What's known of `left op right`. Rounding keeps order, so the ends of a result bound every
/// result between them.
fn combined(op: BinaryOp, left: Known, right: Known) -> Option<Known> {
    let made_from = left.made_from.and(right.made_from);
    let maths = match op {
        BinaryOp::Add => add,
        BinaryOp::Subtract => subtract,
        BinaryOp::Multiply => multiply,
        BinaryOp::Divide => divide,
        BinaryOp::Remainder => remainder,
        BinaryOp::Min | BinaryOp::Max | BinaryOp::Round | BinaryOp::Coalesce => return None,
    };
    if let Some(((a, _), (b, _))) = left.value().zip(right.value()) {
        return Some(Known::only(maths(a, b), made_from));
    }
    let (least, most) = match op {
        BinaryOp::Add => (add(left.least, right.least), add(left.most, right.most)),
        BinaryOp::Subtract => (
            subtract(left.least, right.most),
            subtract(left.most, right.least),
        ),
        BinaryOp::Multiply => {
            let ends = [
                multiply(left.least, right.least),
                multiply(left.least, right.most),
                multiply(left.most, right.least),
                multiply(left.most, right.most),
            ];
            let first = multiply(left.least, right.least);
            (
                ends.into_iter().fold(first, min),
                ends.into_iter().fold(first, max),
            )
        }
        BinaryOp::Divide
        | BinaryOp::Remainder
        | BinaryOp::Min
        | BinaryOp::Max
        | BinaryOp::Round
        | BinaryOp::Coalesce => return None,
    };
    // A sum, a difference and a product of whole numbers are whole, rounded or not.
    bounded(Known {
        least,
        most,
        is_whole: left.is_whole && right.is_whole,
        made_from,
    })
}

/// `known`, unless one of its ends is `na`, as when a result is too large.
fn bounded(known: Known) -> Option<Known> {
    (!known.least.is_nan() && !known.most.is_nan()).then_some(known)
}

/// What's known of the variable of a loop from `first` to `last`. Its least is the least of its
/// start, and its most the most of its end, or one less for a `..` between whole numbers, which
/// leaves its end out. The start has to be whole whatever it is: a loop from 0.5 to 3 ends on 2.5.
fn variable_of(first: Known, last: Known, end: RangeEnd) -> Option<Known> {
    let ends_whole = equal(remainder(last.most, 1.0), 0.0);
    let most = if end == RangeEnd::Excluded && first.is_whole && ends_whole {
        subtract(last.most, 1.0)
    } else {
        last.most
    };
    bounded(Known {
        least: first.least,
        // A loop that never runs reads nothing, whatever its variable is.
        most: max(first.least, most),
        is_whole: first.is_whole,
        made_from: MadeFrom::LoopVariable,
    })
}

/// What fills each register of `globals`, with the inputs at `inputs`, whose values `value_of`
/// reads. `None` if an input has another type, which is a bug.
pub(super) fn fills<V: Copy>(
    globals: &[Global<V>],
    inputs: &[Option<InputValue>],
    value_of: impl Fn(InputValue) -> Option<V>,
) -> Option<Vec<Fill<V>>> {
    globals
        .iter()
        .map(|global| match global {
            Global::Constant(value) => Some(Fill::Constant(*value)),
            Global::Bar(field) => Some(Fill::Bar(*field)),
            Global::Input(index) => match inputs.get(*index).copied().flatten()? {
                InputValue::Column(field) => Some(Fill::Bar(field)),
                value @ (InputValue::Number(_) | InputValue::Bool(_) | InputValue::Side(_)) => {
                    value_of(value).map(Fill::Constant)
                }
            },
        })
        .collect()
}
