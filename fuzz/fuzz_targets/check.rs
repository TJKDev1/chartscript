//! The checker never panics on any tree the parser gives, broken or not, and gives the same result
//! every time (ADR 0011). It runs `check`, the driver, which covers what `chartscript-check` does
//! today: names and scopes, types and calls, history and `na`, where statements and calls go, then
//! constants, and the one list of errors they and the parser give (GRAMMAR.md §7).
#![no_main]

use chartscript_check::{CheckError, ScriptError, check};
use chartscript_syntax::{MAX_ERRORS, SyntaxErrorKind, parse};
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
});

/// At most `MAX_ERRORS` errors, some left out only past them, in source order, each pointing at
/// text in the source and with a message.
fn check_errors(source: &str, errors: &[CheckError], more_errors: usize) {
    assert!(errors.len() <= MAX_ERRORS, "at most {MAX_ERRORS} errors");
    assert!(
        more_errors == 0 || errors.len() == MAX_ERRORS,
        "errors are left out only past the first {MAX_ERRORS}"
    );
    assert!(
        errors.is_sorted_by_key(|error| error.span.start),
        "errors in source order"
    );
    for error in errors {
        // Every error points at a name, a keyword or a value, never at nothing.
        let start = usize::try_from(error.span.start).expect("a span fits in usize");
        let end = usize::try_from(error.span.end).expect("a span fits in usize");
        assert!(
            source.get(start..end).is_some_and(|text| !text.is_empty()),
            "{error:?} points at text in the source"
        );
        assert!(!error.message(source).to_string().is_empty(), "a message");
    }
}

/// The script's errors: the first `MAX_ERRORS` in source order, some left out only past them, then
/// only internal errors, each with a message.
fn check_script_errors(source: &str, errors: &[ScriptError], more_errors: usize) {
    let (first, past) = errors.split_at(errors.len().min(MAX_ERRORS));
    assert!(
        past.iter().all(|error| matches!(
            error,
            ScriptError::Syntax(syntax) if syntax.kind == SyntaxErrorKind::Internal
        )),
        "only internal errors past the first {MAX_ERRORS}"
    );
    assert!(
        more_errors == 0 || first.len() == MAX_ERRORS,
        "errors are left out only past the first {MAX_ERRORS}"
    );
    assert!(
        first.is_sorted_by_key(|error| error.span().start),
        "errors in source order"
    );
    for error in errors {
        let start = usize::try_from(error.span().start).expect("a span fits in usize");
        let end = usize::try_from(error.span().end).expect("a span fits in usize");
        assert!(
            source.get(start..end).is_some(),
            "{error:?} is in the source"
        );
        assert!(!error.message(source).to_string().is_empty(), "a message");
    }
}
