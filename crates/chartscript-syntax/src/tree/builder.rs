//! Turns the parser's events and the lexer's tokens into a [`SyntaxTree`] (ADR 0015, "The tree").
//!
//! The parser never sees trivia, so its events only open nodes, take its tokens, report errors and
//! close nodes. The builder puts each run of trivia back where ADR 0015 says:
//!
//! - Spaces and line ends go to the innermost node open at that point. A node starts at its first
//!   token and ends at its last, so the trivia around it goes to its parent.
//! - A comment on a line of its own goes to the statement after it, if a statement opens there.
//!   Otherwise, as at the end of a block or of the script, or inside brackets, it goes to the
//!   innermost open node. A comment before the version line goes to the version line's node by
//!   the same rule.
//! - A comment after code on the same line goes to the statement that ends on that line.
//!
//! A statement here is a node of a statement's kind, or an `Error` node where a statement goes: at
//! the top level, in a block or in a group. So a line the parser could read as no statement keeps
//! its comment and its one error.
//!
//! The builder keeps the errors GRAMMAR.md §7 allows ("How many errors"). Each error belongs to
//! the innermost statement open where the parser reported it, or, for the lexer's, where its
//! token goes. In source order, it keeps the first error of each statement, then the first
//! [`MAX_ERRORS`] of those, and counts the rest. An internal error is kept past them, so a bug is
//! never hidden.
//!
//! The builder owns the root: it opens the [`SyntaxKind::Script`] node before the first event
//! and closes it after the last, so every tree has exactly one root over every token.
//!
//! It never fails. Events that don't fit, such as a `Finish` with no open node, are a bug in the
//! parser: the builder records an internal error, stops reading events, closes the nodes still
//! open and puts the tokens left in one `Error` node, so the tree still holds the whole source
//! (ADR 0015, "Limits"). It stops the same way before a node would break
//! [`SyntaxTree::node_limit`]. It works in one pass with no recursion, so a deep tree needs no
//! deep stack.

use alloc::vec;
use alloc::vec::Vec;
use core::iter::Peekable;

use crate::MAX_ERRORS;
use crate::errors::{SyntaxError, SyntaxErrorKind};
use crate::lexer::Lexed;
use crate::span::{Span, span_or_end, to_u32, to_usize};
use crate::token::{SyntaxKind, Token};
use crate::tree::{Node, NodeId, SyntaxTree};
use crate::work::count_steps;

/// One step of the parser's walk over its tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// Opens a node. `kind` is `None` until the parser completes the node, and a node it never
    /// completes is left out: its tokens and children go to its parent.
    ///
    /// `forward_parent` is the index of a later `Start` whose node wraps this one. The parser only
    /// knows a chain such as `a + b` has started once it has read `a`, so it opens the chain's
    /// node afterwards and points `a`'s `Start` at it. The builder then opens the wrapper first.
    Start {
        kind: Option<SyntaxKind>,
        forward_parent: Option<u32>,
    },
    /// Takes the next token that isn't trivia.
    Token,
    /// Reports the parser's next error, in the innermost open node.
    Error,
    /// Closes the innermost open node.
    Finish,
}

/// Builds the tree for `source` from its lexed tokens, the parser's events, the parser's errors,
/// one for each [`Event::Error`], and where the parser stopped if it got stuck.
///
/// The tree's errors are the lexer's and the parser's that GRAMMAR.md §7 allows, in source
/// order, and an internal error if the parser got stuck or the events didn't fit.
pub(crate) fn build(
    source: &str,
    lexed: Lexed,
    mut events: Vec<Event>,
    parser_errors: Vec<SyntaxError>,
    stuck_at: Option<Span>,
) -> SyntaxTree {
    let mut builder = Builder::new(source, &lexed.tokens, lexed.errors, parser_errors);
    if let Some(at) = stuck_at {
        builder.report_bug_at(at);
    }
    let mut kinds = Vec::new();
    // By index rather than by iterator, because opening a node clears the `Start`s of its
    // wrappers further on: the loop changes `events` as it reads them.
    for index in 0..events.len() {
        count_steps(1);
        let read = match events.get(index).copied() {
            Some(Event::Start { .. }) => builder.open_with_wrappers(&mut events, index, &mut kinds),
            Some(Event::Token) => builder.take_token(),
            Some(Event::Error) => builder.parser_error(),
            Some(Event::Finish) => builder.finish(),
            None => Ok(()),
        };
        if read.is_err() {
            builder.report_bug();
            break;
        }
    }
    let (nodes, kept) = builder.end();
    SyntaxTree {
        source: source.into(),
        tokens: lexed.tokens,
        nodes,
        errors: kept.errors,
        more_errors: kept.more_errors,
        broken_statements: kept.broken_statements,
        version: lexed.version,
        rules_version: lexed.rules_version,
    }
}

/// An event that doesn't fit the ones before it: a bug in the parser.
#[derive(Debug)]
struct Misfit;

/// Fills `kinds` with the kinds to open for the `Start` at `index`: its own and its wrappers',
/// innermost first.
///
/// The wrappers are found by following `forward_parent`. Each wrapper's own `Start` is cleared, so
/// it opens nothing when the builder reaches it. A node never completed has no kind and is left
/// out.
fn take_wrappers(
    events: &mut [Event],
    index: usize,
    kinds: &mut Vec<SyntaxKind>,
) -> Result<(), Misfit> {
    let Some(Event::Start {
        kind,
        forward_parent,
    }) = events.get(index).copied()
    else {
        return Err(Misfit);
    };
    kinds.clear();
    kinds.extend(kind);
    let mut previous = index;
    let mut next = forward_parent;
    while let Some(parent) = next {
        count_steps(1);
        let at = to_usize(parent);
        // Each wrapper comes later than the node it wraps, so the chain can't loop.
        if at <= previous {
            return Err(Misfit);
        }
        let Some(Event::Start {
            kind: parent_kind,
            forward_parent: grandparent,
        }) = events.get(at).copied()
        else {
            return Err(Misfit);
        };
        if let Some(slot) = events.get_mut(at) {
            *slot = Event::Start {
                kind: None,
                forward_parent: None,
            };
        }
        kinds.extend(parent_kind);
        previous = at;
        next = grandparent;
    }
    Ok(())
}

/// An error and the statement it belongs to.
struct Found {
    error: SyntaxError,
    /// The index in `nodes` of the innermost statement open where it was found.
    statement: Option<usize>,
    /// Whether the lexer found it, which puts it first among errors at the same place.
    from_lexer: bool,
}

struct Builder<'a> {
    source: &'a str,
    tokens: &'a [Token],
    /// The next token not yet in a node: every token before it is in the open nodes' ranges.
    next: usize,
    nodes: Vec<Node>,
    /// The indices in `nodes` of the open nodes, the root first.
    open: Vec<usize>,
    /// The indices in `nodes` of the open nodes that are statements, the innermost last.
    statements: Vec<usize>,
    /// [`SyntaxTree::node_limit`] for these tokens.
    limit: usize,
    /// The lexer's errors not yet placed, in source order. Each is placed with the token it points
    /// at.
    lexer_errors: Peekable<vec::IntoIter<SyntaxError>>,
    /// The parser's errors not yet placed, one for each [`Event::Error`] still to come.
    parser_errors: vec::IntoIter<SyntaxError>,
    /// The errors placed so far.
    found: Vec<Found>,
    /// Whether an internal error is among `found`.
    reported_bug: bool,
}

impl<'a> Builder<'a> {
    fn new(
        source: &'a str,
        tokens: &'a [Token],
        lexer_errors: Vec<SyntaxError>,
        parser_errors: Vec<SyntaxError>,
    ) -> Self {
        let mut builder = Self {
            source,
            tokens,
            next: 0,
            nodes: Vec::new(),
            open: Vec::new(),
            statements: Vec::new(),
            limit: SyntaxTree::node_limit(tokens.len()),
            lexer_errors: lexer_errors.into_iter().peekable(),
            parser_errors: parser_errors.into_iter(),
            found: Vec::new(),
            reported_bug: false,
        };
        builder.push_node(SyntaxKind::Script, false);
        builder
    }

    /// Opens the nodes the `Start` at `index` stands for: the wrappers its `forward_parent` leads
    /// to, outermost first, then its own.
    fn open_with_wrappers(
        &mut self,
        events: &mut [Event],
        index: usize,
        kinds: &mut Vec<SyntaxKind>,
    ) -> Result<(), Misfit> {
        take_wrappers(events, index, kinds)?;
        kinds.iter().rev().try_for_each(|kind| self.open(*kind))
    }

    /// Opens a node of `kind` at the next token, after the trivia that goes to its parent.
    fn open(&mut self, kind: SyntaxKind) -> Result<(), Misfit> {
        if !kind.is_node() {
            return Err(Misfit);
        }
        // The root is the builder's.
        if kind == SyntaxKind::Script {
            return Err(Misfit);
        }
        // This node and the `Error` node `end` may add. The root is already in `nodes`.
        if self.nodes.len().saturating_add(2) > self.limit {
            return Err(Misfit);
        }
        self.open_after_trivia(kind);
        Ok(())
    }

    /// Opens a node of `kind` at the next token. A statement takes the comment on a line of its
    /// own before it, and any other node starts after the trivia.
    fn open_after_trivia(&mut self, kind: SyntaxKind) {
        let statement = self.is_statement(kind);
        if statement {
            self.skip_trivia_before_own_line_comment();
        } else {
            self.skip_trivia();
        }
        self.push_node(kind, statement);
    }

    /// Whether a node of `kind` opened now is a statement: a statement's kind, or an `Error` node
    /// where a statement goes, in the root, a block or a group.
    fn is_statement(&self, kind: SyntaxKind) -> bool {
        let innermost = self
            .open
            .last()
            .and_then(|index| self.nodes.get(*index))
            .map(|node| node.kind);
        kind.is_statement()
            || (kind == SyntaxKind::Error
                && matches!(
                    innermost,
                    Some(SyntaxKind::Script | SyntaxKind::Block | SyntaxKind::GroupDecl)
                ))
    }

    /// Puts the next token that isn't trivia, and the trivia before it, in the innermost open
    /// node.
    fn take_token(&mut self) -> Result<(), Misfit> {
        self.skip_trivia();
        if self.next >= self.tokens.len() {
            return Err(Misfit);
        }
        self.advance_to(self.next.saturating_add(1));
        Ok(())
    }

    /// Places the parser's next error in the innermost open statement.
    fn parser_error(&mut self) -> Result<(), Misfit> {
        let error = self.parser_errors.next().ok_or(Misfit)?;
        self.place(error, false);
        Ok(())
    }

    /// Closes the innermost open node, which can't be the root. A statement takes a comment that
    /// follows it on the same line.
    fn finish(&mut self) -> Result<(), Misfit> {
        if self.open.len() <= 1 {
            return Err(Misfit);
        }
        if self.statements.last() == self.open.last() {
            self.skip_comment_on_this_line();
        }
        self.close_innermost();
        Ok(())
    }

    /// Records an internal error at the next token, unless one is recorded already.
    fn report_bug(&mut self) {
        let next = self
            .next_significant()
            .and_then(|index| self.tokens.get(index));
        self.report_bug_at(span_or_end(next, self.source));
    }

    /// Records an internal error at `at`, unless one is recorded already: the parser may have
    /// stopped itself with one (ADR 0015, "Limits").
    fn report_bug_at(&mut self, at: Span) {
        if self.reported_bug {
            return;
        }
        self.reported_bug = true;
        self.found.push(Found {
            error: SyntaxError {
                span: at,
                kind: SyntaxErrorKind::Internal,
            },
            statement: None,
            from_lexer: false,
        });
    }

    /// Closes every node still open and returns the nodes and the errors kept. Tokens the parser
    /// didn't take go in one `Error` node, and the trivia after the last of them goes to the root.
    fn end(mut self) -> (Vec<Node>, Kept) {
        let unclosed = self.open.len().saturating_sub(1);
        if unclosed > 0 {
            self.report_bug();
        }
        for _ in 0..unclosed {
            self.close_innermost();
        }
        if let Some(last) = self.last_significant()
            && last >= self.next
        {
            self.report_bug();
            self.open_after_trivia(SyntaxKind::Error);
            self.advance_to(last.saturating_add(1));
            self.close_innermost();
        }
        self.advance_to(self.tokens.len());
        // An error past the last token, at the end of the script, is the root's.
        while let Some(error) = self.lexer_errors.next() {
            self.place(error, true);
        }
        self.close_innermost();
        let kept = keep_errors(self.found, self.nodes.len());
        (self.nodes, kept)
    }

    fn push_node(&mut self, kind: SyntaxKind, statement: bool) {
        let first_token = to_u32(self.next);
        let index = self.nodes.len();
        self.open.push(index);
        if statement {
            self.statements.push(index);
        }
        self.nodes.push(Node {
            kind,
            first_token,
            end_token: first_token,
            subtree_end: 0,
        });
    }

    /// Closes the innermost open node at `next`. Its descendants are the nodes made since it
    /// opened.
    fn close_innermost(&mut self) {
        let subtree_end = to_u32(self.nodes.len());
        let end_token = to_u32(self.next);
        let Some(index) = self.open.pop() else {
            return;
        };
        if self.statements.last() == Some(&index) {
            self.statements.pop();
        }
        if let Some(node) = self.nodes.get_mut(index) {
            node.end_token = end_token;
            node.subtree_end = subtree_end;
        }
    }

    /// Puts the tokens from `next` up to `end` in the innermost open node, and places the lexer's
    /// errors that point at them. One step, not a loop over the tokens, so no caller can loop
    /// forever on it.
    fn advance_to(&mut self, end: usize) {
        let Some(last) = end.checked_sub(1).and_then(|index| self.tokens.get(index)) else {
            return;
        };
        // A lexer error starts at the token it points at, which is never empty, so it's placed as
        // the builder passes that token.
        while let Some(error) = self
            .lexer_errors
            .next_if(|error| error.span.start < last.span.end)
        {
            self.place(error, true);
        }
        self.next = self.next.max(end);
    }

    /// Places `error` in the innermost open statement. An error about the version line belongs to
    /// the version line's node only, so a missing version line doesn't take the place of the first
    /// statement's own error.
    fn place(&mut self, error: SyntaxError, from_lexer: bool) {
        let innermost = self.statements.last().copied();
        let in_version_line = innermost
            .and_then(|index| self.nodes.get(index))
            .is_some_and(|node| node.kind == SyntaxKind::VersionLine);
        let statement = if matches!(error.kind, SyntaxErrorKind::Version(_)) && !in_version_line {
            None
        } else {
            innermost
        };
        self.found.push(Found {
            error,
            statement,
            from_lexer,
        });
    }

    fn kind_at(&self, index: usize) -> Option<SyntaxKind> {
        self.tokens.get(index).map(|token| token.kind)
    }

    fn skip_trivia(&mut self) {
        self.advance_to(self.next_significant().unwrap_or(self.tokens.len()));
    }

    /// Skips the trivia before the next token, stopping at the first comment on a line of its
    /// own, which belongs to the statement opening there.
    fn skip_trivia_before_own_line_comment(&mut self) {
        let mut end = self.next;
        while let Some(kind) = self.kind_at(end).filter(|kind| kind.is_trivia()) {
            count_steps(1);
            if kind == SyntaxKind::Comment && self.starts_line(end) {
                break;
            }
            end = end.saturating_add(1);
        }
        self.advance_to(end);
    }

    /// Skips spaces and a comment after them, if the comment is on the same line as the token
    /// before it.
    fn skip_comment_on_this_line(&mut self) {
        let after_spaces = if self.kind_at(self.next) == Some(SyntaxKind::Whitespace) {
            self.next.saturating_add(1)
        } else {
            self.next
        };
        if self.kind_at(after_spaces) == Some(SyntaxKind::Comment)
            && !self.starts_line(after_spaces)
        {
            self.advance_to(after_spaces.saturating_add(1));
        }
    }

    /// Whether only spaces come before the token at `index` on its line. A byte order mark
    /// counts as the start of the first line.
    fn starts_line(&self, index: usize) -> bool {
        let mut before = index.checked_sub(1);
        if before.and_then(|at| self.kind_at(at)) == Some(SyntaxKind::Whitespace) {
            before = before.and_then(|at| at.checked_sub(1));
        }
        matches!(
            before.and_then(|at| self.kind_at(at)),
            None | Some(SyntaxKind::LineEnd | SyntaxKind::Newline | SyntaxKind::Bom)
        )
    }

    /// The index of the next token at or after `next` that isn't trivia.
    fn next_significant(&self) -> Option<usize> {
        let rest = self.tokens.get(self.next..)?;
        let found = rest.iter().position(|token| !token.kind.is_trivia());
        count_steps(found.unwrap_or(rest.len()));
        let offset = found?;
        Some(self.next.saturating_add(offset))
    }

    /// The index of the last token that isn't trivia.
    fn last_significant(&self) -> Option<usize> {
        let last = self
            .tokens
            .iter()
            .rposition(|token| !token.kind.is_trivia());
        count_steps(self.tokens.len().saturating_sub(last.unwrap_or(0)));
        last
    }
}

/// The errors [`keep_errors`] keeps, and what it learns about the rest.
struct Kept {
    /// The errors kept, in source order.
    errors: Vec<SyntaxError>,
    /// How many were left out past [`MAX_ERRORS`].
    more_errors: usize,
    /// Every statement that holds an error, kept or not, in pre-order.
    broken_statements: Vec<NodeId>,
}

/// Applies GRAMMAR.md §7's limits to the errors `found` in a tree of `nodes` nodes.
///
/// The errors go in source order, the lexer's first at a tie. Of those, the first in each statement
/// is kept, and of those the first [`MAX_ERRORS`]. An internal error is kept past them, so a bug is
/// never hidden. A script written for a newer language version keeps no other (LANGUAGE.md §2).
fn keep_errors(mut found: Vec<Found>, nodes: usize) -> Kept {
    count_steps(found.len().saturating_add(nodes));
    found.sort_by_key(|error| (error.error.span.start, !error.from_lexer));
    let mut has_error = vec![false; nodes];
    let mut errors = Vec::new();
    let mut counted: usize = 0;
    let mut more_errors: usize = 0;
    for Found {
        error, statement, ..
    } in found
    {
        if error.kind == SyntaxErrorKind::Internal {
            errors.push(error);
            continue;
        }
        if let Some(seen) = statement.and_then(|index| has_error.get_mut(index)) {
            if *seen {
                continue;
            }
            *seen = true;
        }
        if counted < MAX_ERRORS {
            errors.push(error);
            counted = counted.saturating_add(1);
        } else {
            more_errors = more_errors.saturating_add(1);
        }
    }
    // A script for a newer version gets that error alone, but for a bug here.
    if errors.iter().any(|error| error.kind.is_too_new()) {
        errors.retain(|error| error.kind.is_too_new() || error.kind == SyntaxErrorKind::Internal);
        more_errors = 0;
    }
    let broken_statements = has_error
        .iter()
        .enumerate()
        .filter(|(_, broken)| **broken)
        .map(|(index, _)| NodeId::new(to_u32(index)))
        .collect();
    Kept {
        errors,
        more_errors,
        broken_statements,
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{Event, build};
    use crate::MAX_ERRORS;
    use crate::errors::{Nesting, SyntaxError, SyntaxErrorKind};
    use crate::lexer::lex;
    use crate::parser::{CompletedMarker, Marker, Parser};
    use crate::span::Span;
    use crate::testing::{
        Random, check_tree, check_tree_of_any_depth, children, internal_errors, tree,
    };
    use crate::token::{NODE_KINDS, SyntaxKind as K};
    use crate::tree::{NodeId, SyntaxTree};

    const fn start(kind: K) -> Event {
        Event::Start {
            kind: Some(kind),
            forward_parent: None,
        }
    }

    fn build_events(source: &str, events: Vec<Event>) -> SyntaxTree {
        build(source, lex(source).unwrap(), events, Vec::new(), None)
    }

    /// An error the parser could report, at `span`.
    fn parser_error(span: Span) -> SyntaxError {
        SyntaxError {
            span,
            kind: SyntaxErrorKind::NestedTooDeep {
                nesting: Nesting::Expression,
            },
        }
    }

    /// Reports an error at the next token.
    fn report_here(p: &mut Parser<'_>) {
        let at = p.nth_token(0).unwrap().unwrap().span;
        p.error(parser_error(at));
    }

    /// The kinds of the tree's errors.
    fn error_kinds(tree: &SyntaxTree) -> Vec<SyntaxErrorKind> {
        tree.errors()
            .iter()
            .map(|error| error.kind.clone())
            .collect()
    }

    // ADR 0015, "Limits": events that don't fit are a parser bug. The builder reports one
    // internal error at the next token, stops reading events, and puts the tokens left in one
    // `Error` node, so the tree still holds the whole source.
    #[test]
    fn misfits_stop_the_builder() {
        let source = "a b c";
        let forward = |forward_parent| Event::Start {
            kind: Some(K::NameExpr),
            forward_parent: Some(forward_parent),
        };
        let cases: [(&str, Vec<Event>); 9] = [
            (
                "a finish with no open node",
                Vec::from([Event::Token, Event::Finish]),
            ),
            (
                "a token kind as a node",
                Vec::from([Event::Token, start(K::Plus)]),
            ),
            ("a second root", Vec::from([Event::Token, start(K::Script)])),
            (
                "a wrapper before its node",
                Vec::from([Event::Token, start(K::Block), forward(1)]),
            ),
            (
                "a wrapper past the end",
                Vec::from([Event::Token, forward(9)]),
            ),
            (
                "a wrapper that isn't a start",
                Vec::from([Event::Token, forward(2), Event::Token]),
            ),
            (
                "a node never closed",
                Vec::from([Event::Token, start(K::Block)]),
            ),
            ("tokens not taken", Vec::from([Event::Token])),
            (
                "an error event with no error",
                Vec::from([Event::Token, Event::Error]),
            ),
        ];
        for (case, events) in cases {
            let tree = build_events(source, events);
            assert_eq!(internal_errors(&tree), [Span::new(2, 3)], "{case}");
            let error = tree.root().children().last().unwrap();
            assert_eq!(
                (error.kind(), error.text()),
                (K::Error, "b c"),
                "{case}: the rest"
            );
            check_tree(&tree);
        }
    }

    // ADR 0015, "Limits": a node left open is a misfit even when every token was taken.
    #[test]
    fn a_node_left_open_after_the_last_token() {
        let events = Vec::from([start(K::Block), Event::Token, Event::Token]);
        let tree = build_events("a b", events);
        assert_eq!(internal_errors(&tree), [Span::new(3, 3)], "at the end");
        assert_eq!(children(&tree), [(K::Block, "a b")], "closed at the end");
        check_tree(&tree);
    }

    #[test]
    fn more_tokens_than_the_script_has() {
        let tree = build_events("a ", Vec::from([Event::Token, Event::Token]));
        assert_eq!(internal_errors(&tree), [Span::new(2, 2)], "at the end");
        assert_eq!(children(&tree), [], "no node");
        check_tree(&tree);
    }

    // ADR 0015, "Limits": a parser that stopped itself already reported the error, so a misfit
    // after it adds none.
    #[test]
    fn the_parsers_internal_error_is_not_repeated() {
        let source = "a b";
        let events = Vec::from([Event::Finish]);
        let stuck_at = Some(Span::new(0, 1));
        let built = build(source, lex(source).unwrap(), events, Vec::new(), stuck_at);
        assert_eq!(internal_errors(&built), [Span::new(0, 1)], "the parser's");
        check_tree(&built);
    }

    // ADR 0015, "Limits": the builder stops before a node would break the limit, and
    // the `Error` node still fits.
    #[test]
    fn the_builder_keeps_to_the_node_limit() {
        let source = "a";
        let limit = SyntaxTree::node_limit(1);
        let mut events = Vec::new();
        for _ in 0..limit {
            events.push(start(K::Block));
            events.push(Event::Finish);
        }
        let tree = build_events(source, events);
        assert_eq!(tree.nodes().len(), limit, "exactly at the limit");
        assert_eq!(internal_errors(&tree), [Span::new(0, 1)], "stopped");
        let last = tree.root().children().last().unwrap();
        assert_eq!(last.kind(), K::Error, "the rest");
        check_tree(&tree);
    }

    // ADR 0015, "The tree": a node never completed is left out, and so is a wrapper never
    // completed, but the nodes in a chain of wrappers open outermost first.
    #[test]
    fn wrappers_open_outermost_first() {
        let source = "a";
        let events = Vec::from([
            Event::Start {
                kind: Some(K::NameExpr),
                forward_parent: Some(3),
            },
            Event::Token,
            Event::Finish,
            Event::Start {
                kind: None,
                forward_parent: Some(4),
            },
            Event::Start {
                kind: Some(K::ExprStmt),
                forward_parent: None,
            },
            Event::Finish,
        ]);
        let tree = build_events(source, events);
        assert_eq!(internal_errors(&tree), [], "no misfit");
        let statement = tree.root().children().next().unwrap();
        assert_eq!(statement.kind(), K::ExprStmt, "the outermost");
        let name = statement.children().next().unwrap();
        assert_eq!(name.kind(), K::NameExpr, "inside it");
        assert_eq!(tree.nodes().len(), 3, "the uncompleted wrapper is left out");
    }

    // ADR 0015, "The tree": the tree prints back to the source whatever events built it, a
    // misfit is reported rather than causing a panic, and the errors keep to their limits.
    #[test]
    fn random_events_always_give_a_lossless_tree() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        let mut kinds = Vec::from(NODE_KINDS);
        kinds.extend([K::Plus, K::Comment]);
        for _ in 0..3_000 {
            let source = random.script(30);
            let lexed = lex(&source).unwrap();
            let count = random.below(lexed.tokens.len().saturating_mul(3).saturating_add(6));
            let mut events: Vec<Event> = (0..count)
                .map(|_| match random.below(11) {
                    0..=3 => Event::Token,
                    4..=6 => Event::Start {
                        kind: (random.below(8) != 0).then(|| random.pick(&kinds)),
                        forward_parent: None,
                    },
                    7 => Event::Error,
                    _ => Event::Finish,
                })
                .collect();
            let end = u32::try_from(source.len()).unwrap();
            let errors = (0..random.below(count.saturating_add(2)))
                .map(|_| {
                    let at = u32::try_from(random.below(source.len().saturating_add(1))).unwrap();
                    parser_error(Span::new(at, end))
                })
                .collect();
            let stuck_at = (random.below(6) == 0).then_some(Span::new(end, end));
            for event in &mut events {
                if let Event::Start { forward_parent, .. } = event
                    && random.below(4) == 0
                {
                    *forward_parent =
                        Some(u32::try_from(random.below(count.saturating_add(2))).unwrap());
                }
            }
            let built = build(&source, lexed, events, errors, stuck_at);
            check_tree(&built);
            let internal = internal_errors(&built).len();
            assert!(internal <= 1, "one internal error at most in {source:?}");
            assert!(
                built.errors().len() <= MAX_ERRORS.saturating_add(internal),
                "at most 100 errors and the bug in {source:?}"
            );
        }
    }

    // ADR 0015: a parser that opens, completes, wraps and abandons nodes in order, reports
    // errors, and takes every token, gets a tree with exactly its nodes and no internal error.
    #[test]
    fn a_well_behaved_parser_gets_exactly_its_tree() {
        let mut random = Random(0x0123_4567_89ab_cdef);
        let kinds: Vec<K> = NODE_KINDS
            .iter()
            .copied()
            .filter(|kind| *kind != K::Script)
            .collect();
        for _ in 0..3_000 {
            let source = random.script(30);
            let mut parser = Parser::new(&source, lex(&source).unwrap());
            let mut walk = Walk {
                open: Vec::new(),
                last: None,
                completed: 0,
            };
            for _ in 0..random.below(80) {
                walk.step(&mut parser, &mut random, &kinds);
            }
            while parser.nth(0).unwrap().is_some() {
                parser.bump();
            }
            while let Some(marker) = walk.open.pop() {
                marker.complete(&mut parser, random.pick(&kinds));
                walk.completed = walk.completed.saturating_add(1);
            }
            let tree = parser.finish();
            check_tree(&tree);
            assert_eq!(internal_errors(&tree), [], "no misfit in {source:?}");
            assert_eq!(
                tree.nodes().len(),
                walk.completed.saturating_add(1),
                "the completed nodes and the root in {source:?}"
            );
        }
    }

    /// Reports an error at the next token, or at the end of the script.
    fn report_here_or_at_the_end(parser: &mut Parser<'_>) {
        let at = parser
            .nth_token(0)
            .unwrap()
            .map_or(Span::new(0, 0), |token| token.span);
        parser.error(parser_error(at));
    }

    /// A random parser that uses the markers as the rules will.
    struct Walk {
        open: Vec<Marker>,
        /// The node completed last, if nothing was opened since, which may still be wrapped.
        last: Option<CompletedMarker>,
        completed: usize,
    }

    impl Walk {
        fn step(&mut self, parser: &mut Parser<'_>, random: &mut Random, kinds: &[K]) {
            match random.below(6) {
                0 => {
                    self.open.push(parser.start().unwrap());
                    self.last = None;
                }
                1 => parser.bump(),
                5 => report_here_or_at_the_end(parser),
                2 => {
                    if let Some(marker) = self.open.pop() {
                        self.last = Some(marker.complete(parser, random.pick(kinds)));
                        self.completed = self.completed.saturating_add(1);
                    }
                }
                3 => {
                    if let Some(last) = self.last.take() {
                        self.open.push(last.precede(parser).unwrap());
                    }
                }
                _ => {
                    if let Some(marker) = self.open.pop() {
                        marker.abandon(parser);
                        self.last = None;
                    }
                }
            }
        }
    }

    // ADR 0001, "Hostile input": the builder and the walk don't recurse, so a tree as deep as the
    // node limit allows builds and prints on any stack. At 21,000 levels a recursive walk would
    // overflow the WASM tests' stack.
    #[test]
    fn a_deep_tree_needs_no_deep_stack() {
        let source = "a ".repeat(2_500);
        let lexed = lex(&source).unwrap();
        let depth = SyntaxTree::node_limit(lexed.tokens.len()).saturating_sub(2);
        let mut events: Vec<Event> = core::iter::repeat_n(start(K::Block), depth).collect();
        events.push(Event::Token);
        events.extend(core::iter::repeat_n(Event::Finish, depth));
        let tree = build(&source, lexed, events, Vec::new(), None);
        assert_eq!(
            tree.nodes().len(),
            depth.saturating_add(2),
            "every node, the root and the rest"
        );
        // A cheap check before the walks over every level, so a bug that makes walking slow fails
        // here first.
        let deepest = tree
            .node(NodeId::new(u32::try_from(depth).unwrap()))
            .unwrap();
        assert_eq!(deepest.elements().count(), 1, "the innermost holds `a`");
        check_tree_of_any_depth(&tree);
    }

    // ADR 0015, "The tree": an `Error` node where a statement goes is a statement: it takes the
    // comment on the line before it and the one after it on its line, and one of its errors.
    #[test]
    fn an_error_statement_keeps_its_comments_and_one_error() {
        let built = tree("// before\n@ @ // after", "(Error @ @)");
        assert_eq!(
            children(&built),
            [(K::Error, "// before\n@ @ // after")],
            "both comments"
        );
        assert_eq!(
            error_kinds(&built).len(),
            2,
            "the missing version line, then the first `@`"
        );
    }

    // ADR 0015, "The tree": in a block, too.
    #[test]
    fn an_error_statement_in_a_block() {
        let built = tree("{\n// c\n@\n}", "(Block { (Error @) })");
        let block = built.root().children().next().unwrap();
        let error = block.children().next().unwrap();
        assert_eq!(error.text(), "// c\n@", "the comment is the statement's");
    }

    // ADR 0015, "The tree": an `Error` node inside an expression isn't a statement. Its comment
    // stays with the innermost node, and its error counts against the statement around it.
    #[test]
    fn an_error_inside_a_statement_is_not_one() {
        let source = "chartscript 1\nlet a = @ + @";
        let built = tree(
            source,
            "(VersionLine chartscript 1 ;) (LetDecl let a = (BinaryExpr (Error @) + (Error @)))",
        );
        let spans: Vec<Span> = built.errors().iter().map(|error| error.span).collect();
        assert_eq!(spans, [Span::new(22, 23)], "the first `@` only");
    }

    // GRAMMAR.md §7, "How many errors": a missing version line doesn't take the place of the
    // first statement's own error.
    #[test]
    fn a_missing_version_line_is_no_statements_error() {
        let built = tree("let a = @", "(LetDecl let a = (Error @))");
        let kinds = error_kinds(&built);
        assert_eq!(kinds.len(), 2, "both errors");
        assert!(
            matches!(kinds[0], SyntaxErrorKind::Version(_)),
            "the version line's"
        );
    }

    // GRAMMAR.md §7, "How many errors": the version line is a statement, so its own error and the
    // parser's count as one.
    #[test]
    fn the_version_line_is_a_statement() {
        let source = "chartscript 2\n";
        let mut p = Parser::new(source, lex(source).unwrap());
        let line = p.start().unwrap();
        report_here(&mut p);
        while p.nth(0).unwrap().is_some() {
            p.bump();
        }
        line.complete(&mut p, K::VersionLine);
        let built = p.finish();
        assert_eq!(
            error_kinds(&built),
            [parser_error(Span::new(0, 0)).kind],
            "only the parser's, which comes first"
        );
    }

    // GRAMMAR.md §7, "How many errors": a lexer error goes to the statement its token is in, not
    // to the token before it.
    #[test]
    fn a_lexer_error_goes_with_its_token() {
        let source = "a@";
        let mut p = Parser::new(source, lex(source).unwrap());
        let first = p.start().unwrap();
        report_here(&mut p);
        p.bump();
        first.complete(&mut p, K::ExprStmt);
        let second = p.start().unwrap();
        p.bump();
        second.complete(&mut p, K::Error);
        let built = p.finish();
        let starts: Vec<u32> = built
            .errors()
            .iter()
            .map(|error| error.span.start)
            .collect();
        assert_eq!(
            starts,
            [0, 0, 1],
            "the version line's, the parser's at `a`, the `@`"
        );
    }

    // GRAMMAR.md §7, "How many errors": a lexer error in a statement that already has one is
    // dropped.
    #[test]
    fn a_lexer_error_after_the_parsers_is_dropped() {
        let source = "a@";
        let mut p = Parser::new(source, lex(source).unwrap());
        let statement = p.start().unwrap();
        report_here(&mut p);
        p.bump();
        p.bump();
        statement.complete(&mut p, K::Error);
        let built = p.finish();
        let starts: Vec<u32> = built
            .errors()
            .iter()
            .map(|error| error.span.start)
            .collect();
        assert_eq!(
            starts,
            [0, 0],
            "the version line's and the parser's, not the `@`"
        );
    }

    /// The kind and text of each statement `built` says holds an error.
    fn broken(built: &SyntaxTree) -> Vec<(K, &str)> {
        built
            .broken_statements()
            .iter()
            .map(|id| {
                let node = built.node(*id).unwrap();
                (node.kind(), node.text().trim())
            })
            .collect()
    }

    // ADR 0015, "Errors and recovery": the statements that hold an error are the innermost ones,
    // so the `if` around a broken `let` and the statements beside it aren't broken.
    #[test]
    fn broken_statements_are_the_innermost() {
        let built =
            crate::parse("chartscript 1\nindicator \"x\"\nif c {\n    let b = 1 2\n}\nlet d = 3")
                .unwrap();
        assert_eq!(
            broken(&built),
            [(K::LetDecl, "let b = 1 2")],
            "the inner `let`"
        );
    }

    // ADR 0015, "Errors and recovery": an `Error` node where a statement goes is the statement
    // that holds its error, and a missing version line breaks no statement.
    #[test]
    fn an_error_statement_is_broken_and_a_missing_version_line_breaks_none() {
        let built = crate::parse("indicator \"x\"\n@\nlet a = 1").unwrap();
        assert_eq!(broken(&built), [(K::Error, "@")], "only the `@`");
    }

    // GRAMMAR.md §7, "How many errors": a statement whose error is past the first 100 is broken
    // too, though the error isn't kept.
    #[test]
    fn statements_past_100_errors_are_broken_too() {
        let source = alloc::format!(
            "chartscript 1\nindicator \"x\"\n{}",
            "let = 1\n".repeat(150)
        );
        let built = crate::parse(&source).unwrap();
        assert_eq!(built.errors().len(), MAX_ERRORS, "100 kept");
        assert_eq!(built.broken_statements().len(), 150, "150 broken");
        assert!(built.broken_statements().is_sorted(), "in pre-order");
    }

    // GRAMMAR.md §7: an error with no token after it, as in an empty script, is the root's.
    #[test]
    fn an_error_past_the_last_token() {
        let built = build_events("", Vec::new());
        assert_eq!(built.errors().len(), 1, "the missing version line");
        check_tree(&built);
    }
}
