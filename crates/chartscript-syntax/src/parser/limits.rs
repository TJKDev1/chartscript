//! The two counters that keep the parser finite: nesting depth, a rule of the language, and
//! progress, a guard against the parser's own bugs (GRAMMAR.md §7, ADR 0015, "Limits").

use crate::MAX_NESTING;
use crate::errors::{Nesting, SyntaxError, SyntaxErrorKind};
use crate::span::Span;

/// Counts a script's levels of nesting in the language's terms: brackets, `if`, operator chains,
/// and `-` and `not` (GRAMMAR.md §7, "Limits"). [`Parser::nested`](super::Parser::nested) calls
/// [`enter`](Self::enter) as each such level starts and [`leave`](Self::leave) as it ends, and
/// never for a tree node alone, so adding a wrapper node to the tree never changes which scripts
/// compile.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Depth {
    /// The levels entered and not yet left. The top level of the script is 0.
    level: usize,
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
        Ok(())
    }

    /// Leaves the innermost level.
    pub(super) fn leave(&mut self) {
        self.level = self.level.saturating_sub(1);
    }

    /// The levels entered and not yet left.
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
    /// an error at the depth limit or at the end of the script makes the most, about 10 per level
    /// today.
    pub(crate) const LIMIT: u32 = 16_384;

    /// Counts a look.
    ///
    /// # Errors
    ///
    /// [`Stuck`] if there have been [`LIMIT`](Self::LIMIT) looks since the last token.
    pub(crate) fn look(&mut self) -> Result<(), Stuck> {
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

    use super::{Depth, Progress, Stuck};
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
}
