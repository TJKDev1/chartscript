//! `when` blocks, and the calls that only they may make (LANGUAGE.md §8, BUILTINS.md §14).

use alloc::collections::BTreeSet;

use chartscript_check::builtins::{Builtin, Param, ParamType, Passing, ValueType};
use chartscript_maths::{NA, read_literal};
use chartscript_syntax::Span;
use chartscript_syntax::ast::{self, AstNode, CallSuffix, Expr, WhenStmt, WhenTiming};

use super::calls::moved;
use super::expressions::Goal;
use super::inputs::without_brackets;
use super::{Lowered, Lowerer, Stop};
use crate::effects::{EnterUnits, ExitSide, Message, Signal, SignalKind, Unit};
use crate::instruction::{Instruction, Timing};
use crate::ir::{Address, Lasting, Op, When};
use crate::prices;
use crate::registers::{PackedSize, Registers, Size};

impl<'a> Lowerer<'a> {
    /// `when condition on … { … }`. The condition is worked out on every run, and a slot keeps what it was
    /// on the last closed bar.
    pub(super) fn when(&mut self, event: WhenStmt<'a>) -> Lowered<()> {
        let span = event.syntax().span();
        let bug = Stop::Bug(span);
        let written = event
            .timing()
            .map_or(Some(ast::Timing::Close), WhenTiming::timing);
        let timing = written.and_then(timing_of).ok_or(bug)?;
        let mark = self.mark();
        let condition = self.value(event.condition(), span)?.word;
        self.release(mark);
        let slots = self.body.current.state;
        self.body.current.state = slots.plus(Size::WORD);
        let done = self.new_label();
        let head = When {
            timing,
            condition,
            slot: slots.words,
            done,
        };
        self.step(prices::OPERATION, span, Op::Lasting(Lasting::When(head)));
        self.block(event.block().ok_or(bug)?)?;
        self.step(0, span, Op::Label(done));
        Ok(())
    }

    /// The call `arguments` of the effect `builtin`, at `at`: works out its arguments in the order they're
    /// written, pays, and fires with their values in the order of its parameters.
    pub(super) fn effect(
        &mut self,
        builtin: &'static Builtin,
        arguments: CallSuffix<'a>,
        at: Span,
    ) -> Lowered<()> {
        let kind = self.signal_kind(builtin.name, arguments, at)?;
        let size = kind.size();
        let mark = self.mark();
        let values = self.fresh(size);
        self.amounts(builtin, arguments, values, at)?;
        let args = u32::try_from(arguments.args().count()).unwrap_or(u32::MAX);
        let fire = Instruction::Fire {
            signal: u32::try_from(self.signals.len()).unwrap_or(u32::MAX),
            nums: values.num,
            words: values.word,
            size: PackedSize::of(size).ok_or(Stop::Bug(at))?,
        };
        self.emit(prices::call(args), at, fire);
        self.release(mark);
        self.signals.push(Signal {
            span: at,
            kind,
            first: self.fires,
        });
        self.fires = self.fires.plus(size);
        Ok(())
    }

    /// What the effect `name` is, with what `arguments` say of it before the first bar. If an alert's message has
    /// a `{…}`, this also writes the code that prints it.
    fn signal_kind(
        &mut self,
        name: &str,
        arguments: CallSuffix<'a>,
        at: Span,
    ) -> Lowered<SignalKind> {
        let bug = Stop::Bug(at);
        let first = arguments.args().next().and_then(ast::Arg::value);
        Ok(match name {
            "alert" => SignalKind::Alert {
                message: self.message(first.ok_or(bug)?)?,
            },
            "enter" => SignalKind::Enter(EnterUnits {
                size: self.unit_of("size", arguments).ok_or(bug)?,
                stop: self.unit_of("stop", arguments).unwrap_or(Unit::Number),
                take: self.unit_of("take", arguments).unwrap_or(Unit::Number),
                trail: self.unit_of("trail", arguments).unwrap_or(Unit::Number),
            }),
            "exit" => SignalKind::Exit {
                side: first
                    .and_then(|side| self.written_name(side))
                    .and_then(ExitSide::named)
                    .ok_or(bug)?,
                // Its default is `100%`.
                size: self.unit_of("size", arguments).unwrap_or(Unit::Fraction),
            },
            "cancel" => SignalKind::Cancel,
            _ => return Err(bug),
        })
    }

    /// The message `written` of an alert. One with a `{…}` is printed here, so that the alert comes right after.
    fn message(&mut self, written: Expr<'a>) -> Lowered<Message> {
        if let Some(Expr::Text(text)) = without_brackets(written)
            && text.value().is_none()
        {
            self.print(text)?;
            return Ok(Message::Printed);
        }
        self.literal_text(written).map(Message::Literal)
    }

    /// The unit of the argument for the parameter `name`, if there is one.
    fn unit_of(&self, name: &str, arguments: CallSuffix<'a>) -> Option<Unit> {
        let found = arguments.args().find(|arg| self.is_passed_to(*arg, name))?;
        Some(match self.type_of(found.value()?) {
            Some(ValueType::Fraction) => Unit::Fraction,
            Some(ValueType::Risk) => Unit::Risk,
            // A bare `na` too.
            _ => Unit::Number,
        })
    }

    /// Works out the numbers and the side among `arguments`, and puts each at its place from `values` on. An
    /// amount that's left out is `na`, and for the size of an `exit` all of the position.
    fn amounts(
        &mut self,
        builtin: &'static Builtin,
        arguments: CallSuffix<'a>,
        values: Registers<Address>,
        at: Span,
    ) -> Lowered<()> {
        let bug = Stop::Bug(at);
        let params = builtin.signature.ok_or(bug)?.params;
        let mut given = BTreeSet::new();
        for arg in arguments.args() {
            let found = self.checked.types().parameter(arg.syntax().id());
            let param = found.ok_or(bug)?.param;
            given.insert(param.name);
            let Some((place, size)) = place_of(param, params) else {
                continue;
            };
            let goal = Goal::part(moved(values, place), size);
            let mark = self.mark();
            self.value_into(arg.value(), at, goal)?;
            self.release(mark);
        }
        for param in params.iter().filter(|param| !given.contains(param.name)) {
            if let Some((place, size)) = place_of(param, params) {
                let Passing::Optional { default } = param.passing else {
                    return Err(bug);
                };
                let number = if default == "na" {
                    NA
                } else {
                    read_literal(default).map_err(|_error| bug)?
                };
                let from = self.constant_num(number);
                self.copy(moved(values, place), from, size, at);
            }
        }
        Ok(())
    }
}

/// Where the value of `param`, one of `params`, is among the values of its effect, and its size. `None` for a
/// text, which isn't among them, and for the side of an `exit`, which is the same on every bar.
fn place_of(param: &Param, params: &[Param]) -> Option<(Size, Size)> {
    let mut place = Size::default();
    for other in params {
        let size = match other.ty {
            ParamType::Value(ValueType::Text) | ParamType::Constant(_) => None,
            ParamType::Value(ValueType::Side) => Some(Size::WORD),
            ParamType::Value(_) | ParamType::OneOf(_) | ParamType::Series | ParamType::Item | _ => {
                Some(Size::NUM)
            }
        };
        if other.name == param.name {
            return size.map(|found| (place, found));
        }
        place = place.plus(size.unwrap_or_default());
    }
    None
}

/// Whether `name` is an effect that compiles.
pub(super) fn is_effect(name: &str) -> bool {
    matches!(name, "alert" | "enter" | "exit" | "cancel")
}

/// The timing that the words `on …` name.
const fn timing_of(written: ast::Timing) -> Option<Timing> {
    Some(match written {
        ast::Timing::Close => Timing::Close,
        ast::Timing::Tick => Timing::Tick,
        ast::Timing::EveryBar => Timing::EveryBar,
        ast::Timing::EveryTick => Timing::EveryTick,
        _ => return None,
    })
}
