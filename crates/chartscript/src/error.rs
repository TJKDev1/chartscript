//! What can go wrong with a script, from its text to its last bar.

use alloc::vec::Vec;
use core::fmt::{self, Display as _};

use chartscript_check::ScriptError;
use chartscript_syntax::{LineIndex, Span};
use chartscript_vm::{CompileError, RunError};

/// Why a script doesn't compile, or stopped.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Error {
    /// The script has errors.
    Script {
        /// The first 100, in source order, and at most one for each statement.
        errors: Vec<ScriptError>,
        /// How many more there are.
        more: usize,
    },
    /// A setting doesn't suit its input, the script uses a part of the language that doesn't run yet, or
    /// it's too large once its functions and loops are expanded.
    Compile(CompileError),
    /// A run stopped.
    Run(RunError),
}

impl Error {
    /// The error as a user sees it, with its place in `source`, the script's text, before the message:
    /// `Line 5, column 9: …`. The errors of [`Error::Script`] each have a line, and a last line says how
    /// many more there are: `and 37 more errors`.
    #[must_use]
    pub fn located<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        fmt::from_fn(move |f| match self {
            Self::Script { errors, more } => {
                let lines = errors
                    .iter()
                    .map(|error| (error.span(), error.message(source)));
                write_lines(f, lines, (*more, "error"), source)
            }
            Self::Compile(error) => error.located(source).fmt(f),
            Self::Run(error) => error.located(source).fmt(f),
        })
    }
}

/// Writes each of `found`, a place in `source` and its message, on a line of its own. Then, if there are
/// `more` than those, how many, with what they are: "and 37 more errors".
pub(crate) fn write_lines(
    f: &mut fmt::Formatter<'_>,
    found: impl Iterator<Item = (Span, impl fmt::Display)>,
    (more, noun): (usize, &str),
    source: &str,
) -> fmt::Result {
    let lines = LineIndex::new(source);
    let mut between = "";
    for (span, message) in found {
        let at = lines.line_column(source, span.start);
        write!(
            f,
            "{between}Line {}, column {}: {message}",
            at.line, at.column
        )?;
        between = "\n";
    }
    match more {
        0 => Ok(()),
        1 => write!(f, "{between}and 1 more {noun}"),
        _ => write!(f, "{between}and {more} more {noun}s"),
    }
}
