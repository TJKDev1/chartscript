//! Counts the checker's work in the crate's own unit tests, which check that it grows about in
//! step with the script (ADR 0001, "Hostile input"). Anywhere else nothing is counted and
//! [`count`] does nothing.
//!
//! Every loop that may take more than a fixed number of rounds for one node of the tree counts
//! them: over the parts of a type, the parameters of a function, the declarations of a scope or
//! the suffixes of an expression. Copying text counts its bytes. A loop added without a count
//! escapes the test, so count it.

#[cfg(test)]
mod growth;

/// Counts `steps` of work.
#[cfg(not(test))]
pub(crate) const fn count(_steps: usize) {}

#[cfg(test)]
pub(crate) use growth::count;

/// An iterator whose items each count as a step of work once they're reached.
pub(crate) trait Counted: Iterator + Sized {
    fn counted(self) -> impl Iterator<Item = Self::Item> {
        self.inspect(|_| count(1))
    }
}

impl<I: Iterator> Counted for I {}
