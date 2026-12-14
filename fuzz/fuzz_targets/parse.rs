//! The parser never panics on any input, reports no bug in itself, and is deterministic. Its tree
//! prints back to exactly the source, every node's text is its tokens' texts joined, and a node's
//! children and own tokens follow each other inside it with no gap or overlap (ADR 0011,
//! ADR 0015).
#![no_main]

use chartscript_syntax::{Element, Span, SyntaxErrorKind, SyntaxTree, parse};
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
    assert_eq!(
        tree.to_string(),
        source,
        "the tree prints back to the source"
    );
    assert_eq!(
        parse(source).expect("the same size as before"),
        tree,
        "parsing is deterministic"
    );
    check_structure(&tree);
});

/// Checks every node's text against its tokens, and its children and own tokens against its span.
/// Without recursion, as the tree may be deep.
fn check_structure(tree: &SyntaxTree) {
    let length = u32::try_from(tree.source().len()).expect("parse took the source");
    assert_eq!(
        tree.root().span(),
        Span::new(0, length),
        "the root covers the source"
    );
    let mut open = vec![tree.root()];
    while let Some(node) = open.pop() {
        let span = node.span();
        let mut token_end = span.start;
        let mut joined = String::new();
        for token in node.tokens() {
            let token_span = token.span();
            assert!(
                token_span.start == token_end && token_span.start <= token_span.end,
                "{token:?} follows the token before it in {node:?}"
            );
            token_end = token_span.end;
            joined.push_str(token.text());
        }
        assert_eq!(token_end, span.end, "{node:?} ends at its last token");
        assert_eq!(joined, node.text(), "{node:?} is its tokens");
        let mut element_end = span.start;
        for element in node.elements() {
            let element_span = match element {
                Element::Node(child) => {
                    open.push(child);
                    child.span()
                }
                Element::Token(token) => token.span(),
                _ => panic!("an element the target doesn't know"),
            };
            assert_eq!(
                element_span.start, element_end,
                "{element:?} follows the one before it in {node:?}"
            );
            element_end = element_span.end;
        }
        assert_eq!(element_end, span.end, "{node:?} ends at its last element");
    }
}
