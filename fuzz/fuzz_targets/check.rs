//! The checker never panics on any tree the parser gives, broken or not, and gives the same result
//! every time (ADR 0011). It covers what `chartscript-check` does today: names and scopes, types
//! and calls, history and `na`, where statements and calls go, then constants.
#![no_main]

use chartscript_check::{
    CheckError, check_constants, check_history, check_placement, check_types, resolve_names,
};
use chartscript_syntax::{MAX_ERRORS, parse};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|source: &str| {
    let Ok(tree) = parse(source) else {
        return;
    };
    let names = resolve_names(&tree);
    check_errors(source, names.errors(), names.more_errors());
    assert_eq!(resolve_names(&tree), names, "the same names twice");
    let types = check_types(&tree, &names);
    check_errors(source, types.errors(), types.more_errors());
    let again = check_types(&tree, &names);
    assert_eq!(again.errors(), types.errors(), "the same type errors twice");
    assert_eq!(
        again.more_errors(),
        types.more_errors(),
        "the same count twice"
    );
    let history = check_history(&tree, &names, &types);
    check_errors(source, history.errors(), history.more_errors());
    assert_eq!(
        check_history(&tree, &names, &types),
        history,
        "the same history twice"
    );
    let placement = check_placement(&tree, &names, &history);
    check_errors(source, placement.errors(), placement.more_errors());
    assert!(
        placement
            .stateful_calls()
            .is_sorted_by_key(|call| call.node),
        "stateful calls in node order"
    );
    assert_eq!(
        check_placement(&tree, &names, &history),
        placement,
        "the same placement twice"
    );
    let constants = check_constants(&tree, &names, &types, &history, &placement);
    check_errors(source, constants.errors(), constants.more_errors());
    assert!(
        constants.values().is_sorted_by_key(|value| value.node),
        "constants in node order"
    );
    assert_eq!(
        check_constants(&tree, &names, &types, &history, &placement),
        constants,
        "the same constants twice"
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
