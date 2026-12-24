//! The count of work that the unit tests have, in steps for each place in the code. This crate and
//! `chartscript-check` share the file.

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
