//! From the checked tree to flat code (ADR 0014, "Compiling").
//!
//! [`lower`] walks the script's own code once, and then each function something calls, once
//! however often it's called. It looks up every name, drops the brackets, spells out `total += x`
//! and gives each value a register, so that [`expand`](crate::expand) repeats none of it. Nothing
//! after this sees the tree.
//!
//! The walk follows the tree with recursion, as the type checker does. The tree is at most 773
//! levels deep (ADR 0015), which fits in the plugin's stack.
//!
//! **Registers.** A body takes its registers like a stack. [`fresh`](Lowerer::fresh) takes the next
//! ones, and [`release`](Lowerer::release) frees every one taken since a mark. An operation takes its
//! result first and its operands after it, so freeing the operands keeps the result. A name, a
//! constant or a parameter isn't copied when it's read: [`value`](Lowerer::value) gives the register
//! it's already in, an *alias*, which the caller may read and never write. An alias stays right
//! because only a statement assigns a name, and a function can't assign its caller's.
//!
//! What the compiler can't translate yet becomes an [`Op::Missing`] step. The code after it in the
//! same body can't run, so the walk leaves it out.

mod calls;
mod chain;
mod colors;
mod effects;
mod expressions;
mod globals;
mod history;
mod inputs;
mod kernels;
mod lists;
mod outputs;
mod statements;
mod strategies;
mod suffixes;
mod texts;
mod value_when;

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;
use core::mem;

use chartscript_check::builtins::ValueType;
use chartscript_check::{Checked, DeclarationId, Resolution, Type, TypeKind};
use chartscript_syntax::ast::{
    AssignStmt, AstNode, Expr, FnBody, FnDecl, Header, Item, Script as ScriptView, Stmt,
};
use chartscript_syntax::{NodeId, Span};

use crate::effects::Signal;
use crate::error::{CompileError, CompileErrorKind};
use crate::instruction::Instruction;
use crate::ir::{
    Address, ArgumentPlace, Body, History, KernelStep, Lasting, Named, Op, Script, State, Step,
    Target, ValueWhenStep,
};
use crate::missing::Missing;
use crate::outputs::Output;
use crate::program::NameKind;
use crate::registers::{Num, Registers, Size, Text, Word};
use crate::strategy::{AccountField, StrategyOptions};
use crate::texts::Template;
use colors::BodyColors;
use globals::Globals;

/// Writes `checked`, a script without errors, as flat code.
pub(crate) fn lower(checked: &Checked<'_>) -> Result<Script, CompileError> {
    lower_unrolling(checked, checked.placement().unrolled_loops())
}

/// Writes `checked` as flat code that unrolls the `for` statements `unrolled`, sorted. It's a
/// function of its own only for the tests, which unroll ordinary loops too.
pub(crate) fn lower_unrolling(
    checked: &Checked<'_>,
    unrolled: &[NodeId],
) -> Result<Script, CompileError> {
    let mut lowerer = Lowerer {
        checked,
        unrolled,
        bodies: Vec::new(),
        functions: Vec::new(),
        body_of: BTreeMap::new(),
        inputs: Vec::new(),
        input_at: BTreeMap::new(),
        globals: Globals::default(),
        assigned: assigned_names(checked),
        names: Vec::new(),
        input_histories: Vec::new(),
        input_history_at: BTreeMap::new(),
        outputs: Vec::new(),
        kernel_steps: Vec::new(),
        value_when_steps: Vec::new(),
        draws: Size::default(),
        signals: Vec::new(),
        templates: Vec::new(),
        fires: Size::default(),
        strategy: None,
        account_history_at: BTreeMap::new(),
        body: BodyWriter::default(),
    };
    lowerer.run()?;
    Ok(Script {
        bodies: lowerer.bodies,
        inputs: lowerer.inputs,
        nums: lowerer.globals.nums,
        words: lowerer.globals.words,
        texts: lowerer.globals.texts,
        names: lowerer.names,
        input_histories: lowerer.input_histories,
        outputs: lowerer.outputs,
        kernel_steps: lowerer.kernel_steps,
        value_when_steps: lowerer.value_when_steps,
        draws: lowerer.draws,
        signals: lowerer.signals,
        templates: lowerer.templates,
        fires: lowerer.fires,
        strategy: lowerer.strategy,
    })
}

/// Why the walk stops before the end of what it's in.
#[derive(Clone, Copy, Debug)]
enum Stop {
    /// It wrote an [`Op::Missing`], so nothing after that in the same body or unrolled loop runs.
    Missing,
    /// A checked script can't have what's at this span, so ChartScript has a bug.
    Bug(Span),
}

/// What a part of the walk gives, unless it stops.
type Lowered<T> = Result<T, Stop>;

struct Lowerer<'a> {
    checked: &'a Checked<'a>,
    unrolled: &'a [NodeId],
    /// The bodies written so far, the script's own first.
    bodies: Vec<Body>,
    /// The functions called so far. The body of the one at index `i` is body `i + 1`.
    functions: Vec<DeclarationId>,
    body_of: BTreeMap<DeclarationId, usize>,
    inputs: Vec<crate::ir::Input>,
    /// The place of each input in `inputs`.
    input_at: BTreeMap<DeclarationId, usize>,
    globals: Globals,
    /// Each name a statement assigns after its declaration.
    assigned: BTreeSet<DeclarationId>,
    /// The names that a machine can say the value of.
    names: Vec<Named>,
    /// The inputs whose history something reads, and where each is among them.
    input_histories: Vec<History>,
    input_history_at: BTreeMap<DeclarationId, usize>,
    outputs: Vec<Output>,
    /// The calls that a kernel works out.
    kernel_steps: Vec<KernelStep>,
    /// The calls of `value_when`.
    value_when_steps: Vec<ValueWhenStep>,
    /// How many values of each file the outputs so far draw.
    draws: Size,
    /// The alerts and orders so far, and how many values of each file they fire with.
    signals: Vec<Signal>,
    fires: Size,
    /// The texts with a `{…}` so far.
    templates: Vec<Template>,
    /// The options of the header, for a strategy.
    strategy: Option<StrategyOptions>,
    /// Where the values of the account whose history something reads are among `input_histories`.
    account_history_at: BTreeMap<AccountField, usize>,
    body: BodyWriter,
}

/// The body being written.
#[derive(Debug, Default)]
struct BodyWriter {
    current: Body,
    /// Where each `let`, `state`, parameter and loop variable is.
    names: BTreeMap<DeclarationId, Registers<Address>>,
    /// The `state`s declared so far, and the slots of each.
    states: Vec<State>,
    slots: BTreeMap<DeclarationId, Size>,
    /// Where each name whose history is read is among the body's histories.
    history_at: BTreeMap<DeclarationId, usize>,
    /// How many `return`s it has so far, and how many things that keep something from bar to bar
    /// and so have to run on every bar.
    returns: u32,
    keepers: u32,
    /// The registers in use. Later ones are free.
    used: Size,
    /// The labels made so far, in the body or in the unrolled loop the walk is in.
    labels: u32,
    colors: BodyColors,
}

impl Lowerer<'_> {
    fn run(&mut self) -> Result<(), CompileError> {
        let written = self.script();
        self.close_body(written)?;
        // Writing a function can add the ones it calls to the list.
        let mut next = 0_usize;
        while let Some(function) = self.functions.get(next).copied() {
            let function_written = self.function(function);
            self.close_body(function_written)?;
            next = next.saturating_add(1);
        }
        Ok(())
    }

    /// Writes the script's own code.
    fn script(&mut self) -> Lowered<()> {
        let root = self.checked.tree().root();
        let script = ScriptView::cast(root).ok_or(Stop::Bug(root.span()))?;
        match script.header() {
            Some(Header::Library(header)) => {
                return self.missing(Missing::Libraries, header.syntax().span());
            }
            Some(Header::Strategy(header)) => {
                self.strategy = Some(strategies::options_of(header)?);
            }
            Some(Header::Indicator(_) | _) | None => {}
        }
        for item in script.items() {
            match item {
                Item::Input(input) => self.input(input)?,
                Item::Group(group) => {
                    for input in group.inputs() {
                        self.input(input)?;
                    }
                }
                Item::Stmt(statement) => {
                    self.statement(statement)?;
                    // A `for` declares a name too, its variable, which lives only in its block.
                    if matches!(statement, Stmt::Let(_) | Stmt::State(_)) {
                        self.note_name(statement.syntax().id());
                    }
                }
                // A function is written when something calls it.
                Item::Fn(_) | _ => {}
            }
        }
        Ok(())
    }

    /// Writes the body of the function `id`.
    fn function(&mut self, id: DeclarationId) -> Lowered<()> {
        let checked = self.checked;
        let bug = Stop::Bug(Span::new(0, 0));
        let declaration = checked.names().declaration(id).ok_or(bug)?;
        self.body.current.name = Some(declaration.name);
        let function = checked
            .tree()
            .node(declaration.node)
            .and_then(FnDecl::cast)
            .ok_or(Stop::Bug(declaration.name))?;
        for (index, param) in (0_u32..).zip(function.params()) {
            if let Some(declared) = checked.names().declared_by(param.syntax().id()) {
                let place = Address::Param {
                    index,
                    place: ArgumentPlace::FIRST,
                };
                self.body.names.insert(declared, all_at(place));
            }
        }
        match function.body() {
            Some(FnBody::Expr(value)) => self.give_result(value, value.syntax().span()),
            Some(FnBody::Block(block)) => self.block(block),
            Some(_) | None => Err(Stop::Bug(declaration.name)),
        }
    }

    /// Notes the name that `statement` of the script's own code declares, if it declares one that
    /// holds one value.
    fn note_name(&mut self, statement: NodeId) {
        let checked = self.checked;
        let Some(id) = checked.names().declared_by(statement) else {
            return;
        };
        let Some(ty) = checked.types().of_declaration(id) else {
            return;
        };
        let declared = checked.names().declaration(id);
        let Some((name, value)) = declared.zip(self.body.names.get(&id)) else {
            return;
        };
        let kind = match checked.types().kind(ty) {
            TypeKind::Value(ValueType::Number | ValueType::Fraction | ValueType::Risk)
            | TypeKind::Unknown => NameKind::Number,
            TypeKind::Value(ValueType::Bool) => NameKind::Bool,
            TypeKind::Value(ValueType::Side) => NameKind::Side,
            TypeKind::Value(ValueType::Color) => NameKind::Color,
            TypeKind::Value(ValueType::Text) => NameKind::Text,
            TypeKind::Value(_)
            | TypeKind::Record(_)
            | TypeKind::List(_)
            | TypeKind::Nothing
            | _ => return,
        };
        self.names.push(Named {
            at: name.name,
            kind,
            value: *value,
        });
    }

    /// Ends the body being written and adds it to the others.
    fn close_body(&mut self, written: Lowered<()>) -> Result<(), CompileError> {
        if let Err(Stop::Bug(span)) = written {
            return Err(CompileError::new(span, CompileErrorKind::Internal));
        }
        // A `return` at the very end needn't jump there.
        if let Some(Step {
            op: Op::Run(Instruction::Jump {
                target: Target::Exit,
            }),
            ..
        }) = self.body.current.steps.last()
        {
            self.body.current.steps.pop();
        }
        let end = Span::new(0, 0);
        self.step(0, end, Op::Exit);
        self.end_returns(end);
        // The histories before the slots: on the first bar, a `state`'s ring gets the initial value,
        // which is in its slot until the save.
        for index in 0..self.body.current.histories.len() {
            self.step(0, end, Op::Lasting(Lasting::Keep(index)));
        }
        for state in mem::take(&mut self.body.states) {
            self.step(0, end, Op::Lasting(Lasting::Save(state)));
        }
        let BodyWriter {
            current: mut body,
            labels,
            ..
        } = mem::take(&mut self.body);
        body.labels = labels;
        self.bodies.push(body);
        Ok(())
    }

    /// Notes that what's at `at` keeps something from bar to bar, so it has to run on every bar. The
    /// checker refuses one after an early `return` (LANGUAGE.md §9), because the bars that return
    /// early would keep another value than the script's. This is the safeguard: it stops there if
    /// one gets here anyway.
    fn note_keeper(&mut self, at: Span) -> Lowered<()> {
        self.body.keepers = self.body.keepers.saturating_add(1);
        if self.body.returns > 0 {
            return Err(Stop::Bug(at));
        }
        Ok(())
    }

    /// Writes a step.
    fn step(&mut self, units: u32, at: Span, op: Op) {
        self.body.current.steps.push(Step { units, at, op });
    }

    /// Writes an instruction that costs `units`.
    fn emit(&mut self, units: u32, at: Span, instruction: Instruction<Address, Target>) {
        self.step(units, at, Op::Run(instruction));
    }

    /// Writes a cost with nothing to run.
    fn pay(&mut self, units: u32, at: Span) {
        self.step(units, at, Op::Pay);
    }

    /// Writes that `what`, at `at`, is missing, and stops.
    fn missing<T>(&mut self, what: Missing, at: Span) -> Lowered<T> {
        self.step(0, at, Op::Missing(what));
        Err(Stop::Missing)
    }

    /// Makes a label, to place with [`Op::Label`].
    fn new_label(&mut self) -> u32 {
        let label = self.body.labels;
        self.body.labels = label.saturating_add(1);
        label
    }

    /// What's in use now, to [`release`](Self::release) what's taken after it.
    const fn mark(&self) -> Size {
        self.body.used
    }

    /// Frees every register taken since `mark`.
    const fn release(&mut self, mark: Size) {
        self.body.used = mark;
    }

    /// Takes the next free registers.
    fn fresh(&mut self, size: Size) -> Registers<Address> {
        let used = self.body.used;
        self.body.used = used.plus(size);
        Registers {
            num: Num(Address::Local(used.nums)),
            word: Word(Address::Local(used.words)),
            text: Text(Address::Local(used.texts)),
        }
    }

    /// Copies a value of `size` from `from` to `to`, unless it's there already.
    fn copy(&mut self, to: Registers<Address>, from: Registers<Address>, size: Size, at: Span) {
        if size.nums > 0 && to.num != from.num {
            let copy = Instruction::CopyNums {
                to: to.num,
                from: from.num,
                count: size.nums,
            };
            self.emit(0, at, copy);
        }
        if size.words > 0 && to.word != from.word {
            let copy = Instruction::CopyWords {
                to: to.word,
                from: from.word,
                count: size.words,
            };
            self.emit(0, at, copy);
        }
        if size.texts > 0 && to.text != from.text {
            let copy = Instruction::CopyTexts {
                to: to.text,
                from: from.text,
                count: size.texts,
            };
            self.emit(0, at, copy);
        }
    }

    /// The size of a value of type `ty` that's kept outside the registers: in a `state`, a list or a `value_when`. No
    /// text can be yet (#25), so one stops at `at`.
    fn kept_size_of(&mut self, ty: Type, at: Span) -> Lowered<Size> {
        let size = self.size_of(ty, at)?;
        if size.texts > 0 {
            return self.missing(Missing::Values(ValueType::Text), at);
        }
        Ok(size)
    }

    /// The registers a value of type `ty` takes, or a stop at `at` for a type that's missing.
    fn size_of(&mut self, ty: Type, at: Span) -> Lowered<Size> {
        let checked = self.checked;
        match checked.types().kind(ty) {
            TypeKind::Value(ValueType::Number | ValueType::Fraction | ValueType::Risk)
            // Nothing fixes the type of a bare `na` that's never used as a colour, so it's a
            // number (LANGUAGE.md §5).
            | TypeKind::Unknown => Ok(Size::NUM),
            TypeKind::Value(
                ValueType::Bool
                | ValueType::Side
                | ValueType::Color
                | ValueType::Dash
                | ValueType::PlotKind
                | ValueType::Shape
                | ValueType::Place,
            ) => Ok(Size::WORD),
            TypeKind::Value(ValueType::Text) => Ok(Size::TEXT),
            TypeKind::Value(other @ (ValueType::Timeframe | ValueType::Symbol)) => {
                self.missing(Missing::Values(other), at)
            }
            TypeKind::Record(fields) => fields.iter().try_fold(Size::default(), |size, field| {
                Ok(size.plus(self.size_of(field.ty(), at)?))
            }),
            // A list is never in a register.
            TypeKind::List(_) | TypeKind::Nothing => Ok(Size::default()),
            TypeKind::Value(_) | _ => Err(Stop::Bug(at)),
        }
    }
}

/// The names a statement of `checked` assigns after their declaration.
fn assigned_names(checked: &Checked<'_>) -> BTreeSet<DeclarationId> {
    let mut assigned = BTreeSet::new();
    let mut open = Vec::from([checked.tree().root()]);
    while let Some(node) = open.pop() {
        if let Some(Expr::Name(name)) = AssignStmt::cast(node).and_then(AssignStmt::target)
            && let Some(Resolution::Declared(id)) = checked.names().resolution(name.syntax().id())
        {
            assigned.insert(id);
        }
        open.extend(node.children());
    }
    assigned
}

/// The value that starts at `place` in every file.
const fn all_at(place: Address) -> Registers<Address> {
    Registers {
        num: Num(place),
        word: Word(place),
        text: Text(place),
    }
}
