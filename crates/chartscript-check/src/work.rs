//! Counts the checker's work in the crate's own unit tests, which check that it grows about in
//! step with the script (ADR 0001, "Hostile input"). Anywhere else nothing is counted.
//!
//! Count every loop whose rounds a script can add to: over the parts of a type, the parameters of
//! a function, the declarations of a scope or the suffixes of an expression. The test can't see a
//! loop without a count. Leave the count out only where the loop goes over items the same function
//! has just counted, or calls something that counts in every round, such as `TypeTable::find`.
//!
//! - An iterator: `.counted()`, before any `filter` or `find`, so the items those pass over count.
//! - A `while` or `loop`: `count_steps(1)` as its first line.
//! - A copy of text or of a list, a sort, or reading a number: `count_steps` with its length.
//! - A lookup in a map or a sorted list: `count_steps(1)`.
//!
//! Add a script that reaches the loop to `chartscript-syntax/src/work/growth/checker_cases.rs`, which
//! both crates run.
//!
//! The steps are counted for each place in the code. A function that many places share, such as
//! [`walk`](crate::walk::walk), has `#[cfg_attr(test, track_caller)]`, so its steps count for the
//! place that calls it.

#[cfg(test)]
mod passes;

// `chartscript-syntax` has the same tests of its own work, so the two share the scripts and the count.
#[cfg(test)]
#[path = "../../chartscript-syntax/src/work/growth.rs"]
mod growth;
#[cfg(test)]
#[path = "../../chartscript-syntax/src/work/steps.rs"]
mod steps;

#[cfg(test)]
pub(crate) use steps::count_steps;

/// Counts `steps` of work at the caller's place.
#[cfg(not(test))]
pub(crate) const fn count_steps(_steps: usize) {}

/// An iterator whose items each count as a step of work at the caller's place, once they're
/// reached.
pub(crate) trait Counted: Iterator + Sized {
    #[cfg(not(test))]
    fn counted(self) -> Self {
        self
    }

    #[cfg(test)]
    #[track_caller]
    fn counted(self) -> impl Iterator<Item = Self::Item> {
        let place = core::panic::Location::caller();
        self.inspect(move |_| steps::count_at(place, 1))
    }
}

impl<I: Iterator> Counted for I {}

/// The tree of `source`, and the steps that checking it takes, for the growth test.
#[cfg(test)]
fn tree_and_steps(source: &str) -> (chartscript_syntax::SyntaxTree, steps::Steps) {
    let tree = chartscript_syntax::parse(source).unwrap();
    steps::take_steps();
    let _checked = crate::check(&tree);
    (tree, steps::take_steps())
}
