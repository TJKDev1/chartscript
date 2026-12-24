//! Counts the lexer's and the parser's work in the crate's own unit tests, which check that it grows about
//! in step with the script (ADR 0001, "Hostile input"). Anywhere else nothing is counted.
//!
//! What counts is each token and byte the lexer reads, each time the parser looks at a token, and each
//! event the builder turns into the tree. `chartscript-check/src/work.rs` says what to count in a new
//! loop.
//!
//! The steps are counted for each place in the code. A function that many places share, such as
//! [`run_length`](crate::bytes::run_length), has `#[cfg_attr(test, track_caller)]`, so its steps count
//! for the place that calls it.

#[cfg(test)]
mod growth;
#[cfg(test)]
mod hard_to_read;
#[cfg(test)]
mod steps;

#[cfg(test)]
pub(crate) use steps::count_steps;

/// Counts `steps` of work at the caller's place.
#[cfg(not(test))]
pub(crate) const fn count_steps(_steps: usize) {}

/// The tree of `source`, and the steps that reading it takes, for the growth test.
#[cfg(test)]
fn measured(source: &str) -> (crate::SyntaxTree, steps::Steps) {
    steps::take_steps();
    let tree = crate::parse(source).unwrap();
    (tree, steps::take_steps())
}
