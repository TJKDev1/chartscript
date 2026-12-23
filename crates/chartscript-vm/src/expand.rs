//! From flat code to the program: every call expanded in place, and every loop that keeps state
//! unrolled (ADR 0014, "Compiling").
//!
//! [`expand`] runs through the steps of the script's own code. At a call it goes through the
//! function's steps, and at an unrolled loop through its body once for each pass, with a stack of
//! its own, so calls 32 deep need no native stack. Each step is copied with its registers
//! addressed anew. Every step comes from an operation that counts at least 1 (ADR 0023), and an
//! operation makes a few steps at most, so the work ends soon after the count passes
//! [`MAX_OPERATIONS`].

mod constants;
mod writer;

use alloc::vec::Vec;

use chartscript_maths::{range_passes, range_value};
use chartscript_syntax::Span;

use crate::error::{CompileError, CompileErrorKind, Passes};
use crate::instruction::Instruction;
use crate::ir::{Body, Call, Op, Place, Script, Step, Target, UnrolledLoop};
use crate::program::{CallSite, Origin, Program, callers};
use crate::registers::{Num, Registers, Size, Word};
use crate::settings::{InputValue, Settings};
use crate::{MAX_CALL_DEPTH, MAX_OPERATIONS, prices};
use constants::{Constants, fills};
use writer::Writer;

/// Expands `script` into a program, with its inputs as `settings` has them.
pub(crate) fn expand(script: &Script, settings: &Settings) -> Result<Program, CompileError> {
    let inputs = settings.values_of(&script.inputs)?;
    let mut expander = Expander::new(script, &inputs)?;
    expander.run()?;
    expander
        .into_program(&inputs)
        .filter(Program::is_sound)
        .ok_or_else(|| internal(Span::new(0, 0)))
}

/// A bug in the compiler, found at `span`.
const fn internal(span: Span) -> CompileError {
    CompileError::new(span, CompileErrorKind::Internal)
}

struct Expander<'a> {
    script: &'a Script,
    writer: Writer,
    /// The bodies being expanded, the script's own at the bottom.
    frames: Vec<Frame<'a>>,
    /// The unrolled loops being expanded. The ones of the innermost body are at the top.
    loops: Vec<Loop>,
    /// The arguments of every call being expanded, one call after another.
    args: Vec<Registers<u32>>,
    constants: Constants,
    /// The call or unrolled loop in the script's own code that's being expanded.
    outermost: Option<(Span, Passes)>,
    operations: u32,
    /// The most registers in use at once.
    registers: Size,
}

/// A body being expanded.
#[derive(Clone, Copy, Debug)]
struct Frame<'a> {
    body: &'a Body,
    /// The next step.
    next: usize,
    /// Its first own register in each file.
    base: Size,
    /// The place of its first argument in [`Expander::args`].
    first_arg: usize,
    /// Where its result goes.
    result: Registers<u32>,
    /// The call it was expanded from, an index of the program's calls.
    call: Option<u32>,
    /// Its label 0 among all labels.
    labels: u32,
    /// The label at its end.
    exit: u32,
}

/// An unrolled loop being expanded.
#[derive(Clone, Copy, Debug)]
struct Loop {
    /// The first step of its body.
    start: usize,
    variable: u32,
    from: f64,
    /// The next pass, from 0.
    pass: u32,
    passes: u32,
    /// How many labels each pass has.
    labels: u32,
    /// Label 0 of the body or loop around it.
    outer_labels: u32,
}

impl<'a> Expander<'a> {
    fn new(script: &'a Script, inputs: &[Option<InputValue>]) -> Result<Self, CompileError> {
        let body = script
            .bodies
            .first()
            .ok_or_else(|| internal(Span::new(0, 0)))?;
        let globals = Size {
            nums: u32::try_from(script.nums.len()).unwrap_or(u32::MAX),
            words: u32::try_from(script.words.len()).unwrap_or(u32::MAX),
        };
        let mut writer = Writer::default();
        let labels = writer.new_labels(body.labels);
        let exit = writer.new_labels(1);
        let frame = Frame {
            body,
            next: 0,
            base: globals,
            first_arg: 0,
            result: registers_at(globals),
            call: None,
            labels,
            exit,
        };
        Ok(Self {
            script,
            writer,
            frames: Vec::from([frame]),
            loops: Vec::new(),
            args: Vec::new(),
            constants: Constants::new(&script.nums, inputs),
            outermost: None,
            operations: 0,
            registers: globals.plus(body.size),
        })
    }

    fn run(&mut self) -> Result<(), CompileError> {
        while let Some(mut frame) = self.frames.last().copied() {
            let Some(step) = frame.body.steps.get(frame.next).copied() else {
                self.writer.place_label(frame.exit);
                self.args.truncate(frame.first_arg);
                self.frames.pop();
                self.forget_outermost();
                continue;
            };
            frame.next = frame.next.saturating_add(1);
            self.expand_step(&mut frame, step)?;
        }
        Ok(())
    }

    /// Expands one step of the innermost body, `frame`, and puts `frame` back, below the frame of
    /// the call if the step is one.
    fn expand_step(&mut self, frame: &mut Frame<'a>, step: Step) -> Result<(), CompileError> {
        self.count(frame, step)?;
        let origin = Origin {
            span: step.at,
            call: frame.call,
        };
        let mut callee = None;
        match step.op {
            Op::Pay => {}
            Op::Run(instruction) => {
                let relocated = self.relocated(frame, instruction);
                self.constants.note(relocated);
                self.writer.push(relocated, origin);
            }
            Op::Label(label) => self.writer.place_label(frame.labels.saturating_add(label)),
            Op::Call(call) => callee = Some(self.call(frame, origin, call)?),
            Op::Unrolled(unrolled) => {
                self.unroll(frame, unrolled, step.at)?;
                self.next_pass(frame, step.at, unrolled.end)?;
            }
            Op::UnrolledEnd => {
                let end = frame.next.saturating_sub(1);
                self.next_pass(frame, step.at, end)?;
            }
            Op::CheckConstant {
                value,
                builtin,
                param,
            } => {
                let register = self.num(frame, value);
                if let Some(refused) = self.constants.refusal(register, builtin, param, step.at) {
                    return Err(self.error(frame, step.at, refused));
                }
            }
            Op::Missing(missing) => {
                return Err(self.error(frame, step.at, CompileErrorKind::Missing(missing)));
            }
        }
        if let Some(current) = self.frames.last_mut() {
            *current = *frame;
        }
        self.frames.extend(callee);
        Ok(())
    }

    /// Counts what `step` costs, and pays for it.
    fn count(&mut self, frame: &Frame<'a>, step: Step) -> Result<(), CompileError> {
        if step.units == 0 {
            return Ok(());
        }
        self.operations = self.operations.saturating_add(step.units);
        if self.operations > MAX_OPERATIONS {
            let (span, passes) = self.outermost.unwrap_or((
                step.at,
                match step.op {
                    Op::Call(_) => Passes::InCall,
                    Op::Unrolled(_) => Passes::InLoop,
                    Op::Pay
                    | Op::Run(_)
                    | Op::Label(_)
                    | Op::UnrolledEnd
                    | Op::CheckConstant { .. }
                    | Op::Missing(_) => Passes::Here,
                },
            ));
            let kind = CompileErrorKind::TooManyOperations(passes);
            return Err(CompileError::new(span, kind));
        }
        let origin = Origin {
            span: step.at,
            call: frame.call,
        };
        self.writer.charge(step.units, origin);
        Ok(())
    }

    /// The frame of `call`, at `origin` in `caller`.
    fn call(
        &mut self,
        caller: &Frame<'a>,
        origin: Origin,
        call: Call,
    ) -> Result<Frame<'a>, CompileError> {
        let script = self.script;
        let body = script.bodies.get(call.body);
        let body = body.ok_or_else(|| internal(origin.span))?;
        let function = body.name.ok_or_else(|| internal(origin.span))?;
        // The script's own frame isn't a call.
        if self.frames.len() > MAX_CALL_DEPTH {
            let kind = CompileErrorKind::CallsTooDeep;
            return Err(CompileError::new(origin.span, kind));
        }
        self.outermost.get_or_insert((origin.span, Passes::InCall));
        let first_arg = self.args.len();
        let written = call.first_arg..call.first_arg.saturating_add(call.args);
        for arg in caller.body.args.get(written).unwrap_or_default() {
            let passed = self.registers_of(caller, *arg);
            self.args.push(passed);
        }
        let base = caller.base.plus(caller.body.size);
        self.registers = self.registers.max(base.plus(body.size));
        Ok(Frame {
            body,
            next: 0,
            base,
            first_arg,
            result: self.registers_of(caller, call.result),
            call: Some(self.writer.add_call(CallSite { function, origin })),
            labels: self.writer.new_labels(body.labels),
            exit: self.writer.new_labels(1),
        })
    }

    /// Starts unrolling the loop `unrolled`, at `at`, whose body `frame` is at.
    fn unroll(
        &mut self,
        frame: &Frame<'a>,
        unrolled: UnrolledLoop,
        at: Span,
    ) -> Result<(), CompileError> {
        let bound = |num| self.constants.value(self.num(frame, num));
        let (Some(from), Some(to)) = (bound(unrolled.from), bound(unrolled.to)) else {
            return Err(internal(at));
        };
        self.outermost.get_or_insert((at, Passes::InLoop));
        self.loops.push(Loop {
            start: frame.next,
            variable: self.num(frame, unrolled.variable),
            from,
            pass: 0,
            passes: range_passes(from, to, unrolled.range_end),
            labels: unrolled.labels,
            outer_labels: frame.labels,
        });
        Ok(())
    }

    /// Sends `frame` to the next pass of the innermost loop, whose last step is `end`, or past the
    /// loop when it has made them all.
    fn next_pass(
        &mut self,
        frame: &mut Frame<'a>,
        at: Span,
        end: usize,
    ) -> Result<(), CompileError> {
        let Some(mut unrolled) = self.loops.pop() else {
            return Err(internal(at));
        };
        if unrolled.pass == unrolled.passes {
            frame.next = end.saturating_add(1);
            frame.labels = unrolled.outer_labels;
            self.forget_outermost();
            return Ok(());
        }
        let pass = Step {
            units: prices::OPERATION,
            at,
            op: Op::Pay,
        };
        self.count(frame, pass)?;
        let set = Instruction::SetNum {
            to: Num(unrolled.variable),
            value: range_value(unrolled.from, unrolled.pass),
        };
        self.constants.note(set);
        let origin = Origin {
            span: at,
            call: frame.call,
        };
        self.writer.push(set, origin);
        frame.next = unrolled.start;
        frame.labels = self.writer.new_labels(unrolled.labels);
        unrolled.pass = unrolled.pass.saturating_add(1);
        self.loops.push(unrolled);
        Ok(())
    }

    /// Forgets the outermost call or loop once the script's own code goes on after it.
    fn forget_outermost(&mut self) {
        if self.frames.len() <= 1 && self.loops.is_empty() {
            self.outermost = None;
        }
    }

    /// An error at `span` in `frame`, with the calls that led there.
    fn error(&self, frame: &Frame<'a>, span: Span, kind: CompileErrorKind) -> CompileError {
        CompileError {
            span,
            kind,
            calls: callers(&self.writer.calls, frame.call).collect(),
        }
    }

    fn relocated(
        &self,
        frame: &Frame<'a>,
        instruction: Instruction<Place, Target>,
    ) -> Instruction<u32, u32> {
        instruction.relocated(
            |place| self.num(frame, Num(place)),
            |place| self.word(frame, Word(place)),
            |target| match target {
                Target::Label(label) => frame.labels.saturating_add(label),
                Target::Exit => frame.exit,
            },
        )
    }

    fn registers_of(&self, frame: &Frame<'a>, value: Registers<Place>) -> Registers<u32> {
        Registers {
            num: Num(self.num(frame, value.num)),
            word: Word(self.word(frame, value.word)),
        }
    }

    /// The register of the `num` file that `num` is in `frame`.
    fn num(&self, frame: &Frame<'a>, num: Num<Place>) -> u32 {
        self.place(frame, num.0, frame.base.nums, |registers| registers.num.0)
    }

    /// The register of the `word` file that `word` is in `frame`.
    fn word(&self, frame: &Frame<'a>, word: Word<Place>) -> u32 {
        self.place(frame, word.0, frame.base.words, |registers| {
            registers.word.0
        })
    }

    /// The register `place` is in `frame`, in the file that `file` picks and where the body's own
    /// registers start at `base`. A parameter that isn't there gives a register no program has,
    /// which the check of the program finds.
    fn place(
        &self,
        frame: &Frame<'a>,
        place: Place,
        base: u32,
        file: impl Fn(Registers<u32>) -> u32,
    ) -> u32 {
        match place {
            Place::Global(index) => index,
            Place::Local(index) => base.saturating_add(index),
            Place::Param { index, offset } => usize::try_from(index)
                .ok()
                .and_then(|at| self.args.get(frame.first_arg.saturating_add(at)))
                .map_or(u32::MAX, |arg| file(*arg).saturating_add(offset)),
            Place::Result(offset) => file(frame.result).saturating_add(offset),
        }
    }

    /// The program, once every step is expanded. `None` if something in it doesn't add up, which
    /// is a bug.
    fn into_program(self, inputs: &[Option<InputValue>]) -> Option<Program> {
        let nums = fills(&self.script.nums, inputs, |value| match value {
            InputValue::Number(number) => Some(number),
            InputValue::Bool(_) | InputValue::Column(_) => None,
        })?;
        let words = fills(&self.script.words, inputs, |value| match value {
            InputValue::Bool(on) => Some(u32::from(on)),
            InputValue::Number(_) | InputValue::Column(_) => None,
        })?;
        let written = self.writer.finish()?;
        Some(Program {
            instructions: written.instructions,
            origins: written.origins,
            costs: written.costs,
            calls: written.calls,
            nums,
            words,
            registers: self.registers,
            operations: self.operations,
        })
    }
}

/// The registers from `at` on.
const fn registers_at(at: Size) -> Registers<u32> {
    Registers {
        num: Num(at.nums),
        word: Word(at.words),
    }
}
