//! Turns the parser's events and the lexer's tokens into a [`SyntaxTree`] (ADR 0015, "The tree").
//!
//! The parser never sees trivia, so its events only open nodes, take its tokens and close nodes.
//! The builder puts each run of trivia back where ADR 0015 says:
//!
//! - Spaces and line ends go to the innermost node open at that point. A node starts at its first
//!   token and ends at its last, so the trivia around it goes to its parent.
//! - A comment on a line of its own goes to the statement after it, if a statement opens there.
//!   Otherwise, as at the end of a block or of the script, it goes to the innermost open node.
//!   A comment before the version line goes to the version line's node by the same rule.
//! - A comment after code on the same line goes to the statement that ends on that line.
//!
//! The builder owns the root: it opens the [`SyntaxKind::Script`] node before the first event
//! and closes it after the last, so every tree has exactly one root over every token.
//!
//! It never fails. Events that don't fit, such as a `Finish` with no open node, are a bug in the
//! parser: the builder records an internal error, stops reading events, closes the nodes still
//! open and puts the tokens left in one `Error` node, so the tree still holds the whole source
//! (ADR 0015, "Progress"). It stops the same way before a node would break
//! [`SyntaxTree::node_limit`]. It works in one pass with no recursion, so a deep tree needs no
//! deep stack.

use alloc::vec::Vec;

use crate::errors::{SyntaxError, SyntaxErrorKind};
use crate::lexer::Lexed;
use crate::span::{Span, to_u32, to_usize};
use crate::token::{SyntaxKind, Token};
use crate::tree::{Node, SyntaxTree};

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
    /// Closes the innermost open node.
    Finish,
}

/// Builds the tree for `source` from its lexed tokens, the parser's events and the parser's
/// errors. The tree's errors are the lexer's and the parser's together, in source order, and an
/// internal error if the events didn't fit.
pub(crate) fn build(
    source: &str,
    lexed: Lexed,
    mut events: Vec<Event>,
    parser_errors: Vec<SyntaxError>,
) -> SyntaxTree {
    let mut found = lexed.errors;
    found.extend(parser_errors);
    let mut builder = Builder::new(source, &lexed.tokens, found);
    let mut kinds = Vec::new();
    for index in 0..events.len() {
        let read = match events.get(index).copied() {
            Some(Event::Start {
                kind,
                forward_parent,
            }) => wrappers(&mut events, index, kind, forward_parent, &mut kinds)
                .and_then(|()| kinds.iter().rev().try_for_each(|node| builder.open(*node))),
            Some(Event::Token) => builder.take_token(),
            Some(Event::Finish) => builder.finish(),
            None => Ok(()),
        };
        if read.is_err() {
            builder.report_bug();
            break;
        }
    }
    let (nodes, mut errors) = builder.end();
    errors.sort_by_key(|error| error.span.start);
    SyntaxTree {
        source: source.into(),
        tokens: lexed.tokens,
        nodes,
        errors,
        version: lexed.version,
    }
}

/// An event that doesn't fit the ones before it: a bug in the parser.
#[derive(Debug)]
struct Misfit;

/// Fills `kinds` with the node `Start` at `index` opens and the nodes that wrap it, innermost
/// first, following `forward_parent`. Each wrapper's own `Start` is cleared, so it opens nothing
/// when the builder reaches it. A node never completed has no kind and is left out.
fn wrappers(
    events: &mut [Event],
    index: usize,
    kind: Option<SyntaxKind>,
    forward_parent: Option<u32>,
    kinds: &mut Vec<SyntaxKind>,
) -> Result<(), Misfit> {
    kinds.clear();
    kinds.extend(kind);
    let mut previous = index;
    let mut next = forward_parent;
    while let Some(parent) = next {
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

struct Builder<'a> {
    source: &'a str,
    tokens: &'a [Token],
    /// The next token not yet in a node: every token before it is in the open nodes' ranges.
    next: usize,
    nodes: Vec<Node>,
    /// The indices in `nodes` of the open nodes, the root first.
    open: Vec<usize>,
    /// [`SyntaxTree::node_limit`] for these tokens.
    limit: usize,
    errors: Vec<SyntaxError>,
}

impl<'a> Builder<'a> {
    fn new(source: &'a str, tokens: &'a [Token], errors: Vec<SyntaxError>) -> Self {
        let mut builder = Self {
            source,
            tokens,
            next: 0,
            nodes: Vec::new(),
            open: Vec::new(),
            limit: SyntaxTree::node_limit(tokens.len()),
            errors,
        };
        builder.push_node(SyntaxKind::Script);
        builder
    }

    /// Opens a node of `kind` at the next token, after the trivia that goes to its parent.
    fn open(&mut self, kind: SyntaxKind) -> Result<(), Misfit> {
        // The root is the builder's, and the last place in the limit is for the `Error` node
        // that `end` may need.
        let room = self.nodes.len().saturating_add(2) <= self.limit;
        if !kind.is_node() || kind == SyntaxKind::Script || !room {
            return Err(Misfit);
        }
        if kind.is_statement() {
            self.skip_trivia_before_own_line_comment();
        } else {
            self.skip_trivia();
        }
        self.push_node(kind);
        Ok(())
    }

    /// Puts the next token that isn't trivia, and the trivia before it, in the innermost open
    /// node.
    fn take_token(&mut self) -> Result<(), Misfit> {
        self.skip_trivia();
        if self.next >= self.tokens.len() {
            return Err(Misfit);
        }
        self.next = self.next.saturating_add(1);
        Ok(())
    }

    /// Closes the innermost open node, which can't be the root. A statement takes a comment that
    /// follows it on the same line.
    fn finish(&mut self) -> Result<(), Misfit> {
        if self.open.len() <= 1 {
            return Err(Misfit);
        }
        let innermost = self.open.last().and_then(|index| self.nodes.get(*index));
        if innermost.is_some_and(|node| node.kind.is_statement()) {
            self.skip_comment_on_this_line();
        }
        self.close_innermost();
        Ok(())
    }

    /// Records an internal error at the next token, unless one is recorded already: the parser
    /// may have stopped itself with one (ADR 0015, "Progress").
    fn report_bug(&mut self) {
        if self
            .errors
            .iter()
            .any(|error| error.kind == SyntaxErrorKind::Internal)
        {
            return;
        }
        let at = self.next_significant().map_or_else(
            || {
                let end = to_u32(self.source.len());
                Span::new(end, end)
            },
            |index| {
                self.tokens
                    .get(index)
                    .map_or(Span::new(0, 0), |token| token.span)
            },
        );
        self.errors.push(SyntaxError {
            span: at,
            kind: SyntaxErrorKind::Internal,
        });
    }

    /// Closes every node still open and returns the nodes and the errors. Tokens the parser didn't
    /// take go in one `Error` node, and the trivia after the last of them goes to the root.
    fn end(mut self) -> (Vec<Node>, Vec<SyntaxError>) {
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
            self.skip_trivia();
            self.push_node(SyntaxKind::Error);
            self.next = last.saturating_add(1);
            self.close_innermost();
        }
        self.next = self.tokens.len();
        self.close_innermost();
        (self.nodes, self.errors)
    }

    fn push_node(&mut self, kind: SyntaxKind) {
        let first_token = to_u32(self.next);
        self.open.push(self.nodes.len());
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
        let innermost = self.open.pop().and_then(|index| self.nodes.get_mut(index));
        if let Some(node) = innermost {
            node.end_token = end_token;
            node.subtree_end = subtree_end;
        }
    }

    fn kind_at(&self, index: usize) -> Option<SyntaxKind> {
        self.tokens.get(index).map(|token| token.kind)
    }

    fn skip_trivia(&mut self) {
        while self.kind_at(self.next).is_some_and(SyntaxKind::is_trivia) {
            self.next = self.next.saturating_add(1);
        }
    }

    /// Skips the trivia before the next token, stopping at the first comment on a line of its
    /// own, which belongs to the statement opening there.
    fn skip_trivia_before_own_line_comment(&mut self) {
        while let Some(kind) = self.kind_at(self.next).filter(|kind| kind.is_trivia()) {
            if kind == SyntaxKind::Comment && self.starts_line(self.next) {
                return;
            }
            self.next = self.next.saturating_add(1);
        }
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
            self.next = after_spaces.saturating_add(1);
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
        let offset = rest.iter().position(|token| !token.kind.is_trivia())?;
        Some(self.next.saturating_add(offset))
    }

    /// The index of the last token that isn't trivia.
    fn last_significant(&self) -> Option<usize> {
        self.tokens
            .iter()
            .rposition(|token| !token.kind.is_trivia())
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{Event, build};
    use crate::errors::SyntaxErrorKind;
    use crate::lexer::lex;
    use crate::parser::{CompletedMarker, Marker, Parser};
    use crate::span::Span;
    use crate::testing::{Random, check_tree};
    use crate::token::{NODE_KINDS, SyntaxKind as K};
    use crate::tree::{NodeId, SyntaxTree};

    const fn start(kind: K) -> Event {
        Event::Start {
            kind: Some(kind),
            forward_parent: None,
        }
    }

    fn build_events(source: &str, events: Vec<Event>) -> SyntaxTree {
        build(source, lex(source).unwrap(), events, Vec::new())
    }

    /// The internal errors' spans.
    fn internal_errors(tree: &SyntaxTree) -> Vec<Span> {
        tree.errors()
            .iter()
            .filter(|error| error.kind == SyntaxErrorKind::Internal)
            .map(|error| error.span)
            .collect()
    }

    fn children(tree: &SyntaxTree) -> Vec<(K, &str)> {
        tree.root()
            .children()
            .map(|child| (child.kind(), child.text()))
            .collect()
    }

    // ADR 0015, "Progress": events that don't fit are a parser bug. The builder reports one
    // internal error at the next token, stops reading events, and puts the tokens left in one
    // `Error` node, so the tree still holds the whole source.
    #[test]
    fn misfits_stop_the_builder() {
        let source = "a b c";
        let forward = |forward_parent| Event::Start {
            kind: Some(K::NameExpr),
            forward_parent: Some(forward_parent),
        };
        let cases: [(&str, Vec<Event>); 8] = [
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

    // ADR 0015, "Progress": a node left open is a misfit even when every token was taken.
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

    // ADR 0015, "Progress": a parser that stopped itself already reported the error.
    #[test]
    fn one_internal_error_however_many_misfits() {
        let source = "a b";
        let mut parser = Parser::new(source, lex(source).unwrap());
        parser.error(crate::errors::SyntaxError {
            span: Span::new(0, 1),
            kind: SyntaxErrorKind::Internal,
        });
        let tree = parser.finish();
        assert_eq!(internal_errors(&tree), [Span::new(0, 1)], "the parser's");
    }

    // ADR 0015, "Nodes and errors": the builder stops before a node would break the limit, and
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

    // ADR 0015, "The tree": the tree prints back to the source whatever events built it, and a
    // misfit is reported rather than causing a panic.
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
                .map(|_| match random.below(10) {
                    0..=3 => Event::Token,
                    4..=6 => Event::Start {
                        kind: (random.below(8) != 0).then(|| random.pick(&kinds)),
                        forward_parent: None,
                    },
                    _ => Event::Finish,
                })
                .collect();
            for event in &mut events {
                if let Event::Start { forward_parent, .. } = event
                    && random.below(4) == 0
                {
                    *forward_parent =
                        Some(u32::try_from(random.below(count.saturating_add(2))).unwrap());
                }
            }
            check_tree(&build(&source, lexed, events, Vec::new()));
        }
    }

    // ADR 0015: a parser that opens, completes, wraps and abandons nodes in order, and takes
    // every token, gets a tree with exactly its nodes and no internal error.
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

    /// A random parser that uses the markers as the rules will.
    struct Walk {
        open: Vec<Marker>,
        /// The node completed last, if nothing was opened since, which may still be wrapped.
        last: Option<CompletedMarker>,
        completed: usize,
    }

    impl Walk {
        fn step(&mut self, parser: &mut Parser<'_>, random: &mut Random, kinds: &[K]) {
            match random.below(5) {
                0 => {
                    self.open.push(parser.start().unwrap());
                    self.last = None;
                }
                1 => parser.bump(),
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
        let mut events = Vec::from([start(K::Block); 1]).repeat(depth);
        events.push(Event::Token);
        events.extend(core::iter::repeat_n(Event::Finish, depth));
        let tree = build(&source, lexed, events, Vec::new());
        assert_eq!(
            tree.nodes().len(),
            depth.saturating_add(2),
            "every node, the root and the rest"
        );
        // A cheap check before the walks over every level, so a bug that makes walking slow fails
        // here first.
        let deepest = tree
            .node(NodeId::for_tests(u32::try_from(depth).unwrap()))
            .unwrap();
        assert_eq!(deepest.elements().count(), 1, "the innermost holds `a`");
        check_tree(&tree);
    }
}
