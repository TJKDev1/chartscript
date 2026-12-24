//! The two counters that keep the parser finite: nesting depth, a rule of the language, and
//! progress, a guard against the parser's own bugs (GRAMMAR.md §7, ADR 0015, "Limits").

use crate::MAX_NESTING;
use crate::errors::{Nesting, SyntaxError, SyntaxErrorKind};
use crate::span::Span;
use crate::work::count_steps;

/// Counts a script's levels of nesting in the language's terms: brackets, `if`, operator chains,
/// and `-` and `not` (GRAMMAR.md §7, "Limits"). [`Parser::nested`](super::Parser::nested) calls
/// [`enter`](Self::enter) as each such level starts and [`leave`](Self::leave) as it ends, and
/// never for a tree node alone, so adding a wrapper node to the tree never changes which scripts
/// compile.
///
/// A chain of operators or a comparison wraps its first operand, which the parser has read by the
/// time it sees the operator. So the parser reads expressions in regions: [`begin`](Self::begin)
/// starts one at an operand, the depth keeps the deepest level reached in it, and
/// [`wrap`](Self::wrap) counts the chain's level for everything read since, before
/// [`enter`](Self::enter) counts it for the operands still to come.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Depth {
    /// The levels entered and not yet left. The top level of the script is 0.
    level: usize,
    /// The deepest level reached since the innermost region began, counting the levels that
    /// wrap it, and the first token at that level.
    peak: Peak,
}

/// The deepest level reached in a region, and the first token at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Peak {
    level: usize,
    at: Span,
}

impl Default for Peak {
    fn default() -> Self {
        Self {
            level: 0,
            at: Span::new(0, 0),
        }
    }
}

impl Depth {
    /// Enters a level, at the token `at` that starts it. Up to [`MAX_NESTING`] levels are allowed.
    ///
    /// # Errors
    ///
    /// The level would go past [`MAX_NESTING`]. It isn't entered, so the caller doesn't call
    /// [`leave`](Self::leave) for it.
    pub(super) fn enter(&mut self, at: Span, nesting: Nesting) -> Result<(), SyntaxError> {
        if self.level >= MAX_NESTING {
            return Err(SyntaxError {
                span: at,
                kind: SyntaxErrorKind::NestedTooDeep { nesting },
            });
        }
        self.level = self.level.saturating_add(1);
        if self.level > self.peak.level {
            self.peak = Peak {
                level: self.level,
                at,
            };
        }
        Ok(())
    }

    /// Begins a region at the token `at`, and returns the peak of the region around it, for
    /// [`end`](Self::end).
    pub(super) fn begin(&mut self, at: Span) -> Peak {
        core::mem::replace(
            &mut self.peak,
            Peak {
                level: self.level,
                at,
            },
        )
    }

    /// Ends the innermost region, whose peak counts towards the region around it, `outer`. At a
    /// tie the outer region's token comes first, so it stays.
    pub(super) fn end(&mut self, outer: Peak) {
        if self.peak.level <= outer.level {
            self.peak = outer;
        }
    }

    /// Counts a level around everything read since the innermost region began, as a chain of
    /// operators wraps its first operand.
    ///
    /// # Errors
    ///
    /// The region already reaches [`MAX_NESTING`], so the deepest of it would go past. The error
    /// is at the first token at that depth, and nothing changes.
    pub(super) fn wrap(&mut self, nesting: Nesting) -> Result<(), SyntaxError> {
        if self.peak.level >= MAX_NESTING {
            return Err(SyntaxError {
                span: self.peak.at,
                kind: SyntaxErrorKind::NestedTooDeep { nesting },
            });
        }
        self.peak.level = self.peak.level.saturating_add(1);
        Ok(())
    }

    /// Leaves the innermost level.
    pub(super) fn leave(&mut self) {
        self.level = self.level.saturating_sub(1);
    }

    /// The levels entered and not yet left.
    #[cfg(test)]
    pub(super) const fn level(self) -> usize {
        self.level
    }
}

/// Counts how many times the parser looks at a token or opens a node without taking a token.
/// Taking one resets it. A parser that passes [`LIMIT`](Self::LIMIT) looks is stuck in a loop, a
/// bug, so it stops instead of hanging (ADR 0015, "Limits").
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Progress {
    looks: u32,
}

/// What [`Progress::look`] returns once the parser is stuck. The parser returns it up through
/// every rule with `?`, which ends the parse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stuck;

impl Progress {
    /// The most looks between two tokens: 256 levels × 16 looks × 4 for margin. Unwinding after
    /// an error at the depth limit or at the end of the script makes the most, at most 2 per level
    /// today.
    pub(crate) const LIMIT: u32 = 16_384;

    /// Counts a look.
    ///
    /// # Errors
    ///
    /// [`Stuck`] if there have been [`LIMIT`](Self::LIMIT) looks since the last token.
    #[cfg_attr(test, track_caller)]
    pub(crate) fn look(&mut self) -> Result<(), Stuck> {
        count_steps(1);
        if self.looks >= Self::LIMIT {
            return Err(Stuck);
        }
        self.looks = self.looks.saturating_add(1);
        Ok(())
    }

    /// Resets the count, because the parser took a token.
    pub(crate) fn took_token(&mut self) {
        self.looks = 0;
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    use super::{Depth, Peak, Progress, Stuck};
    use crate::MAX_NESTING;
    use crate::errors::{Nesting, SyntaxErrorKind};
    use crate::span::Span;

    // GRAMMAR.md §7, "Limits": a script nests at most 256 levels; the 257th is an error at the
    // token that starts it, with the message for what nests.
    #[test]
    fn depth_allows_256_levels() {
        let mut depth = Depth::default();
        for level in 1..=MAX_NESTING {
            depth
                .enter(Span::new(0, 1), Nesting::Expression)
                .unwrap_or_else(|_| panic!("level {level} is allowed"));
        }
        assert_eq!(depth.level(), 256, "at the limit");
        let error = depth
            .enter(Span::new(5, 6), Nesting::Block)
            .expect_err("level 257 isn't");
        assert_eq!(error.span, Span::new(5, 6), "at the token");
        assert_eq!(
            error.kind,
            SyntaxErrorKind::NestedTooDeep {
                nesting: Nesting::Block
            },
            "too deep"
        );
        assert_eq!(
            error.message("").to_string(),
            "this nests more than 256 levels deep; move part of it into a function",
            "the message"
        );
        assert_eq!(depth.level(), 256, "the failed level isn't entered");
        depth.leave();
        assert_eq!(depth.level(), 255, "one level left");
        assert!(
            depth.enter(Span::new(0, 1), Nesting::Expression).is_ok(),
            "room again"
        );
    }

    // GRAMMAR.md §7, "Limits": the top level of the script is level 0, and there's none below it,
    // so leaving one more level than was entered keeps the count at 0.
    #[test]
    fn leaving_the_top_level_stays_there() {
        let mut depth = Depth::default();
        depth.leave();
        assert_eq!(depth.level(), 0, "no level below the top");
    }

    // ADR 0015, "Limits": 16,384 looks without a token are allowed, and the next one is stuck.
    #[test]
    fn progress_stops_after_16384_looks() {
        let mut progress = Progress::default();
        for look in 1..=16_384 {
            assert_eq!(progress.look(), Ok(()), "look {look}");
        }
        assert_eq!(progress.look(), Err(Stuck), "look 16,385");
        assert_eq!(progress.look(), Err(Stuck), "and every one after");
        progress.took_token();
        assert_eq!(progress.look(), Ok(()), "a token resets the count");
    }

    // GRAMMAR.md §7, "Limits": a chain is a level around its first operand, read before the
    // operator, so the depth adds a level to everything read since the region began.
    #[test]
    fn wrapping_counts_a_level_for_what_was_read() {
        let mut depth = Depth::default();
        let outer = depth.begin(Span::new(0, 1));
        depth
            .enter(Span::new(2, 3), Nesting::Expression)
            .expect("room");
        depth
            .enter(Span::new(4, 5), Nesting::Expression)
            .expect("room");
        depth.leave();
        depth.leave();
        assert_eq!(
            depth.wrap(Nesting::Expression),
            Ok(()),
            "room for the chain"
        );
        assert_eq!(
            depth.peak,
            Peak {
                level: 3,
                at: Span::new(4, 5)
            },
            "the deepest token is a level deeper"
        );
        depth.end(outer);
        assert_eq!(depth.peak.level, 3, "the outer region reaches it too");
    }

    // GRAMMAR.md §7, "Limits": wrapping a region that already reaches the limit is an error at
    // the first token at that depth, and changes nothing.
    #[test]
    fn wrapping_past_the_limit_is_an_error_at_the_deepest_token() {
        let mut depth = Depth::default();
        depth.begin(Span::new(0, 1));
        for level in 0..MAX_NESTING {
            let at = u32::try_from(level).unwrap();
            depth
                .enter(Span::new(at, at + 1), Nesting::Expression)
                .expect("room");
        }
        // A later token at the same depth doesn't move the first one.
        depth.leave();
        depth
            .enter(Span::new(900, 901), Nesting::Expression)
            .expect("room");
        let error = depth.wrap(Nesting::Block).expect_err("one level too many");
        assert_eq!(
            error.span,
            Span::new(255, 256),
            "the first token at level 256"
        );
        assert_eq!(
            error.kind,
            SyntaxErrorKind::NestedTooDeep {
                nesting: Nesting::Block
            },
            "what nests"
        );
        assert_eq!(depth.peak.level, MAX_NESTING, "unchanged");
    }

    // GRAMMAR.md §7, "Limits": a region begins at the level it's read at, and the first token at
    // the deepest level stays, so the error points at the first token too deep.
    #[test]
    fn regions_keep_the_first_token_at_their_deepest() {
        let mut depth = Depth::default();
        depth
            .enter(Span::new(0, 1), Nesting::Expression)
            .expect("room");
        let outer = depth.begin(Span::new(1, 2));
        assert_eq!(
            depth.peak,
            Peak {
                level: 1,
                at: Span::new(1, 2)
            },
            "a region starts at its own level"
        );
        let inner = depth.begin(Span::new(5, 6));
        depth.end(inner);
        assert_eq!(
            depth.peak.at,
            Span::new(1, 2),
            "a tie keeps the earlier token"
        );
        let deeper = depth.begin(Span::new(7, 8));
        depth
            .enter(Span::new(8, 9), Nesting::Expression)
            .expect("room");
        depth.leave();
        depth.end(deeper);
        assert_eq!(
            depth.peak,
            Peak {
                level: 2,
                at: Span::new(8, 9)
            },
            "a deeper region wins"
        );
        depth.end(outer);
        assert_eq!(depth.peak.level, 2, "and counts outside too");
    }
}
