//! What the parser reads and writes: the tokens it looks at, the events it writes for the
//! builder, and its limits (ADR 0015).
//!
//! The grammar's rules (#10, #11) are functions over a [`Parser`]. Each looks ahead with
//! [`nth`](Parser::nth), takes tokens with [`bump`](Parser::bump), and wraps what it read in a
//! node with a [`Marker`]:
//!
//! ```text
//! let marker = p.start()?;
//! p.bump();                                        // `let`
//! ...
//! marker.complete(p, SyntaxKind::LetDecl);
//! ```
//!
//! A chain such as `a + b - c` only shows it is one after its first operand, so the rule reads the
//! operand, then calls [`CompletedMarker::precede`] to wrap it in the chain's node, and goes on
//! reading operators and operands into that node.
//!
//! The parser sees only the tokens that aren't trivia. The builder puts the trivia back.
//!
//! Every look and every node opened without taking a token counts towards [`Progress::LIMIT`].
//! Past it, [`nth`](Parser::nth) and [`start`](Parser::start) return [`Stuck`] for good, and the
//! rules return it up with `?`. Nodes still open then were never completed, so the builder leaves
//! them out, and it puts the tokens not taken in one `Error` node.

mod limits;

use alloc::vec::Vec;

pub(crate) use limits::{Depth, Progress, Stuck};

use crate::errors::{SyntaxError, SyntaxErrorKind};
use crate::lexer::Lexed;
use crate::span::{Span, to_u32, to_usize};
use crate::token::{SyntaxKind, Token};
use crate::tree::SyntaxTree;
use crate::tree::builder::{self, Event};

/// The parser's state, apart from where it is in the grammar.
#[derive(Debug)]
pub(crate) struct Parser<'a> {
    source: &'a str,
    lexed: Lexed,
    /// The indices in `lexed.tokens` of the tokens that aren't trivia, so looking ahead takes one
    /// step however much trivia there is.
    significant: Vec<u32>,
    /// The next of `significant` to take.
    next: usize,
    events: Vec<Event>,
    errors: Vec<SyntaxError>,
    /// The nesting depth in the language's terms, for the grammar's rules to enter and leave.
    pub(crate) depth: Depth,
    progress: Progress,
    /// Whether the parser is stuck: from then on, it reads nothing and opens nothing.
    stuck: bool,
    /// Nodes opened and not yet completed or abandoned.
    open: usize,
    /// Nodes completed.
    completed: usize,
}

impl<'a> Parser<'a> {
    /// A parser for `source`, whose tokens are `lexed`.
    pub(crate) fn new(source: &'a str, lexed: Lexed) -> Self {
        let significant = lexed
            .tokens
            .iter()
            .enumerate()
            .filter(|(_, token)| !token.kind.is_trivia())
            .map(|(index, _)| to_u32(index))
            .collect();
        Self {
            source,
            lexed,
            significant,
            next: 0,
            events: Vec::new(),
            errors: Vec::new(),
            depth: Depth::default(),
            progress: Progress::default(),
            stuck: false,
            open: 0,
            completed: 0,
        }
    }

    /// The `n`th token from here that isn't trivia, `nth_token(0)` being the next one, or `None`
    /// past the end of the script.
    ///
    /// # Errors
    ///
    /// [`Stuck`], once the parser has looked [`Progress::LIMIT`] times without taking a token.
    pub(crate) fn nth_token(&mut self, n: usize) -> Result<Option<Token>, Stuck> {
        self.look()?;
        let found = self.significant.get(self.next.saturating_add(n));
        Ok(found.and_then(|index| self.lexed.tokens.get(to_usize(*index)).copied()))
    }

    /// The kind of the `n`th token from here, as [`nth_token`](Self::nth_token) finds it.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    pub(crate) fn nth(&mut self, n: usize) -> Result<Option<SyntaxKind>, Stuck> {
        Ok(self.nth_token(n)?.map(|token| token.kind))
    }

    /// Whether the next token is a `kind`.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    pub(crate) fn at(&mut self, kind: SyntaxKind) -> Result<bool, Stuck> {
        Ok(self.nth(0)? == Some(kind))
    }

    /// The text of `token`, such as a contextual word like `from` (GRAMMAR.md §2).
    pub(crate) fn text(&self, token: Token) -> &'a str {
        token.span.text(self.source)
    }

    /// Takes the next token into the innermost open node. Does nothing at the end of the script
    /// or once the parser is stuck.
    pub(crate) fn bump(&mut self) {
        if self.stuck || self.next >= self.significant.len() {
            return;
        }
        self.events.push(Event::Token);
        self.next = self.next.saturating_add(1);
        self.progress.took_token();
    }

    /// Opens a node at the next token. Its kind is set when it's completed.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token), or if the node would take the tree past
    /// [`SyntaxTree::node_limit`]: the builder checks the limit too, but checking here also keeps
    /// a buggy parser from writing events without bound.
    pub(crate) fn start(&mut self) -> Result<Marker, Stuck> {
        self.look()?;
        // The root and an `Error` node for what's left are the builder's.
        let nodes = self.open.saturating_add(self.completed).saturating_add(3);
        if nodes > SyntaxTree::node_limit(self.lexed.tokens.len()) {
            self.stop();
            return Err(Stuck);
        }
        let start = to_u32(self.events.len());
        self.events.push(Event::Start {
            kind: None,
            forward_parent: None,
        });
        self.open = self.open.saturating_add(1);
        Ok(Marker { start })
    }

    /// Records a syntax error.
    pub(crate) fn error(&mut self, error: SyntaxError) {
        self.errors.push(error);
    }

    /// Builds the tree from the events written.
    pub(crate) fn finish(self) -> SyntaxTree {
        builder::build(self.source, self.lexed, self.events, self.errors)
    }

    fn look(&mut self) -> Result<(), Stuck> {
        if self.stuck {
            return Err(Stuck);
        }
        let looked = self.progress.look();
        if looked.is_err() {
            self.stop();
        }
        looked
    }

    /// Stops the parser with an internal error at the next token.
    fn stop(&mut self) {
        self.stuck = true;
        let at = self
            .significant
            .get(self.next)
            .and_then(|index| self.lexed.tokens.get(to_usize(*index)))
            .map_or_else(
                || {
                    let end = to_u32(self.source.len());
                    Span::new(end, end)
                },
                |token| token.span,
            );
        self.errors.push(SyntaxError {
            span: at,
            kind: SyntaxErrorKind::Internal,
        });
    }
}

/// A node the parser has opened and not yet completed. Dropping it, as `?` does when the parser
/// is stuck, leaves the node out of the tree, as [`abandon`](Self::abandon) does.
#[derive(Debug)]
#[must_use = "a node is only in the tree once it's completed"]
pub(crate) struct Marker {
    /// The index of the node's `Start` event.
    start: u32,
}

impl Marker {
    /// Closes the node as a `kind`, which must be a node kind other than
    /// [`SyntaxKind::Script`], whose node is the builder's.
    pub(crate) fn complete(self, p: &mut Parser<'_>, kind: SyntaxKind) -> CompletedMarker {
        if let Some(Event::Start { kind: slot, .. }) = p.events.get_mut(to_usize(self.start)) {
            *slot = Some(kind);
        }
        p.events.push(Event::Finish);
        p.open = p.open.saturating_sub(1);
        p.completed = p.completed.saturating_add(1);
        CompletedMarker {
            start: self.start,
            kind,
        }
    }

    /// Leaves the node out of the tree: what it read goes to its parent.
    pub(crate) fn abandon(self, p: &mut Parser<'_>) {
        // Its `Start` stays, without a kind, because a node it wraps may point at it.
        if let Some(Event::Start { kind, .. }) = p.events.get_mut(to_usize(self.start)) {
            *kind = None;
        }
        p.open = p.open.saturating_sub(1);
    }
}

/// A node the parser has completed, which it can still wrap in a parent.
#[derive(Debug)]
pub(crate) struct CompletedMarker {
    start: u32,
    kind: SyntaxKind,
}

impl CompletedMarker {
    /// The node's kind.
    pub(crate) const fn kind(&self) -> SyntaxKind {
        self.kind
    }

    /// Opens a node that wraps this one: it starts where this one starts, and holds this one and
    /// whatever the parser reads until it's completed.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`Parser::start`].
    pub(crate) fn precede(self, p: &mut Parser<'_>) -> Result<Marker, Stuck> {
        let parent = p.start()?;
        if let Some(Event::Start { forward_parent, .. }) = p.events.get_mut(to_usize(self.start)) {
            *forward_parent = Some(parent.start);
        }
        Ok(parent)
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;
    use alloc::vec::Vec;

    use super::{Parser, Progress, Stuck};
    use crate::errors::{Nesting, SyntaxError, SyntaxErrorKind};
    use crate::lexer::lex;
    use crate::span::Span;
    use crate::testing::check_tree;
    use crate::token::SyntaxKind as K;
    use crate::tree::SyntaxTree;

    fn parser(source: &str) -> Parser<'_> {
        Parser::new(source, lex(source).unwrap())
    }

    /// The kinds of the root's children and their texts.
    fn children(tree: &SyntaxTree) -> Vec<(K, &str)> {
        tree.root()
            .children()
            .map(|child| (child.kind(), child.text()))
            .collect()
    }

    // ADR 0015: the parser sees only the tokens that aren't trivia, two at a time at most.
    #[test]
    fn lookahead_skips_trivia() {
        let source = "let  x // c\n\n = 1";
        let mut p = parser(source);
        assert_eq!(p.nth(0), Ok(Some(K::LetKw)), "the first");
        assert_eq!(p.nth(1), Ok(Some(K::Ident)), "the second");
        assert_eq!(p.nth(2), Ok(Some(K::Newline)), "the line end");
        assert_eq!(p.nth(5), Ok(None), "past the end");
        assert_eq!(p.at(K::LetKw), Ok(true), "at `let`");
        assert_eq!(p.at(K::Ident), Ok(false), "not at a name");
        p.bump();
        let name = p.nth_token(0).unwrap().unwrap();
        assert_eq!(p.text(name), "x", "the name's text");
        assert_eq!(name.span, Span::new(5, 6), "its span");
    }

    // ADR 0015: taking a token at the end of the script does nothing.
    #[test]
    fn bump_at_the_end_does_nothing() {
        let mut p = parser("a");
        p.bump();
        p.bump();
        let tree = p.finish();
        assert_eq!(tree.errors().len(), 1, "only the missing version line");
        check_tree(&tree);
    }

    // ADR 0015, "Progress": past the limit the parser is stuck for good. It reports one internal
    // error at the next token, and the builder puts the tokens it didn't take in one `Error` node.
    #[test]
    fn a_stuck_parser_stops_with_one_error() {
        let source = "let x = 1 2 3";
        let mut p = parser(source);
        let marker = p.start().unwrap();
        p.bump();
        p.bump();
        for look in 1..=Progress::LIMIT {
            assert_eq!(p.nth(0), Ok(Some(K::Equals)), "look {look}");
        }
        assert_eq!(p.nth(0), Err(Stuck), "past the limit");
        assert_eq!(p.nth(1), Err(Stuck), "stuck for good");
        assert!(p.start().is_err(), "no more nodes");
        p.bump();
        drop(marker);
        let tree = p.finish();
        assert_eq!(
            children(&tree),
            [(K::Error, "= 1 2 3")],
            "what wasn't taken; the node never completed is left out"
        );
        let internal: Vec<&SyntaxError> = tree
            .errors()
            .iter()
            .filter(|error| error.kind == SyntaxErrorKind::Internal)
            .collect();
        assert_eq!(internal.len(), 1, "one internal error");
        assert_eq!(internal[0].span, Span::new(6, 7), "at the next token");
        assert_eq!(
            internal[0].message(source).to_string(),
            "the parser stopped here because of a bug in ChartScript; please report it with this \
             script",
            "the message"
        );
        check_tree(&tree);
    }

    // ADR 0015, "Progress": opening a node without taking a token counts as a look, and taking a
    // token resets the count.
    #[test]
    fn opening_nodes_counts_towards_the_limit() {
        let mut p = parser("a b");
        for _ in 0..Progress::LIMIT {
            p.start().unwrap().abandon(&mut p);
        }
        p.bump();
        assert!(p.start().is_ok(), "a token resets the count");
        let mut stuck = parser("a");
        for _ in 0..Progress::LIMIT {
            stuck.start().unwrap().abandon(&mut stuck);
        }
        assert_eq!(stuck.start().map(|_| ()), Err(Stuck), "one node too many");
        let tree = stuck.finish();
        assert_eq!(
            tree.errors().last().unwrap().span,
            Span::new(0, 1),
            "at `a`"
        );
    }

    // ADR 0015, "Progress": a parser stuck at the end of the script reports there.
    #[test]
    fn stuck_at_the_end() {
        let mut p = parser("a ");
        p.bump();
        for _ in 0..Progress::LIMIT {
            assert_eq!(p.nth(0), Ok(None), "the end");
        }
        assert_eq!(p.nth(0), Err(Stuck), "stuck");
        let tree = p.finish();
        let internal = tree.errors().last().unwrap();
        assert_eq!(
            internal.kind,
            SyntaxErrorKind::Internal,
            "an internal error"
        );
        assert_eq!(internal.span, Span::new(2, 2), "at the end");
        check_tree(&tree);
    }

    // ADR 0015, "Nodes and errors": the parser stops before the tree could pass the node limit,
    // leaving room for the root and an `Error` node.
    #[test]
    fn the_parser_keeps_to_the_node_limit() {
        let mut p = parser("a");
        let limit = SyntaxTree::node_limit(1);
        let mut open = Vec::new();
        // The root and an `Error` node for what's left take two places.
        for _ in 0..limit.saturating_sub(2) {
            let marker = p.start().unwrap();
            open.push(marker);
            p.progress.took_token();
        }
        assert_eq!(p.start().map(|_| ()), Err(Stuck), "one more would break it");
        while let Some(marker) = open.pop() {
            marker.complete(&mut p, K::Block);
        }
        let tree = p.finish();
        assert_eq!(
            tree.nodes().len(),
            limit,
            "the `Error` node for `a` fits too"
        );
        let last = tree.root().children().last().unwrap();
        assert_eq!(
            (last.kind(), last.text()),
            (K::Error, "a"),
            "what wasn't taken"
        );
        check_tree(&tree);
    }

    // ADR 0015, "The tree": a chain's node wraps its first operand once the parser sees the
    // operator.
    #[test]
    fn precede_wraps_a_completed_node() {
        let mut p = parser("a + b");
        let operand = p.start().unwrap();
        p.bump();
        let first = operand.complete(&mut p, K::NameExpr);
        assert_eq!(first.kind(), K::NameExpr, "the completed kind");
        let chain = first.precede(&mut p).unwrap();
        p.bump();
        let second = p.start().unwrap();
        p.bump();
        second.complete(&mut p, K::NameExpr);
        let completed = chain.complete(&mut p, K::BinaryExpr);
        // And the chain itself can be wrapped, as a statement wraps its expression.
        let statement = completed.precede(&mut p).unwrap();
        statement.complete(&mut p, K::ExprStmt);
        let tree = p.finish();
        let expected = "Script@0..5\n  ExprStmt@0..5\n    BinaryExpr@0..5\n      NameExpr@0..1\n        \
                        Ident@0..1 \"a\"\n      Whitespace@1..2 \" \"\n      Plus@2..3 \"+\"\n      \
                        Whitespace@3..4 \" \"\n      NameExpr@4..5\n        Ident@4..5 \"b\"\n";
        let dump = tree.dump().to_string();
        assert!(dump.starts_with(expected), "the dump:\n{dump}");
        check_tree(&tree);
    }

    // ADR 0015: an abandoned node is left out, and what it read goes to its parent.
    #[test]
    fn an_abandoned_node_is_left_out() {
        let mut p = parser("a b");
        let outer = p.start().unwrap();
        let abandoned = p.start().unwrap();
        p.bump();
        abandoned.abandon(&mut p);
        p.bump();
        outer.complete(&mut p, K::Error);
        let tree = p.finish();
        let error = tree.root().children().next().unwrap();
        assert_eq!(error.children().count(), 0, "no child");
        assert_eq!(error.text(), "a b", "both tokens");
    }

    // ADR 0015, "Errors and recovery": the tree holds the lexer's and the parser's errors, in
    // source order.
    #[test]
    fn errors_are_merged_in_source_order() {
        let mut p = parser("a @ b");
        p.error(SyntaxError {
            span: Span::new(4, 5),
            kind: SyntaxErrorKind::NestedTooDeep {
                nesting: Nesting::Expression,
            },
        });
        p.error(SyntaxError {
            span: Span::new(0, 1),
            kind: SyntaxErrorKind::Internal,
        });
        for _ in 0..3 {
            p.bump();
        }
        let tree = p.finish();
        let starts: Vec<u32> = tree.errors().iter().map(|error| error.span.start).collect();
        assert_eq!(starts, [0, 0, 2, 4], "sorted, the lexer's first at a tie");
    }

    // GRAMMAR.md §7, "Limits": the parser's rules count levels with its depth counter.
    #[test]
    fn the_parser_counts_depth() {
        let mut p = parser("(");
        assert!(
            p.depth.enter(Span::new(0, 1), Nesting::Expression).is_ok(),
            "level 1"
        );
        assert_eq!(p.depth.level(), 1, "one level");
        p.depth.leave();
        assert_eq!(p.depth.level(), 0, "back at the top");
    }
}
