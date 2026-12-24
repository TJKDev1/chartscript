//! Counts the lexer's and the parser's work in the crate's own unit tests, which check that it grows about
//! in step with the script (ADR 0001, "Hostile input"). Anywhere else nothing is counted.
//!
//! A loop in a grammar rule needs no count of its own if each round looks at a token or opens a node,
//! because `Progress::look` in `parser/limits.rs` counts both. Count any other loop whose rounds a script
//! can add to, such as one over bytes, tokens, events or errors:
//!
//! - A `while`, `loop` or `for`: `count_steps(1)` as its first line.
//! - An iterator over a slice, a sort, or a search of text: `count_steps` with the length.
//! - A run of bytes: `run_length` or `run_end`, which count for the place that calls them.
//!
//! The test can't see a loop without a count. It reports the line of the `count_steps` that grew too
//! fast, and for a look the line in the rule that looks. A new function that many places share gets
//! `#[cfg_attr(test, track_caller)]`, so its steps count for its callers.
//!
//! Add a script that repeats what the new loop goes over to `work/parser_cases.rs`.

#[cfg(test)]
mod growth;
#[cfg(test)]
mod parser_cases;
#[cfg(test)]
mod steps;

#[cfg(test)]
pub(crate) use steps::count_steps;

/// Counts `steps` of work at the caller's place.
#[cfg(not(test))]
pub(crate) const fn count_steps(_steps: usize) {}

/// The tree of `source`, and the steps that reading it takes, for the growth test.
#[cfg(test)]
fn tree_and_steps(source: &str) -> (crate::SyntaxTree, steps::Steps) {
    steps::take_steps();
    let tree = crate::parse(source).unwrap();
    (tree, steps::take_steps())
}
