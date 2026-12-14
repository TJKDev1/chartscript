//! The checker never panics on any tree the parser gives, broken or not, and gives the same result
//! every time (ADR 0011). It covers what `chartscript-check` does today: names and scopes.
#![no_main]

use chartscript_check::resolve_names;
use chartscript_syntax::{MAX_ERRORS, parse};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|source: &str| {
    let Ok(tree) = parse(source) else {
        return;
    };
    let names = resolve_names(&tree);
    let errors = names.errors();
    assert!(errors.len() <= MAX_ERRORS, "at most {MAX_ERRORS} errors");
    assert!(
        errors.is_sorted_by_key(|error| error.span.start),
        "errors in source order"
    );
    for error in errors {
        let end = usize::try_from(error.span.end).expect("a span fits in usize");
        assert!(end <= source.len(), "the error is within the source");
        assert!(!error.message(source).to_string().is_empty(), "a message");
    }
    assert_eq!(resolve_names(&tree), names, "the same result twice");
});
