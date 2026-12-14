//! The whole tree of representative scripts, compared with a dump checked in beside each one
//! (ADR 0015, "The tree"): every token where it goes, comments and spaces included, every node,
//! and the errors.
//!
//! - `indicator.chartscript` has every kind of statement and top-level item, with comments in
//!   each place a comment goes.
//! - `library.chartscript` is a library with `use` and exported functions.
//! - `broken.chartscript` has an error in each statement, so its dump shows how the parser
//!   recovers (GRAMMAR.md §7, "Recovery").
//!
//! A change to the tree shows here as a diff of the dump. To accept one, write the new dump to the
//! `.dump` file and review it like code.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, even here.
#[cfg(test)]
mod tests {
    use chartscript_syntax::parse;

    /// Checks that `source` parses to the tree `dump` shows.
    fn check(name: &str, source: &str, dump: &str) {
        let tree = parse(source).expect("the scripts are small");
        assert_eq!(tree.dump().to_string(), dump, "the tree of {name}");
        assert_eq!(tree.to_string(), source, "{name} prints back");
    }

    // GRAMMAR.md §3 and §4, ADR 0015: an indicator with every kind of statement and comment.
    #[test]
    fn an_indicator() {
        check(
            "indicator.chartscript",
            include_str!("golden/indicator.chartscript"),
            include_str!("golden/indicator.dump"),
        );
    }

    // GRAMMAR.md §3: a library.
    #[test]
    fn a_library() {
        check(
            "library.chartscript",
            include_str!("golden/library.chartscript"),
            include_str!("golden/library.dump"),
        );
    }

    // GRAMMAR.md §7, "Recovery": a script with an error in each statement.
    #[test]
    fn a_broken_script() {
        check(
            "broken.chartscript",
            include_str!("golden/broken.chartscript"),
            include_str!("golden/broken.dump"),
        );
    }
}
