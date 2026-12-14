//! The parser never panics on any input, reports no bug in itself, and its tree prints back to
//! exactly the source; parsing that text again gives the same tree (ADR 0011, ADR 0015).
#![no_main]

use chartscript_syntax::{SyntaxErrorKind, parse};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|source: &str| {
    // A script over the size limit isn't read at all, which is an error, not a tree.
    let Ok(tree) = parse(source) else {
        return;
    };
    assert!(
        tree.errors()
            .iter()
            .all(|error| error.kind != SyntaxErrorKind::Internal),
        "a bug in the parser"
    );
    let printed = tree.to_string();
    assert_eq!(printed, source, "the tree prints back to the source");
    let again = parse(&printed).expect("the same size as before");
    assert_eq!(again, tree, "the printed tree parses to the same tree");
});
