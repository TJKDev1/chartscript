//! The first errors or warnings in source order, with the rest counted (GRAMMAR.md §7, "How many
//! errors").

use alloc::vec::Vec;

use chartscript_syntax::Span;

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

impl<T: Reported> KeptFirst<T> {
    /// Keeps `found` if it's among the first `MOST` in source order so far, in place of the kept
    /// one that starts last, and counts it or the one it replaces.
    pub(crate) fn push(&mut self, found: T) {
        if self.kept.len() < T::MOST {
            self.kept.push(found);
            return;
        }
        self.more = self.more.saturating_add(1);
        if let Some(latest) = self.latest()
            && let Some(kept) = self.kept.get(latest)
            && found.span().start < kept.span().start
        {
            // Not put in its slot: `kept` stays in the order found, which `into_sorted` keeps for
            // those that start together.
            self.kept.remove(latest);
            self.kept.push(found);
        }
    }

    /// Counts one that [`keeps`](Self::keeps) said no to, so it's never made.
    pub(crate) const fn count(&mut self) {
        self.more = self.more.saturating_add(1);
    }

    /// Whether one at `span` would be kept, for an error whose message takes work to make.
    pub(crate) fn keeps(&self, span: Span) -> bool {
        self.kept.len() < T::MOST
            || self
                .latest()
                .and_then(|latest| self.kept.get(latest))
                .is_some_and(|kept| span.start < kept.span().start)
    }

    /// Those kept, in source order, and how many more were found.
    pub(crate) fn into_sorted(mut self) -> (Vec<T>, usize) {
        self.kept.sort_by_key(|found| found.span().start);
        (self.kept, self.more)
    }

    /// The place of the kept one that starts last, the later one of two that start together.
    fn latest(&self) -> Option<usize> {
        self.kept
            .iter()
            .enumerate()
            .max_by_key(|(_, found)| found.span().start)
            .map(|(index, _)| index)
    }
}
