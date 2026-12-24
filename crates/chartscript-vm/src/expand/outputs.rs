//! The outputs of the expanded code, and which colours each can have.

use alloc::vec::Vec;

use chartscript_maths::whole_index;

use super::solve::{Refused, solve};
use super::{Expander, Frame};
use crate::MAX_OUTPUT_COLORS;
use crate::colors::ColorTable;
use crate::error::{CompileError, CompileErrorKind};
use crate::ir::OutputStep;
use crate::outputs::{Output, OutputKind};
use crate::program::callers;

/// What a script draws, and the colours it draws with.
pub(super) struct Drawing {
    pub(super) outputs: Vec<Output>,
    pub(super) colors: ColorTable,
}

impl<'a> Expander<'a> {
    /// Expands the output of `step`. `None` if it isn't there, or if its constant isn't one, which is
    /// a bug.
    pub(super) fn output(&mut self, frame: &Frame<'a>, step: OutputStep) -> Option<()> {
        let mut output = self.script.outputs.get(step.index)?.clone();
        if let Some(register) = step.constant {
            let value = self.constants.value(self.num(frame, register).0)?;
            match &mut output.kind {
                OutputKind::Plot { offset, .. } | OutputKind::Marker { offset, .. } => {
                    *offset = whole(value);
                }
                OutputKind::Hline { price, .. } => *price = value,
                OutputKind::Fill
                | OutputKind::PaintCandles
                | OutputKind::PaintBackground
                | OutputKind::Show => return None,
            }
        }
        let color = self.colors.in_register(self.word(frame, step.color).0);
        self.outputs.push((output, color));
        Some(())
    }

    /// Works out the colours of the whole script and of each output, once every step is expanded.
    pub(super) fn drawing(&mut self) -> Result<Drawing, CompileError> {
        let solved = solve(&self.colors).map_err(|Refused { origin, kind }| CompileError {
            calls: callers(&self.writer.calls, origin.call).collect(),
            ..CompileError::new(origin.span, kind)
        })?;
        let mut outputs = Vec::new();
        let mut total = 0_u32;
        for (mut output, value) in core::mem::take(&mut self.outputs) {
            let place = usize::try_from(value).unwrap_or(usize::MAX);
            let set = solved.sets.get(place).copied().unwrap_or_default();
            total = total.saturating_add(set.len());
            if total > MAX_OUTPUT_COLORS {
                let kind = CompileErrorKind::TooManyOutputColors;
                return Err(CompileError::new(output.span, kind));
            }
            output.colors = set.iter().collect();
            outputs.push(output);
        }
        Ok(Drawing {
            outputs,
            colors: solved.table,
        })
    }
}

/// The whole number `value` as bars, or the nearest that an offset can be: 4,294,967,295 either way. So a
/// host can add it to a row.
fn whole(value: f64) -> i64 {
    let bars = i64::from(whole_index(value.abs()).unwrap_or(u32::MAX));
    if value.is_sign_negative() {
        bars.saturating_neg()
    } else {
        bars
    }
}
