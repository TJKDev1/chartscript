//! From flat code to the program: every call expanded in place, and every loop that keeps state
//! unrolled (ADR 0014, "Compiling").
//!
//! [`expand`] runs through the steps of the script's own code. At a call it goes through the
//! function's steps, and at an unrolled loop through its body once for each pass, with a stack of
//! its own, so calls 32 deep need no native stack. Each step is copied with its registers
//! addressed anew. A call's registers start after those its caller has in use, and the next call from
//! the same caller uses them again. Every step comes from an operation that counts at least 1 (ADR 0023), and an
//! operation makes a few steps at most, so the work ends soon after the count passes
//! [`MAX_OPERATIONS`].

mod colors;
mod constants;
mod filled;
mod history;
mod kernels;
mod lists;
mod outputs;
mod solve;
mod storage;
mod value_when;
mod writer;

use alloc::vec::Vec;

use chartscript_maths::{range_passes, range_value};
use chartscript_syntax::Span;

use crate::error::{CompileError, CompileErrorKind, LimitPassed};
use crate::instruction::{File, Final, Instruction};
use crate::ir::{Address, Body, Call, ColorStep, Named, Op, Script, Step, Target, UnrolledLoop};
use crate::kernels::KernelCall;
use crate::outputs::Output;
use crate::program::{CallSite, Fill, Name, NameKind, Origin, Program, callers};
use crate::registers::{ListId, Num, PackedNum, Registers, Size, Text, Word};
use crate::settings::{InputValue, Settings};
use crate::value_when::ValueWhenCall;
use crate::{MAX_CALL_DEPTH, MAX_OPERATIONS, prices};
use colors::Colors;
use constants::Constants;
use filled::FilledRegisters;
use outputs::Drawing;
use storage::{CopyStart, Layout, Storage};
use writer::Writer;

/// The most steps to go through. The operations stop the work far earlier: each makes a few steps. This
/// ends it if a bug in the compiler ever loses count of them.
const MOST_STEPS: u32 = MAX_OPERATIONS * 16;

/// Expands `script` into a program, with its inputs as `settings` has them.
pub(crate) fn expand(script: &Script, settings: &Settings) -> Result<Program, CompileError> {
    let inputs = settings.values_of(&script.inputs)?;
    let mut expander = Expander::new(script, &inputs)?;
    expander.run()?;
    let layout = expander.storage.finish(&expander.writer.calls)?;
    let drawing = expander.drawing()?;
    expander
        .into_program(layout, drawing)
        .filter(Program::is_sound)
        .ok_or_else(|| internal(Span::new(0, 0)))
}

/// A bug in the compiler, found at `span`.
const fn internal(span: Span) -> CompileError {
    CompileError::new(span, CompileErrorKind::Internal)
}

struct Expander<'a> {
    script: &'a Script,
    /// The value of each input, `None` for one the compiler can't translate yet.
    inputs: &'a [Option<InputValue>],
    storage: Storage,
    writer: Writer,
    /// The bodies being expanded, the script's own at the bottom.
    frames: Vec<Frame<'a>>,
    /// The unrolled loops being expanded. The ones of the innermost body are at the top.
    loops: Vec<Loop>,
    /// The arguments of every call being expanded, one call after another.
    args: Vec<Registers<u32>>,
    constants: Constants,
    colors: Colors,
    /// The outputs expanded so far, each with the value of its colour.
    outputs: Vec<(Output, u32)>,
    /// The call or unrolled loop in the script's own code that's being expanded.
    outermost: Option<(Span, LimitPassed)>,
    operations: u32,
    /// The kernels of the calls expanded so far.
    kernels: Vec<KernelCall>,
    /// What the calls of `value_when` expanded so far keep.
    value_whens: Vec<ValueWhenCall>,
    /// Which of the program's lists each list of the bodies being expanded is, one body after another. A pass
    /// of an unrolled loop that declares a list again has a new one there.
    lists: Vec<u32>,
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
    /// Where what it keeps from bar to bar starts.
    start: CopyStart,
    /// The place of its first colours in [`Colors`].
    first_place: u32,
    /// The place of its first list in [`Expander::lists`].
    first_list: u32,
    /// Its label 0 among all labels.
    first_label: u32,
    /// The label at its end.
    exit: u32,
}

/// An unrolled loop being expanded.
#[derive(Clone, Copy, Debug)]
struct Loop {
    /// The first step of its body, and its [`Op::UnrolledEnd`].
    start: usize,
    end_step: usize,
    variable: u32,
    from: f64,
    /// The next pass, from 0.
    pass: u32,
    passes: u32,
    /// How many labels each pass has.
    labels: u32,
    /// Label 0 of the body or loop around it.
    outer_first_label: u32,
}

impl<'a> Expander<'a> {
    fn new(script: &'a Script, inputs: &'a [Option<InputValue>]) -> Result<Self, CompileError> {
        let body = script
            .bodies
            .first()
            .ok_or_else(|| internal(Span::new(0, 0)))?;
        let globals = globals_of(script);
        let mut storage = Storage::default();
        for history in &script.input_histories {
            storage.add(history, Size::default());
        }
        let start = storage.open(body);
        let mut writer = Writer::default();
        let first_label = writer.new_labels(body.labels);
        let exit = writer.new_labels(1);
        let frame = Frame {
            body,
            next: 0,
            base: globals,
            first_arg: 0,
            result: registers_at(globals),
            call: None,
            start,
            first_place: 0,
            first_list: 0,
            first_label,
            exit,
        };
        Ok(Self {
            script,
            inputs,
            storage,
            writer,
            frames: Vec::from([frame]),
            loops: Vec::new(),
            args: Vec::new(),
            constants: Constants::new(&script.nums, inputs),
            colors: Colors::new(&script.words, inputs),
            outputs: Vec::new(),
            outermost: None,
            operations: 0,
            kernels: Vec::new(),
            value_whens: Vec::new(),
            lists: Vec::new(),
        })
    }

    fn run(&mut self) -> Result<(), CompileError> {
        for _ in 0..MOST_STEPS {
            let Some(mut frame) = self.frames.last().copied() else {
                return Ok(());
            };
            let Some(step) = frame.body.steps.get(frame.next).copied() else {
                self.args.truncate(frame.first_arg);
                self.colors.close(frame.first_place);
                self.frames.pop();
                self.forget_outermost();
                continue;
            };
            frame.next = frame.next.saturating_add(1);
            self.expand_step(&mut frame, step)?;
        }
        Err(internal(Span::new(0, 0)))
    }

    /// Expands one step of the innermost body, `frame`, and puts `frame` back, below the frame of
    /// the call if the step is one.
    fn expand_step(&mut self, frame: &mut Frame<'a>, step: Step) -> Result<(), CompileError> {
        self.count(frame, step)?;
        let origin = Origin {
            span: step.at,
            call: frame.call,
        };
        let bug = || internal(step.at);
        let mut callee = None;
        match step.op {
            Op::Pay => {}
            Op::Run(instruction) => {
                let relocated = self.relocated(frame, instruction);
                self.write(relocated, origin);
            }
            Op::LoopStart(label) => {
                self.writer
                    .place_start(frame.first_label.saturating_add(label));
            }
            Op::Label(label) => {
                self.writer
                    .place_label(frame.first_label.saturating_add(label));
            }
            Op::Call(call) => callee = Some(self.call(frame, origin, call)?),
            Op::Unrolled(unrolled) => {
                self.unroll(frame, unrolled, step.at)?;
                self.next_pass(frame, step.at)?;
            }
            Op::UnrolledEnd => self.next_pass(frame, step.at)?,
            Op::CheckConstant {
                value,
                builtin,
                param,
            } => {
                let register = self.num(frame, value).0;
                let refused = self.constants.refusal(register, builtin, param, step.at);
                self.accept(frame, step.at, refused)?;
            }
            Op::CheckIndex(back) => self.check_index(frame, back, step.at)?,
            Op::Forget(first, count) => {
                self.constants.forget(self.num(frame, first).0, count);
            }
            Op::Lasting(lasting) => self.lasting(frame, lasting, origin).ok_or_else(bug)?,
            Op::Kernel(kernel) => self.kernel(frame, kernel, origin).ok_or_else(bug)?,
            Op::ValueWhen(call) => self.value_when(frame, call, origin).ok_or_else(bug)?,
            Op::DeclareList(list) => self.declare_list(frame, list, origin).ok_or_else(bug)?,
            Op::AddChosenEntry(made) => {
                self.add_chosen_entry(frame, made, origin).ok_or_else(bug)?;
            }
            Op::ChooseList(choice) => self.choose_list(frame, choice, origin).ok_or_else(bug)?,
            Op::Colors(colors) => self.color_step(frame, colors),
            Op::Output(output) => self.output(frame, output).ok_or_else(bug)?,
            Op::Exit => self.exit(frame, step.at)?,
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

    /// Ends the statements of `frame`'s body. The script's own then keeps the inputs, which every
    /// function may read.
    fn exit(&mut self, frame: &Frame<'a>, at: Span) -> Result<(), CompileError> {
        self.writer.place_label(frame.exit);
        if frame.call.is_none() {
            let origin = Origin {
                span: at,
                call: None,
            };
            self.keep_inputs(frame, origin)
                .ok_or_else(|| internal(at))?;
        }
        Ok(())
    }

    /// Counts what `step` costs, and pays for it. A step that gives a list also counts the copy of one of its items,
    /// which a run doesn't pay for: the compiler works out where the colours of each word of the items come from, so
    /// this bounds that work (ADR 0023, "The 250,000 operations").
    fn count(&mut self, frame: &Frame<'a>, step: Step) -> Result<(), CompileError> {
        let given = step.op.given_item().values();
        let counted = step.units.saturating_add(prices::copying(given));
        if counted == 0 {
            return Ok(());
        }
        self.operations = self.operations.saturating_add(counted);
        if self.operations > MAX_OPERATIONS {
            let (span, passes) = self.outermost.unwrap_or((
                step.at,
                match step.op {
                    Op::Call(_) => LimitPassed::InCall,
                    Op::Unrolled(_) => LimitPassed::InLoop,
                    Op::Pay
                    | Op::Run(_)
                    | Op::LoopStart(_)
                    | Op::Label(_)
                    | Op::UnrolledEnd
                    | Op::CheckConstant { .. }
                    | Op::CheckIndex(_)
                    | Op::Forget(..)
                    | Op::Lasting(_)
                    | Op::Kernel(_)
                    | Op::ValueWhen(_)
                    | Op::DeclareList(_)
                    | Op::AddChosenEntry { .. }
                    | Op::ChooseList { .. }
                    | Op::Colors(_)
                    | Op::Output(_)
                    | Op::Exit
                    | Op::Missing(_) => LimitPassed::Here,
                },
            ));
            let kind = CompileErrorKind::TooManyOperations(passes);
            return Err(CompileError::new(span, kind));
        }
        let origin = Origin {
            span: step.at,
            call: frame.call,
        };
        if step.units > 0 {
            self.writer.charge(step.units, origin);
        }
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
        let body = script
            .bodies
            .get(call.body)
            .ok_or_else(|| internal(origin.span))?;
        let function = body.name.ok_or_else(|| internal(origin.span))?;
        // The script's own frame isn't a call.
        if self.frames.len() > MAX_CALL_DEPTH {
            let kind = CompileErrorKind::CallsTooDeep;
            return Err(CompileError::new(origin.span, kind));
        }
        self.outermost
            .get_or_insert((origin.span, LimitPassed::InCall));
        let first_arg = self.args.len();
        let written = call.first_arg..call.first_arg.saturating_add(call.args);
        for arg in caller.body.args.get(written).unwrap_or_default() {
            let passed = self.registers_of(caller, *arg);
            self.args.push(passed);
        }
        Ok(Frame {
            body,
            next: 0,
            base: caller.base.plus(call.in_use),
            first_arg,
            result: self.registers_of(caller, call.result),
            call: Some(self.writer.add_call(CallSite { function, origin })),
            start: self.storage.open(body),
            first_place: caller.first_place.saturating_add(caller.body.color_places),
            first_list: caller.first_list.saturating_add(caller.body.lists),
            first_label: self.writer.new_labels(body.labels),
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
        let bound = |num| self.constants.value(self.num(frame, num).0);
        let (Some(from), Some(to)) = (bound(unrolled.from), bound(unrolled.last)) else {
            return Err(internal(at));
        };
        self.outermost.get_or_insert((at, LimitPassed::InLoop));
        self.loops.push(Loop {
            start: frame.next,
            end_step: unrolled.end_step,
            variable: self.num(frame, unrolled.variable).0,
            from,
            pass: 0,
            passes: range_passes(from, to, unrolled.range_end),
            labels: unrolled.labels,
            outer_first_label: frame.first_label,
        });
        Ok(())
    }

    /// Sends `frame` to the next pass of the innermost loop, or past the loop when it has made them
    /// all.
    fn next_pass(&mut self, frame: &mut Frame<'a>, at: Span) -> Result<(), CompileError> {
        let Some(mut unrolled) = self.loops.pop() else {
            return Err(internal(at));
        };
        if unrolled.pass == unrolled.passes {
            frame.next = unrolled.end_step.saturating_add(1);
            frame.first_label = unrolled.outer_first_label;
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
            value: PackedNum::of(range_value(unrolled.from, unrolled.pass)),
        };
        let origin = Origin {
            span: at,
            call: frame.call,
        };
        self.write(set, origin);
        frame.next = unrolled.start;
        frame.first_label = self.writer.new_labels(unrolled.labels);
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

    /// Keeps the inputs whose history something reads, at the end of the script's own code.
    fn keep_inputs(&mut self, frame: &Frame<'a>, origin: Origin) -> Option<()> {
        for (index, history) in self.script.input_histories.iter().enumerate() {
            self.keep_history(frame, history, index, origin)?;
        }
        Some(())
    }

    /// Notes what `step` says about the colours of `frame`'s names.
    fn color_step(&mut self, frame: &Frame<'a>, step: ColorStep) {
        let register = step.registers();
        let first = register.map_or(0, |place| self.word(frame, place).0);
        self.colors.step(step, frame.first_place, first);
    }

    /// Checks the index in `back`, written at `at`.
    fn check_index(
        &self,
        frame: &Frame<'a>,
        back: Num<Address>,
        at: Span,
    ) -> Result<(), CompileError> {
        let register = self.num(frame, back).0;
        self.accept(frame, at, self.constants.index_refusal(register, at))
    }

    /// Goes on unless a check at `at` found something to refuse.
    fn accept(
        &self,
        frame: &Frame<'a>,
        at: Span,
        refused: Option<CompileErrorKind>,
    ) -> Result<(), CompileError> {
        refused.map_or(Ok(()), |kind| Err(self.error(frame, at, kind)))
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
        instruction: Instruction<Address, Target>,
    ) -> Instruction<u32, u32> {
        instruction.relocated(
            |file, place| match file {
                File::Num => self.num(frame, Num(place)).0,
                File::Word => self.word(frame, Word(place)).0,
                File::Text => self.text(frame, Text(place)).0,
            },
            |place| self.list_id(frame, ListId(place)).0,
            |target| match target {
                Target::Label(label) => frame.first_label.saturating_add(label),
                Target::Exit => frame.exit,
            },
        )
    }

    fn registers_of(&self, frame: &Frame<'a>, value: Registers<Address>) -> Registers<u32> {
        Registers {
            num: self.num(frame, value.num),
            word: self.word(frame, value.word),
            text: self.text(frame, value.text),
        }
    }

    /// The register of the `num` file that `num` is in `frame`.
    fn num(&self, frame: &Frame<'a>, num: Num<Address>) -> Num<u32> {
        Num(self.place(frame, num.0, frame.base.nums, |registers| registers.num.0))
    }

    /// The register of the `word` file that `word` is in `frame`.
    fn word(&self, frame: &Frame<'a>, word: Word<Address>) -> Word<u32> {
        Word(self.place(frame, word.0, frame.base.words, |registers| {
            registers.word.0
        }))
    }

    /// The register of the `text` file that `text` is in `frame`.
    fn text(&self, frame: &Frame<'a>, text: Text<Address>) -> Text<u32> {
        Text(self.place(frame, text.0, frame.base.texts, |registers| {
            registers.text.0
        }))
    }

    /// The register `place` is in `frame`, in the file that `file` picks and where the body's own
    /// registers start at `base`. A parameter that isn't there gives a register no program has,
    /// which the check of the program finds.
    fn place(
        &self,
        frame: &Frame<'a>,
        place: Address,
        base: u32,
        file: impl Fn(Registers<u32>) -> u32,
    ) -> u32 {
        match place {
            Address::Global(index) => index,
            Address::Local(index) => base.saturating_add(index),
            Address::Param {
                index,
                place: in_argument,
            } => usize::try_from(index)
                .ok()
                .and_then(|at| self.args.get(frame.first_arg.saturating_add(at)))
                .zip(in_argument.get())
                .map_or(u32::MAX, |(arg, by)| file(*arg).saturating_add(by)),
            Address::Result(offset) => file(frame.result).saturating_add(offset),
            Address::List(index) => self.list_of(frame, index),
        }
    }

    /// Writes `instruction`, of the operation at `origin`, and notes what it leaves in its registers.
    fn write(&mut self, instruction: Final, origin: Origin) {
        self.colors.note(instruction, &self.constants, origin);
        self.constants.note(instruction);
        self.writer.push(instruction);
    }

    /// The program, once every step is expanded. `None` if something in it doesn't add up, which
    /// is a bug.
    fn into_program(mut self, layout: Layout, drawing: Drawing) -> Option<Program> {
        let table = drawing.colors;
        let code = self.writer.instructions.as_slice();
        let filled = FilledRegisters::new(self.script, code, self.inputs, &table)?;
        let storage = self.storage;
        self.writer.finish(
            |file, history, register| storage.ring_of(file, history, register),
            |file, register| filled.register(file, register),
        )?;
        let globals = globals_of(self.script);
        let used = self.writer.registers.max(globals);
        Some(Program {
            instructions: self.writer.instructions,
            costs: self.writer.costs,
            calls: self.writer.calls,
            names: names_of(self.script, globals, &filled),
            outputs: drawing.outputs,
            draws: self.script.draws,
            signals: self.script.signals.clone(),
            templates: self.script.templates.clone(),
            fires: self.script.fires,
            strategy: self.script.strategy,
            colors: table,
            registers: Size {
                nums: filled.register(File::Num, used.nums),
                words: filled.register(File::Word, used.words),
                texts: filled.register(File::Text, used.texts),
            },
            nums: filled.nums.fills,
            words: filled.words.fills,
            texts: filled
                .texts
                .fills
                .into_iter()
                .map(constant)
                .collect::<Option<_>>()?,
            slots: layout.slots,
            lists: layout.lists,
            num_rings: layout.num_rings,
            word_rings: layout.word_rings,
            keeping: layout.keeping,
            operations: self.operations,
            kernels: self.kernels,
            value_whens: self.value_whens,
        })
    }
}

/// The globals of `script`, which are the first registers of each file while it expands.
fn globals_of(script: &Script) -> Size {
    Size {
        nums: u32::try_from(script.nums.len()).unwrap_or(u32::MAX),
        words: u32::try_from(script.words.len()).unwrap_or(u32::MAX),
        texts: u32::try_from(script.texts.len()).unwrap_or(u32::MAX),
    }
}

/// What `fill` fills its register with, if it's the same on every bar.
fn constant<V>(fill: Fill<V>) -> Option<V> {
    match fill {
        Fill::Constant(value) => Some(value),
        Fill::Bar(_) | Fill::Account(_) => None,
    }
}

/// The script's own names. Its own registers come right after `globals` while it expands, and end up
/// where `filled` says.
fn names_of(script: &Script, globals: Size, filled: &FilledRegisters) -> Vec<Name> {
    let register = |address: Address, base: u32| match address {
        Address::Local(index) => base.saturating_add(index),
        Address::Global(index) => index,
        // The script's own code has no parameters or result, so no name is at one, and a name that holds a list isn't
        // among these.
        Address::Param { .. } | Address::Result(_) | Address::List(_) => u32::MAX,
    };
    let place = |name: &Named| Name {
        at: name.at,
        kind: name.kind,
        register: match name.kind {
            NameKind::Number => {
                filled.register(File::Num, register(name.value.num.0, globals.nums))
            }
            NameKind::Bool | NameKind::Side | NameKind::Color => {
                filled.register(File::Word, register(name.value.word.0, globals.words))
            }
            NameKind::Text => {
                filled.register(File::Text, register(name.value.text.0, globals.texts))
            }
        },
    };
    script.names.iter().map(place).collect()
}

/// The registers from `at` on.
const fn registers_at(at: Size) -> Registers<u32> {
    Registers {
        num: Num(at.nums),
        word: Word(at.words),
        text: Text(at.texts),
    }
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned as _;
    use alloc::string::{String, ToString as _};
    use alloc::vec::Vec;
    use alloc::{format, vec};
    use core::fmt::Write as _;

    use chartscript_check::check;
    use chartscript_syntax::{NodeId, SyntaxKind, SyntaxNode, SyntaxTree, parse};

    use super::{Expander, expand};
    use crate::ir::Script;
    use crate::lower::lower_unrolling;
    use crate::{MAX_OPERATIONS, Settings};

    /// `code` as an indicator, lowered with every `for` over a range unrolled, and its source.
    /// A script unrolls only the loops that keep state.
    fn unrolled(code: &str) -> (Script, String) {
        let source = format!("chartscript 1\nindicator \"t\"\n{code}\n");
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        assert!(!checked.has_errors(), "the checker takes {code}");
        let script = lower_unrolling(&checked, &loops(&tree)).unwrap();
        (script, source)
    }

    /// Every `for` of `tree`, in node order.
    fn loops(tree: &SyntaxTree) -> Vec<NodeId> {
        let mut found = Vec::new();
        let mut open: Vec<SyntaxNode<'_>> = vec![tree.root()];
        while let Some(node) = open.pop() {
            if node.kind() == SyntaxKind::ForStmt {
                found.push(node.id());
            }
            open.extend(node.children());
        }
        found.sort();
        found
    }

    fn listing(code: &str) -> String {
        let (script, _) = unrolled(code);
        let program = expand(&script, &Settings::new()).unwrap();
        program.listing().to_string()
    }

    fn error(code: &str) -> String {
        let (script, source) = unrolled(code);
        let failed = expand(&script, &Settings::new()).unwrap_err();
        failed.located(&source).to_string()
    }

    // ADR 0014, "Compiling": one copy of the body per pass. ADR 0023: 1 to start, and 1 and its
    // body for each pass.
    #[test]
    fn a_loop_unrolls_to_a_copy_of_its_body_for_each_pass() {
        let code = "input n = 2 \"N\"\nlet t = 0\nfor i in 1..=n {\n    if t < i { t += i }\n}";
        let expected = "\
n0 = 0
n1 = 1
0: charge 5
1: copy n2, n0
2: copy n4, n1
3: set n3, 1
4: less w0, n2, n3
5: jump_if_false w0, 8
6: charge 1
7: add n2, n2, n3
8: charge 3
9: set n3, 2
10: less w0, n2, n3
11: jump_if_false w0, 14
12: charge 1
13: add n2, n2, n3
";
        assert_eq!(listing(code), expected, "two passes");
    }

    // ADR 0014, "Instructions": a range that ends before it starts has no passes, and one whose bound
    // is `na` neither. What's in its body is never expanded, and takes no registers (ADR 0023).
    #[test]
    fn a_loop_without_passes_leaves_its_body_out() {
        for range in ["1..1", "3..=2"] {
            let code = format!(
                "let t = 0\nfor i in {range} {{ let u = t\nt = intrabar_delta(1m) + u }}\nt = 7"
            );
            let (script, _) = unrolled(&code);
            let program = expand(&script, &Settings::new()).unwrap();
            let listing = program.listing().to_string();
            let instructions: Vec<&str> =
                listing.lines().filter(|line| line.contains(": ")).collect();
            assert_eq!(instructions.len(), 4, "{range}: {listing}");
            assert!(instructions[0].ends_with("charge 3"), "{range}: {listing}");
            let filled = u32::try_from(program.nums.len()).unwrap();
            assert_eq!(program.registers.nums, filled + 3, "`t`, `i` and the start");
        }
        assert_eq!(
            error("for i in 0..1 { let x = intrabar_delta(1m) }"),
            "Line 3, column 25: ChartScript can't run `intrabar_delta` yet",
            "with a pass"
        );
    }

    // ADR 0006: a parameter bounds a loop, and each copy has its own bound. A `return` in the loop
    // leaves the function, from any pass.
    #[test]
    fn a_return_leaves_every_pass_of_an_unrolled_loop() {
        let code = "\
fn first_above(level, length) {
    for i in 0..length {
        if i > level { return i }
    }
    return na
}
let a = first_above(close, 2)";
        let expected = "\
n0 = close
n1 = 0
n2 = na
0: charge 7
1: copy n5, n1
2: set n4, 0
3: less w0, n0, n4
4: jump_if_false w0, 8
5: charge 1
6: copy n3, n4
7: jump 17
8: charge 3
9: set n4, 1
10: less w0, n0, n4
11: jump_if_false w0, 15
12: charge 1
13: copy n3, n4
14: jump 17
15: charge 1
16: copy n3, n2
17: charge 1
";
        assert_eq!(listing(code), expected, "two passes, and one end");
    }

    // ADR 0014, "Compiling": loops in loops, each copy with jumps of its own.
    #[test]
    fn loops_unroll_in_loops() {
        let code = "\
let t = 0
for i in 0..2 {
    for j in 5..6 {
        if t > j { t = i }
    }
}";
        let expected = "\
n0 = 0
n1 = 5
0: charge 7
1: copy n2, n0
2: copy n4, n0
3: set n3, 0
4: copy n6, n1
5: set n5, 5
6: less w0, n5, n2
7: jump_if_false w0, 10
8: charge 1
9: copy n2, n3
10: charge 5
11: set n3, 1
12: copy n6, n1
13: set n5, 5
14: less w0, n5, n2
15: jump_if_false w0, 18
16: charge 1
17: copy n2, n3
";
        assert_eq!(listing(code), expected, "two passes of one pass each");
    }

    // BUILTINS.md §2: a constant is checked in each copy, for a built-in that compiles too.
    #[test]
    fn a_built_in_that_compiles_has_its_constants_checked() {
        let code = |length| format!("fn f(n) = sma(close, n * 2)\nlet a = f(3) + f({length})");
        let (script, _) = unrolled(&code(5_000));
        let program = expand(&script, &Settings::new()).unwrap();
        // Each call 2, `n * 2` 1, `sma` 3 and the `= …` 1, and then the `+` and the `let`.
        assert_eq!(program.operations(), 16, "both calls compile");
        assert_eq!(
            error(&code(6_000)),
            "Line 3, column 22 (in f, called on line 4): `sma` needs `length` from 1 to 10,000; \
             this one is 12,000",
            "in the second copy"
        );
    }

    // ADR 0014, "Compiling": the error points at the loop in the script's own code.
    #[test]
    fn an_unrolled_loop_past_the_limit_is_an_error() {
        let limit = "once its functions and loops are expanded, this script has more than 250,000 \
                     operations; it passes the limit in the loop here";
        for code in [
            "let t = 0\nfor i in 0..250_000 { }",
            "let t = 0\nfor i in 0..1e300 { }",
            "let t = 0\nfor i in 0..1_000 { for j in 0..1_000 { t += j } }",
            "fn f(a) = a\nfor i in 0..100_000 { let x = f(i) }",
        ] {
            assert_eq!(error(code), format!("Line 4, column 1: {limit}"), "{code}");
        }
        // 1 for the `for` and 1 for each pass.
        let (script, _) = unrolled("for i in 0..249_999 { }");
        let program = expand(&script, &Settings::new()).unwrap();
        assert_eq!(program.operations(), MAX_OPERATIONS, "exactly the limit");
    }

    /// `statement` with the names it declares made its own, by `index`.
    fn with_own_names(statement: &str, index: usize) -> String {
        statement
            .replace("let r ", &format!("let r{index} "))
            .replace("let s = r", &format!("let s{index} = r{index}"))
            .replace("let t ", &format!("let t{index} "))
            .replace("let c ", &format!("let c{index} "))
            .replace("\nc =", &format!("\nc{index} ="))
            .replace("then r else s", &format!("then r{index} else s{index}"))
    }

    // Issue #120 and ADR 0023: what a script costs bounds the work, also when it's refused. Each
    // statement here once cost nothing, or less than its work.
    #[test]
    fn the_work_stops_soon_after_the_limit() {
        let fields: Vec<String> = (0..7).map(|index| format!("f{index}: a")).collect();
        let record = format!("record({})", fields.join(", "));
        for statement in [
            "if b { }".to_owned(),
            "if b { } else if b { } else { }".to_owned(),
            "x = a".to_owned(),
            "x = min(a, a, a, a, a, a, a, a)".to_owned(),
            "x = many(a, a, a, a, a, a, a, a)".to_owned(),
            "x = none()".to_owned(),
            "for i in 0..0 { }".to_owned(),
            "let r = b and b or b and b".to_owned(),
            "let r = if b then a else if b then a else a".to_owned(),
            format!("let r = {record}"),
            format!("let r = {record}\nlet s = r\nlet t = if b then r else s"),
            "if b { return a }".to_owned(),
            "let c = if b then up else if b then down else na".to_owned(),
            "let c = if b then up else if b then down else na\nc = mix(up, down, 50%)\nc = fade(up, 50%)"
                .to_owned(),
        ] {
            let mut code = String::from(
                "fn none() = 1\nfn many(a, c, d, e, f, g, h, i) = a\nfn f0(a, b) {\n    let x = a\n",
            );
            for index in 0..100 {
                code.push_str(&with_own_names(&statement, index));
                code.push('\n');
            }
            code.push_str("    return x\n}\n");
            // Each function calls the one before 8 times, so the last would run 8^10 copies.
            for level in 1..=10 {
                let before = level - 1;
                let call = format!("f{before}(a, b)");
                let calls = vec![call; 8].join(" + ");
                writeln!(code, "fn f{level}(a, b) = {calls}").unwrap();
            }
            code.push_str("let all_of_it = f10(close, true)");

            let (script, _) = unrolled(&code);
            for body in &script.bodies {
                let units: usize = body
                    .steps
                    .iter()
                    .map(|step| usize::try_from(step.units).unwrap())
                    .sum();
                assert!(
                    body.steps.len() <= 8 * units,
                    "{} steps for {units} units of {statement}",
                    body.steps.len()
                );
            }
            let mut expander = Expander::new(&script, &[]).unwrap();
            expander.run().unwrap_err();
            let written = expander.writer.instructions.len();
            let limit = usize::try_from(MAX_OPERATIONS).unwrap();
            assert!(
                written <= 4 * limit,
                "{written} instructions for {statement}"
            );
        }
    }
}
