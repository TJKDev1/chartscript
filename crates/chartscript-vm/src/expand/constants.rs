//! The numbers known before the first bar: literals, inputs and arithmetic on them
//! (BUILTINS.md §2).
//!
//! The expander notes the value of each register an instruction gives such a number. The checker
//! decides what counts as a constant, and no statement assigns one again, so its register holds
//! what was noted last wherever it's asked for. For any other register the note can be wrong, and
//! nothing asks for it.

use alloc::boxed::Box;
use alloc::vec::Vec;

use chartscript_check::builtins::{Builtin, Param};
use chartscript_check::{CheckError, CheckErrorKind, ValueFrom, check_argument_value};
use chartscript_maths::{add, divide, multiply, negate, remainder, subtract};
use chartscript_syntax::Span;

use crate::error::CompileErrorKind;
use crate::instruction::{Access, BinaryOp, File, Final, Instruction, UnaryOp};
use crate::ir::Global;
use crate::program::Fill;
use crate::settings::InputValue;

/// A number known before the first bar, and whether the settings had a part in it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Known {
    value: f64,
    from: ValueFrom,
}

/// What's known of each register of the `num` file.
#[derive(Debug)]
pub(super) struct Constants {
    known: Vec<Option<Known>>,
}

impl Constants {
    /// The constants among the registers `globals` fills, with the inputs at `inputs`.
    pub(super) fn new(globals: &[Global<f64>], inputs: &[Option<InputValue>]) -> Self {
        let known = globals.iter().map(|global| match global {
            Global::Constant(value) => Some(Known {
                value: *value,
                from: ValueFrom::Literals,
            }),
            Global::Input(index) => match inputs.get(*index).copied().flatten() {
                Some(InputValue::Number(value)) => Some(Known {
                    value,
                    from: ValueFrom::Settings,
                }),
                Some(InputValue::Bool(_) | InputValue::Side(_) | InputValue::Column(_)) | None => {
                    None
                }
            },
            Global::Bar(_) => None,
        });
        Self {
            known: known.collect(),
        }
    }

    /// The constant in `register`, if it holds one.
    pub(super) fn value(&self, register: u32) -> Option<f64> {
        self.at(register).map(|known| known.value)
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
        match instruction {
            Instruction::Unary {
                op: UnaryOp::Negate,
                to,
                x,
            } => {
                let known = self.at(x.0).map(|known| Known {
                    value: negate(known.value),
                    ..known
                });
                self.set(to.0, known);
            }
            Instruction::Binary { op, to, a, b } => {
                let known = self
                    .at(a.0)
                    .zip(self.at(b.0))
                    .and_then(|(left, right)| combined(op, left, right));
                self.set(to.0, known);
            }
            Instruction::CopyNums { to, from, count } => {
                for offset in 0..count {
                    let known = self.at(from.0.saturating_add(offset));
                    self.set(to.0.saturating_add(offset), known);
                }
            }
            // `SetNum` holds a known number, but a loop's variable isn't a constant (LANGUAGE.md §9).
            Instruction::Charge { .. }
            | Instruction::Unary { .. }
            | Instruction::Compare { .. }
            | Instruction::CompareWords { .. }
            | Instruction::IsNa { .. }
            | Instruction::Not { .. }
            | Instruction::CopyWords { .. }
            | Instruction::SetNum { .. }
            | Instruction::Jump { .. }
            | Instruction::JumpIf { .. }
            | Instruction::RangeStart { .. }
            | Instruction::RangeNext { .. } => {
                let written = instruction
                    .uses()
                    .filter(|used| used.file == File::Num && used.access == Access::Write)
                    .flat_map(|used| (0..used.count).map(move |by| used.first.saturating_add(by)));
                for register in written {
                    self.set(register, None);
                }
            }
        }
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
        let Some(Known { value, from }) = self.at(register) else {
            return Some(CompileErrorKind::Internal);
        };
        // The calls that led here say which argument it comes from, so the message doesn't.
        let error = check_argument_value(builtin, param, value, from, None)?;
        let refused = CheckError::new(span, CheckErrorKind::Constant(error));
        Some(CompileErrorKind::Constant(Box::new(refused)))
    }
}

/// `left op right`, for the operators a constant may have.
fn combined(op: BinaryOp, left: Known, right: Known) -> Option<Known> {
    let result = match op {
        BinaryOp::Add => add,
        BinaryOp::Subtract => subtract,
        BinaryOp::Multiply => multiply,
        BinaryOp::Divide => divide,
        BinaryOp::Remainder => remainder,
        BinaryOp::Min | BinaryOp::Max | BinaryOp::Round | BinaryOp::Coalesce => return None,
    };
    Some(Known {
        value: result(left.value, right.value),
        from: left.from.max(right.from),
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
