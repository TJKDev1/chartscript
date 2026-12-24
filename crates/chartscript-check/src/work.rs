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
//! The steps are counted for each place in the code. A function that many places share, such as
//! [`walk`](crate::walk::walk), has `#[cfg_attr(test, track_caller)]`, so its steps count for the
//! place that calls it.

#[cfg(test)]
mod growth;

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

/// The count, which only the tests have.
#[cfg(test)]
mod steps {
    use alloc::collections::BTreeMap;
    use core::cell::RefCell;
    use core::panic::Location;

    /// The steps at each place, by its line and file.
    pub(super) type Steps = BTreeMap<(u32, &'static str), u64>;

    std::thread_local! {
        /// The steps counted on this thread. Each test has a thread of its own.
        static STEPS: RefCell<Steps> = const { RefCell::new(BTreeMap::new()) };
    }

    /// Counts `steps` of work at the caller's place.
    #[track_caller]
    pub(crate) fn count_steps(steps: usize) {
        count_at(Location::caller(), steps);
    }

    /// Counts `steps` of work at `place`.
    pub(super) fn count_at(place: &'static Location<'static>, steps: usize) {
        let more = u64::try_from(steps).unwrap();
        STEPS.with_borrow_mut(|counted| {
            let known = counted.entry((place.line(), place.file())).or_default();
            *known = known.strict_add(more);
        });
    }

    /// The steps counted since the last call.
    pub(super) fn take_steps() -> Steps {
        STEPS.take()
    }
}
