//! The checker never panics on any tree the parser gives, broken or not, and gives the same result
//! every time (ADR 0011). It runs `check`, the driver, which covers what `chartscript-check` does
//! today: names and scopes, types and calls, history and `na`, where statements and calls go, and
//! constants. It also checks the merged list of errors and the list of warnings (GRAMMAR.md §7).
#![no_main]

use chartscript_check::{CheckError, CheckWarning, MAX_WARNINGS, ScriptError, check};
use chartscript_syntax::{MAX_ERRORS, Span, SyntaxErrorKind, parse};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|source: &str| {
    let Ok(tree) = parse(source) else {
        return;
    };
    let checked = check(&tree);
    let names = checked.names();
    check_errors(source, names.errors(), names.more_errors());
    let types = checked.types();
    check_errors(source, types.errors(), types.more_errors());
    let history = checked.history();
    check_errors(source, history.errors(), history.more_errors());
    let placement = checked.placement();
    check_errors(source, placement.errors(), placement.more_errors());
    assert!(
        placement
            .stateful_calls()
            .is_sorted_by_key(|call| call.node),
        "stateful calls in node order"
    );
    let constants = checked.constants();
    check_errors(source, constants.errors(), constants.more_errors());
    assert!(
        constants.values().is_sorted_by_key(|value| value.node),
        "constants in node order"
    );
    check_script_errors(source, checked.errors(), checked.more_errors());
    check_warnings(source, checked.warnings(), checked.more_warnings());

    let again = check(&tree);
    assert_eq!(again.names(), names, "the same names twice");
    assert_eq!(
        again.types().errors(),
        types.errors(),
        "the same type errors"
    );
    assert_eq!(again.history(), history, "the same history twice");
    assert_eq!(again.placement(), placement, "the same placement twice");
    assert_eq!(again.constants(), constants, "the same constants twice");
    assert_eq!(again.errors(), checked.errors(), "the same errors twice");
    assert_eq!(
        again.more_errors(),
        checked.more_errors(),
        "the same count twice"
    );
    assert_eq!(
        again.warnings(),
        checked.warnings(),
        "the same warnings twice"
    );
    assert_eq!(
        again.more_warnings(),
        checked.more_warnings(),
        "the same count of warnings twice"
    );
});

/// Checks the errors of one pass. Each points at a name, a keyword or a value, never at nothing.
fn check_errors(source: &str, errors: &[CheckError], more_errors: usize) {
    assert!(errors.len() <= MAX_ERRORS, "at most {MAX_ERRORS} errors");
    assert!(
        errors.iter().all(|error| !error.span.is_empty()),
        "every error points at text"
    );
    let shown = errors
        .iter()
        .map(|error| (error.span, error.message(source).to_string()));
    check_list(source, shown.collect(), more_errors, MAX_ERRORS);
}

/// Checks the script's merged errors: only internal errors come past the first `MAX_ERRORS`. A
/// syntax error's span may be empty, because it can point at the end of the script.
fn check_script_errors(source: &str, errors: &[ScriptError], more_errors: usize) {
    let (first, past) = errors.split_at(errors.len().min(MAX_ERRORS));
    assert!(
        past.iter().all(|error| matches!(
            error,
            ScriptError::Syntax(syntax) if syntax.kind == SyntaxErrorKind::Internal
        )),
        "only internal errors past the first {MAX_ERRORS}"
    );
    for (part, left_out) in [(first, more_errors), (past, 0)] {
        let shown = part
            .iter()
            .map(|error| (error.span(), error.message(source).to_string()));
        check_list(source, shown.collect(), left_out, MAX_ERRORS);
    }
}

/// Checks the warnings. Each points at a name, never at nothing.
fn check_warnings(source: &str, warnings: &[CheckWarning], more_warnings: usize) {
    assert!(
        warnings.len() <= MAX_WARNINGS,
        "at most {MAX_WARNINGS} warnings"
    );
    assert!(
        warnings.iter().all(|warning| !warning.span.is_empty()),
        "every warning points at text"
    );
    let shown = warnings
        .iter()
        .map(|warning| (warning.span, warning.message(source).to_string()));
    check_list(source, shown.collect(), more_warnings, MAX_WARNINGS);
}

/// Checks a list of errors or warnings, each its span and its message: in source order, each in the source and
/// with a message, and some left out only past the first `most`.
fn check_list(source: &str, found: Vec<(Span, String)>, left_out: usize, most: usize) {
    assert!(
        left_out == 0 || found.len() == most,
        "some are left out only past the first {most}"
    );
    assert!(
        found.is_sorted_by_key(|(span, _)| span.start),
        "in source order"
    );
    for (span, message) in found {
        let start = usize::try_from(span.start).expect("a span fits in usize");
        let end = usize::try_from(span.end).expect("a span fits in usize");
        assert!(
            source.get(start..end).is_some(),
            "{message:?} is in the source"
        );
        assert!(!message.is_empty(), "{span:?} has a message");
    }
}
