//! The checker's driver: every pass in order, and one list of the script's errors, syntax and
//! check errors together, as GRAMMAR.md §7, "How many errors", limits them.

use alloc::vec::Vec;
use core::fmt;

use chartscript_syntax::{MAX_ERRORS, Span, SyntaxError, SyntaxErrorKind, SyntaxTree};

use crate::{
    CheckError, Constants, History, Names, Placement, Types, check_constants, check_history,
    check_placement, check_types, resolve_names,
};

/// Checks `tree`: resolves its names, then checks its types, its reads of history, where its
/// statements and calls go, and its constants, and merges the errors of all of them with the
/// syntax errors.
///
/// Every pass runs, whatever the passes before it found. Each skips the statements that hold a
/// syntax error and gives nothing more for a name or a value an earlier pass couldn't make sense
/// of, so a mistake gives one error (GRAMMAR.md §7).
#[must_use]
pub fn check(tree: &SyntaxTree) -> Checked {
    let names = resolve_names(tree);
    let types = check_types(tree, &names);
    let history = check_history(tree, &names, &types);
    let placement = check_placement(tree, &names, &history);
    let constants = check_constants(tree, &names, &types, &history, &placement);
    let checks = [
        (names.errors(), names.more_errors()),
        (types.errors(), types.more_errors()),
        (history.errors(), history.more_errors()),
        (placement.errors(), placement.more_errors()),
        (constants.errors(), constants.more_errors()),
    ];
    let (errors, more_errors) = merged_errors(tree, checks);
    Checked {
        names,
        types,
        history,
        placement,
        constants,
        errors,
        more_errors,
    }
}

/// What [`check`] found in a script: each pass's result, and the script's errors.
#[derive(Clone, Debug)]
pub struct Checked {
    names: Names,
    types: Types,
    history: History,
    placement: Placement,
    constants: Constants,
    /// In source order, at most `MAX_ERRORS` but for internal errors.
    errors: Vec<ScriptError>,
    /// How many errors past `MAX_ERRORS` were left out.
    more_errors: usize,
}

impl Checked {
    /// The script's names: what each name means.
    #[must_use]
    pub const fn names(&self) -> &Names {
        &self.names
    }

    /// The script's types.
    #[must_use]
    pub const fn types(&self) -> &Types {
        &self.types
    }

    /// The script's reads of history.
    #[must_use]
    pub const fn history(&self) -> &History {
        &self.history
    }

    /// Where the script's statements and calls go, and what keeps state.
    #[must_use]
    pub const fn placement(&self) -> &Placement {
        &self.placement
    }

    /// The script's constants.
    #[must_use]
    pub const fn constants(&self) -> &Constants {
        &self.constants
    }

    /// The script's errors, syntax and check errors together, in the order of their spans'
    /// starts: the first [`MAX_ERRORS`] (GRAMMAR.md §7, "How many errors"). Errors that start
    /// together keep the passes' order, syntax errors first. An internal error, a bug in
    /// ChartScript, is kept past them, so it's never hidden.
    #[must_use]
    pub fn errors(&self) -> &[ScriptError] {
        &self.errors
    }

    /// How many errors past the first [`MAX_ERRORS`] were left out: the 37 of `and 37 more
    /// errors` (GRAMMAR.md §7).
    #[must_use]
    pub const fn more_errors(&self) -> usize {
        self.more_errors
    }
}

/// An error in a script: a syntax error, or one the checker found.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ScriptError {
    /// An error the lexer or the parser found (GRAMMAR.md §7).
    Syntax(SyntaxError),
    /// An error one of the checker's passes found.
    Check(CheckError),
}

impl ScriptError {
    /// The source the error points at.
    #[must_use]
    pub const fn span(&self) -> Span {
        match self {
            Self::Syntax(error) => error.span,
            Self::Check(error) => error.span,
        }
    }

    /// The error's message, in the language's words. It quotes `source`, the script the error was
    /// found in.
    #[must_use]
    pub fn message<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        ScriptMessage {
            error: self,
            source,
        }
    }
}

/// A [`ScriptError`]'s message, with the source it quotes.
struct ScriptMessage<'a> {
    error: &'a ScriptError,
    source: &'a str,
}

impl fmt::Display for ScriptMessage<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.error {
            ScriptError::Syntax(error) => error.message(self.source).fmt(f),
            ScriptError::Check(error) => error.message(self.source).fmt(f),
        }
    }
}

/// The first [`MAX_ERRORS`] of the syntax errors and the errors of each pass in `checks`, each
/// with how many it left out: in source order, with any internal error past them, and how many
/// were left out in all.
///
/// Each list holds its own first errors in source order, and counts the rest. The ones a list
/// left out all start after its last one kept, so they would be cut here too: the first
/// [`MAX_ERRORS`] of the merged lists are the first of the script.
fn merged_errors(
    tree: &SyntaxTree,
    checks: [(&[CheckError], usize); 5],
) -> (Vec<ScriptError>, usize) {
    let mut all: Vec<ScriptError> = tree
        .errors()
        .iter()
        .cloned()
        .map(ScriptError::Syntax)
        .collect();
    let mut more = tree.more_errors();
    for (errors, more_errors) in checks {
        all.extend(errors.iter().cloned().map(ScriptError::Check));
        more = more.saturating_add(more_errors);
    }
    let (kept, left_out) = capped(all, ScriptError::span, |error| {
        matches!(
            error,
            ScriptError::Syntax(SyntaxError {
                kind: SyntaxErrorKind::Internal,
                ..
            })
        )
    });
    (kept, more.saturating_add(left_out))
}

/// The first [`MAX_ERRORS`] of `errors` in the order of their spans' starts, then those past them
/// that are `internal`, and how many were left out. Errors that start together keep their order.
fn capped<E>(
    mut errors: Vec<E>,
    span: impl Fn(&E) -> Span,
    internal: impl Fn(&E) -> bool,
) -> (Vec<E>, usize) {
    errors.sort_by_key(|error| span(error).start);
    let past = errors.split_off(MAX_ERRORS.min(errors.len()));
    let mut left_out = 0_usize;
    for error in past {
        if internal(&error) {
            errors.push(error);
        } else {
            left_out = left_out.saturating_add(1);
        }
    }
    (errors, left_out)
}

#[cfg(test)]
mod tests {
    use alloc::vec;
    use alloc::vec::Vec;

    use chartscript_syntax::{MAX_ERRORS, Span};

    use super::capped;

    /// An error at `start`, whether it's internal, and a tag to tell errors apart.
    type Error = (u32, bool, usize);

    fn capped_errors(errors: Vec<Error>) -> (Vec<Error>, usize) {
        capped(
            errors,
            |&(start, _, _)| Span::new(start, start.saturating_add(1)),
            |&(_, internal, _)| internal,
        )
    }

    // GRAMMAR.md §7, "How many errors": the first 100 in source order, and the rest counted.
    #[test]
    fn keeps_the_first_100_in_source_order() {
        let errors: Vec<Error> = (0..150_u32).rev().map(|start| (start, false, 0)).collect();
        let (kept, left_out) = capped_errors(errors);
        let starts: Vec<u32> = kept.iter().map(|&(start, _, _)| start).collect();
        assert_eq!(starts, (0..100).collect::<Vec<u32>>());
        assert_eq!(left_out, 50);
    }

    #[test]
    fn keeps_errors_that_start_together_in_order() {
        let (kept, left_out) = capped_errors(vec![(5, false, 1), (2, false, 2), (5, false, 3)]);
        assert_eq!(kept, [(2, false, 2), (5, false, 1), (5, false, 3)]);
        assert_eq!(left_out, 0);
    }

    // GRAMMAR.md §7: the message for a bug in ChartScript is reported past the 100 too.
    #[test]
    fn keeps_an_internal_error_past_the_100() {
        let mut errors: Vec<Error> = (0..120_u32).map(|start| (start, false, 0)).collect();
        errors.push((110, true, 1));
        let (kept, left_out) = capped_errors(errors);
        assert_eq!(kept.len(), MAX_ERRORS + 1);
        assert_eq!(kept.last(), Some(&(110, true, 1)));
        assert_eq!(left_out, 20);
    }

    #[test]
    fn keeps_exactly_100() {
        let errors: Vec<Error> = (0..100_u32).map(|start| (start, false, 0)).collect();
        assert_eq!(capped_errors(errors).1, 0);
    }
}
