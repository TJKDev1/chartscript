//! The first errors or warnings in source order, with the rest counted (GRAMMAR.md §7, "How many
//! errors").

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use chartscript_syntax::Span;

use crate::work::count_steps;

/// An error or a warning, which points at the source.
pub(crate) trait Reported {
    /// The most a script reports.
    const MOST: usize;

    /// The source it points at.
    fn span(&self) -> Span;
}

/// The first [`MOST`](Reported::MOST) errors or warnings a pass finds, in source order, and how
/// many more it found.
///
/// A script can have one on every line, so those past the first are counted, never stored. The
/// passes find them mostly in source order, so one rarely starts before every one kept.
#[derive(Clone, Debug)]
pub(crate) struct KeptFirst<T> {
    /// At most `MOST`, in the order found.
    kept: Vec<T>,
    more: usize,
}

impl<T> Default for KeptFirst<T> {
    fn default() -> Self {
        Self {
            kept: Vec::new(),
            more: 0,
        }
    }
}

/// Proof that an error is among those kept so far, which [`KeptFirst::push_with`] gives to what
/// makes the error.
///
/// Naming a type, or copying a name from the script into an error, takes one. Either may be as long
/// as the script, and a script can hold an error on every line, so doing it for an error that's
/// only counted would take time that grows with the square of the script. Nothing else can make a
/// `Kept`, so such code doesn't compile.
#[derive(Debug)]
pub(crate) struct Kept(());

impl Kept {
    /// One for the tests of what an error needs.
    #[cfg(test)]
    pub(crate) const fn in_a_test() -> Self {
        Self(())
    }

    /// Copies `text` from the script for an error.
    #[expect(
        clippy::unused_self,
        reason = "having a `Kept` is what allows the copy, whatever it holds"
    )]
    pub(crate) fn copy(&self, text: &str) -> ScriptText {
        count_steps(text.len());
        ScriptText(String::from(text))
    }
}

/// Text from the script that an error's message quotes: a name, or a function's parameters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptText(String);

impl ScriptText {
    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ScriptText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<T: Reported> KeptFirst<T> {
    /// Keeps `found` if it's among the first `MOST` in source order so far, in place of the kept
    /// one that starts last, and counts it or the one it replaces.
    pub(crate) fn push(&mut self, found: T) {
        self.push_with(found.span(), |_| found);
    }

    /// Keeps the one at `span` that `make` gives, as [`push`](Self::push) does, or counts it without
    /// making it.
    pub(crate) fn push_with(&mut self, span: Span, make: impl FnOnce(&Kept) -> T) {
        let full = self.kept.len() >= T::MOST;
        let last = self.latest().filter(|_| full);
        if full {
            self.more = self.more.saturating_add(1);
        }
        if let Some((latest, start)) = last {
            if span.start >= start {
                return;
            }
            // The new one doesn't go in its slot: `kept` stays in the order found, which
            // `into_sorted` keeps for those that start together.
            self.kept.remove(latest);
        }
        self.kept.push(make(&Kept(())));
    }

    /// Those kept, in source order, and how many more were found.
    pub(crate) fn into_sorted(mut self) -> (Vec<T>, usize) {
        self.kept.sort_by_key(|found| found.span().start);
        (self.kept, self.more)
    }

    /// The place of the kept one that starts last, the later one of two that start together, and
    /// where it starts.
    fn latest(&self) -> Option<(usize, u32)> {
        self.kept
            .iter()
            .map(|found| found.span().start)
            .enumerate()
            .max_by_key(|(_, start)| *start)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use chartscript_syntax::Span;

    use super::{KeptFirst, Reported};

    /// A thing found at a place, with a number to tell it from others there.
    #[derive(Debug, PartialEq, Eq)]
    struct Found(u32, u32);

    impl Reported for Found {
        const MOST: usize = 2;

        fn span(&self) -> Span {
            Span::new(self.0, self.0)
        }
    }

    // GRAMMAR.md §7, "How many errors": the first in source order are kept and the rest counted,
    // and one that's only counted is never made.
    #[test]
    fn only_the_ones_kept_are_made() {
        let mut errors = KeptFirst::<Found>::default();
        let mut made = Vec::new();
        for (start, number) in [(5, 1), (3, 2), (5, 3), (4, 4), (3, 5), (4, 6), (1, 7)] {
            errors.push_with(Span::new(start, start), |_| {
                made.push(number);
                Found(start, number)
            });
        }
        assert_eq!(made, [1, 2, 4, 5, 7], "each that was among the first two");
        assert_eq!(
            errors.into_sorted(),
            (Vec::from([Found(1, 7), Found(3, 2)]), 5)
        );
    }

    // Of two that start together, the one found first comes first, and stays when there's room for
    // one.
    #[test]
    fn ties_keep_the_order_found() {
        let mut errors = KeptFirst::<Found>::default();
        for found in [Found(9, 1), Found(3, 2), Found(3, 3), Found(3, 4)] {
            errors.push(found);
        }
        assert_eq!(
            errors.into_sorted(),
            (Vec::from([Found(3, 2), Found(3, 3)]), 2)
        );
    }
}
