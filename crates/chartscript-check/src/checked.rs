//! The checker's driver: every pass in order, and one list of the script's errors, syntax and
//! check errors together, as GRAMMAR.md §7, "How many errors", limits them.

use alloc::vec::Vec;
use core::fmt;

use chartscript_syntax::{MAX_ERRORS, NodeId, Span, SyntaxError, SyntaxErrorKind, SyntaxTree};

use crate::warnings::find_warnings;
use crate::{
    CheckError, CheckWarning, Constants, History, Names, Placement, Resolution, Types,
    check_constants, check_history, check_placement, check_types, resolve_names,
};

/// Checks `tree`: resolves its names, then checks its types, its reads of history, where its
/// statements and calls go, and its constants, and merges the errors of all of them with the
/// syntax errors.
///
/// Every pass runs, whatever the passes before it found. Each skips the statements that hold a
/// syntax error and gives nothing more for a name or a value an earlier pass couldn't make sense
/// of, so a mistake gives one error (GRAMMAR.md §7).
#[must_use]
pub fn check(tree: &SyntaxTree) -> Checked<'_> {
    let names = resolve_names(tree);
    let types = check_types(tree, &names);
    let history = check_history(tree, &names, &types);
    let placement = check_placement(tree, &names, &history);
    let constants = check_constants(tree, &names, &types, &history, &placement);
    let passes = [
        (names.errors(), names.more_errors()),
        (types.errors(), types.more_errors()),
        (history.errors(), history.more_errors()),
        (placement.errors(), placement.more_errors()),
        (constants.errors(), constants.more_errors()),
    ];
    let (errors, more_errors) = merged_errors(tree, passes);
    let (warnings, more_warnings) = if is_too_new(tree) {
        (Vec::new(), 0)
    } else {
        find_warnings(tree, &names, &types)
    };
    Checked {
        tree,
        names,
        types,
        history,
        placement,
        constants,
        errors,
        more_errors,
        warnings,
        more_warnings,
    }
}

/// What [`check`] found in a script: its tree, each pass's result, and the script's errors and
/// warnings.
///
/// Only a `Checked` without errors may be compiled. With errors, the passes left out what they
/// skipped or couldn't work out, so [`has_errors`](Self::has_errors) comes first.
///
/// The results are kept by the [`NodeId`]s of [`tree`](Self::tree) and mean nothing for another
/// tree.
#[derive(Clone, Debug)]
pub struct Checked<'t> {
    tree: &'t SyntaxTree,
    names: Names,
    types: Types,
    history: History,
    placement: Placement,
    constants: Constants,
    /// In source order, at most `MAX_ERRORS` but for internal errors.
    errors: Vec<ScriptError>,
    /// How many errors past `MAX_ERRORS` were left out.
    more_errors: usize,
    /// In source order, at most `MAX_WARNINGS`.
    warnings: Vec<CheckWarning>,
    /// How many warnings past `MAX_WARNINGS` were left out.
    more_warnings: usize,
}

impl<'t> Checked<'t> {
    /// The tree that was checked.
    #[must_use]
    pub const fn tree(&self) -> &'t SyntaxTree {
        self.tree
    }

    /// Whether the script has an error, so it can't be compiled.
    #[must_use]
    pub const fn has_errors(&self) -> bool {
        !self.errors.is_empty()
    }

    /// What the `NameExpr` node `name` means: the constant where the place it's in expects one
    /// (ADR 0004), and otherwise what the name resolves to. `None` if it's in a skipped statement
    /// or isn't a `NameExpr`.
    ///
    /// After `let line = hl2`, the `line` of `kind: line` is the built-in plot kind here, and the
    /// script's `line` in [`Names::resolution`].
    #[must_use]
    pub fn meaning(&self, name: NodeId) -> Option<Resolution> {
        self.types
            .constant(name)
            .map(Resolution::Builtin)
            .or_else(|| self.names.resolution(name))
    }

    /// The script's names: its declarations, and what each name resolves to.
    /// [`meaning`](Self::meaning) gives what a name means.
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

    /// The script's warnings, apart from its errors, in source order: the first
    /// [`MAX_WARNINGS`](crate::MAX_WARNINGS).
    /// A script with warnings still compiles.
    #[must_use]
    pub fn warnings(&self) -> &[CheckWarning] {
        &self.warnings
    }

    /// How many warnings past the first [`MAX_WARNINGS`](crate::MAX_WARNINGS) were left out: the
    /// 3 of `and 3 more warnings` (GRAMMAR.md §7).
    #[must_use]
    pub const fn more_warnings(&self) -> usize {
        self.more_warnings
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

    /// Whether this is a bug in ChartScript, which is reported past the first [`MAX_ERRORS`] too.
    const fn is_internal(&self) -> bool {
        match self {
            Self::Syntax(error) => matches!(error.kind, SyntaxErrorKind::Internal),
            Self::Check(_) => false,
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

/// Merges the syntax errors with those of each pass, and caps the result with [`capped`]. Also
/// returns how many errors were left out, by the cap here or by the lists themselves.
///
/// Each list is already cut to its own first [`MAX_ERRORS`]. What it left out starts after
/// everything it kept, or together with its last, so it could never be among the first
/// [`MAX_ERRORS`] of the merged list.
fn merged_errors(
    tree: &SyntaxTree,
    passes: [(&[CheckError], usize); 5],
) -> (Vec<ScriptError>, usize) {
    let mut all: Vec<ScriptError> = tree
        .errors()
        .iter()
        .cloned()
        .map(ScriptError::Syntax)
        .collect();
    // What the passes find in a script for a newer version may be right there (LANGUAGE.md §2).
    if is_too_new(tree) {
        return capped(all);
    }
    let mut more = tree.more_errors();
    for (errors, more_errors) in passes {
        all.extend(errors.iter().cloned().map(ScriptError::Check));
        more = more.saturating_add(more_errors);
    }
    let (kept, left_out) = capped(all);
    (kept, more.saturating_add(left_out))
}

/// Whether the script is written for a newer language version than this compiler's.
fn is_too_new(tree: &SyntaxTree) -> bool {
    tree.errors().iter().any(|error| error.kind.is_too_new())
}

/// The first [`MAX_ERRORS`] of `errors` in the order of their spans' starts, then the internal
/// ones past them, and how many were left out. Errors that start together keep their order.
fn capped(mut errors: Vec<ScriptError>) -> (Vec<ScriptError>, usize) {
    errors.sort_by_key(|error| error.span().start);
    let past = errors.split_off(MAX_ERRORS.min(errors.len()));
    let mut left_out = 0_usize;
    for error in past {
        if error.is_internal() {
            errors.push(error);
        } else {
            left_out = left_out.saturating_add(1);
        }
    }
    (errors, left_out)
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use chartscript_syntax::{MAX_ERRORS, Span, SyntaxError, SyntaxErrorKind, parse};

    use super::{ScriptError, capped};

    /// A syntax error of `kind` at `start`. Only the parser can make one, so this changes the one
    /// for a missing version line. No script gives an internal error, so the test needs this.
    fn error_at(start: u32, kind: SyntaxErrorKind) -> ScriptError {
        let mut error: SyntaxError = parse("x").unwrap().errors()[0].clone();
        error.span = Span::new(start, start.saturating_add(1));
        error.kind = kind;
        ScriptError::Syntax(error)
    }

    // GRAMMAR.md §7, "How many errors": the message for a bug in ChartScript is reported past the
    // 100 too.
    #[test]
    fn keeps_an_internal_error_past_the_100() {
        let ordinary = |start| error_at(start, SyntaxErrorKind::BadColor);
        let internal = error_at(110, SyntaxErrorKind::Internal);
        let mut errors: Vec<ScriptError> = (0..120).rev().map(ordinary).collect();
        errors.push(internal.clone());
        let (kept, left_out) = capped(errors);
        let first: Vec<ScriptError> = (0..100).map(ordinary).collect();
        assert_eq!(kept[..MAX_ERRORS], first, "the first 100 in source order");
        assert_eq!(kept[MAX_ERRORS..], [internal], "then the internal error");
        assert_eq!(left_out, 20, "the others past the 100");
    }
}
