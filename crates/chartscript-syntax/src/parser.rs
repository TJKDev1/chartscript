//! The parser: [`parse`], the grammar's rules, and what they read and write: the tokens they
//! look at, the events they write for the builder, and the limits (ADR 0015).
//!
//! The rules are functions over a [`Parser`], one module per part of the grammar: `items` for a
//! script's top level (GRAMMAR.md §3), `statements` for statements and blocks, and `expressions`
//! (GRAMMAR.md §4). `recovery` holds what they share to report an error and read on
//! (GRAMMAR.md §7). Each rule looks ahead with [`nth`](Parser::nth), takes tokens with
//! [`bump`](Parser::bump), and wraps what it read in a node with a [`Marker`]:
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
//! reading operators and operands into that node. A level of nesting in GRAMMAR.md §7's terms,
//! such as a bracket or an `if`, is read inside [`nested`](Parser::nested), which counts it. A
//! chain's level holds its first operand too, which the parser read before it knew, so
//! [`wrap`](Parser::wrap) counts the level for that operand before `nested` counts it for the
//! rest: it adds a level to everything read of the operand since
//! [`begin_region`](Parser::begin_region).
//!
//! The parser sees only the tokens that aren't trivia. [`finish`](Parser::finish) hands its events
//! to the [`builder`](crate::tree::builder), which puts the trivia back and keeps the errors
//! GRAMMAR.md §7 allows: the first in each statement, and 100 in all. So a rule reports every
//! error it finds, while the statement the error belongs to is open, and the builder decides which
//! to keep.
//!
//! Every look and every node opened without taking a token counts towards [`Progress::LIMIT`],
//! and every node opened and every error reported counts towards
//! [`write_limit`](Parser::write_limit). Past either, [`nth`](Parser::nth) and
//! [`start`](Parser::start) return [`Stuck`] for good, and the rules return it up with `?`. Nodes
//! still open then were never completed, so the builder leaves them out, and it puts the tokens
//! not taken in one `Error` node.
//!
//! The rules keep three promises about the tree's shape:
//!
//! - An `input`, `group`, `fn`, `export` or `use` inside a block is an error. Its tokens go in an
//!   `Error` node with no declaration node under it, so a level of nesting still costs at most 3
//!   tree levels (ADR 0015, "Limits").
//! - A line that reads as no statement goes in an `Error` node where the statement would be. There
//!   it counts as a statement, so it gets the comment before it and one error of its own.
//! - A part a view finds by order or by the token before it has a node of its own when a missing
//!   part could make the view pick another: an input's default is in an `InputDefault`, and
//!   tokens skipped after an error are in an `Error` node.

mod expressions;
mod items;
mod limits;
mod recovery;
mod statements;

use alloc::vec::Vec;

use limits::{Depth, Peak};
pub(crate) use limits::{Progress, Stuck};

use crate::errors::{Expected, Nesting, SyntaxError, SyntaxErrorKind};
use crate::lexer::{Lexed, lex};
use crate::span::{Span, span_or_end, to_u32, to_usize};
use crate::token::{SyntaxKind, Token, is_keyword};
use crate::tree::SyntaxTree;
use crate::tree::builder::{self, Event};
use crate::work::count_steps;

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
    /// The errors reported, one for each [`Event::Error`], in the same order.
    errors: Vec<SyntaxError>,
    /// The nesting depth in the language's terms, which [`nested`](Self::nested) counts.
    depth: Depth,
    progress: Progress,
    /// Where the parser stopped with an internal error, once it's stuck. From then on it reads
    /// nothing, opens and completes nothing, and reports nothing.
    stuck_at: Option<Span>,
    /// The indices of the `Start` events of the nodes opened and not yet completed or abandoned,
    /// the innermost last.
    open: Vec<u32>,
    /// Nodes completed.
    completed: usize,
    /// Nodes opened, abandoned ones included, and errors reported, which
    /// [`write_limit`](Self::write_limit) bounds.
    writes: usize,
    /// The source of the last token taken that isn't empty or a line end, for an error to quote:
    /// the whole text for the `"` that ends a text.
    last: Option<Span>,
    /// Where the text being read started, while the parser reads one.
    text_start: Option<u32>,
    /// The [`position`](Self::position) right after the last final `else` branch read, of an
    /// `if` statement or expression, so an `else` there is known to follow one.
    final_else_end: Option<usize>,
}

/// Parses `source` into a [`SyntaxTree`] (GRAMMAR.md §3, §4 and §7).
///
/// Parsing never fails on a script within [`MAX_SCRIPT_BYTES`](crate::MAX_SCRIPT_BYTES): the
/// tree holds every byte of the source, and what doesn't fit the grammar is in `Error` nodes with
/// [`SyntaxError`]s that say what's wrong, at most one per statement and
/// [`MAX_ERRORS`](crate::MAX_ERRORS) in all. Printing the tree gives the source back.
///
/// ```
/// use chartscript_syntax::ast::{AstNode, Item, Script, Stmt};
/// use chartscript_syntax::parse;
///
/// let tree = parse("chartscript 1\nindicator \"RSI\"\nlet r = rsi(close, 14)\n")
///     .expect("the script is under 1 MiB");
/// assert!(tree.errors().is_empty());
/// let script = Script::cast(tree.root()).expect("the root is a script");
/// let Some(Item::Stmt(Stmt::Let(decl))) = script.items().next() else {
///     panic!("a `let`");
/// };
/// assert_eq!(decl.name().map(|name| name.text()), Some("r"));
/// assert_eq!(tree.to_string(), tree.source());
/// ```
///
/// # Errors
///
/// A [`SyntaxErrorKind::ScriptTooLarge`](crate::SyntaxErrorKind::ScriptTooLarge) error if
/// `source` is longer than [`MAX_SCRIPT_BYTES`](crate::MAX_SCRIPT_BYTES), as [`lex`] gives. Such
/// a script isn't read at all.
pub fn parse(source: &str) -> Result<SyntaxTree, SyntaxError> {
    Ok(parse_lexed(source, lex(source)?))
}

/// Parses `source`, whose tokens are `lexed`. The lexer has already read its words by the
/// script's language version, which the tree keeps for the passes after it.
fn parse_lexed(source: &str, lexed: Lexed) -> SyntaxTree {
    let mut parser = Parser::new(source, lexed);
    // A parser that got stuck has already recorded why, and the builder puts what it didn't read
    // in an `Error` node, so the tree is built either way.
    match items::script(&mut parser) {
        Ok(()) | Err(Stuck) => {}
    }
    parser.finish()
}

impl<'a> Parser<'a> {
    /// A parser for `source`, whose tokens are `lexed`.
    pub(crate) fn new(source: &'a str, lexed: Lexed) -> Self {
        count_steps(lexed.tokens.len());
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
            stuck_at: None,
            open: Vec::new(),
            completed: 0,
            writes: 0,
            last: None,
            text_start: None,
            final_else_end: None,
        }
    }

    /// The most nodes the parser may open, abandoned ones included, and errors it may report,
    /// together, for `tokens` tokens: twice [`SyntaxTree::node_limit`] (ADR 0015, "Limits").
    ///
    /// The tree's nodes take up to the node limit. The margin, as much again, is for the nodes the
    /// rules abandon and the errors they report, a few for each token or level at most. With
    /// it, a buggy parser's events stay within a fixed multiple of the source: a `Start` and a
    /// `Finish` per node, an `Error` per error and a `Token` per token.
    pub(crate) const fn write_limit(tokens: usize) -> usize {
        SyntaxTree::node_limit(tokens).saturating_mul(2)
    }

    /// The `n`th token from here that isn't trivia, `nth_token(0)` being the next one, or `None`
    /// past the end of the script.
    ///
    /// # Errors
    ///
    /// [`Stuck`], once the parser has looked [`Progress::LIMIT`] times without taking a token, or
    /// has stopped for another reason.
    #[cfg_attr(test, track_caller)]
    pub(crate) fn nth_token(&mut self, n: usize) -> Result<Option<Token>, Stuck> {
        self.look()?;
        Ok(self.token_at(self.next.saturating_add(n)))
    }

    /// The kind of the `n`th token from here, as [`nth_token`](Self::nth_token) finds it.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    #[cfg_attr(test, track_caller)]
    pub(crate) fn nth(&mut self, n: usize) -> Result<Option<SyntaxKind>, Stuck> {
        Ok(self.nth_token(n)?.map(|token| token.kind))
    }

    /// Whether the next token is a `kind`.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    #[cfg_attr(test, track_caller)]
    pub(crate) fn at(&mut self, kind: SyntaxKind) -> Result<bool, Stuck> {
        Ok(self.nth(0)? == Some(kind))
    }

    /// Whether the next token is the word `word`, one with a meaning only where the grammar names
    /// it, such as `from` or `chart` (GRAMMAR.md §2).
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    #[cfg_attr(test, track_caller)]
    pub(crate) fn at_word(&mut self, word: &str) -> Result<bool, Stuck> {
        let token = self.nth_token(0)?;
        Ok(token.is_some_and(|found| found.kind == SyntaxKind::Ident && self.text(found) == word))
    }

    /// Whether the next token can start a value.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    #[cfg_attr(test, track_caller)]
    pub(crate) fn at_value(&mut self) -> Result<bool, Stuck> {
        Ok(self.nth(0)?.is_some_and(starts_value))
    }

    /// Takes the next token if it's a `kind`, and says whether it was.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    #[cfg_attr(test, track_caller)]
    pub(crate) fn eat(&mut self, kind: SyntaxKind) -> Result<bool, Stuck> {
        let found = self.at(kind)?;
        if found {
            self.bump();
        }
        Ok(found)
    }

    /// Takes the next token if it's a `kind`, and reports that it's missing otherwise. Says
    /// whether it was there.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    #[cfg_attr(test, track_caller)]
    pub(crate) fn expect(&mut self, kind: SyntaxKind) -> Result<bool, Stuck> {
        if self.eat(kind)? {
            return Ok(true);
        }
        recovery::expected(self, Expected::Token(kind.text().unwrap_or("")))?;
        Ok(false)
    }

    /// The text of `token`, such as a contextual word like `from` (GRAMMAR.md §2).
    pub(crate) fn text(&self, token: Token) -> &'a str {
        token.span.text(self.source)
    }

    /// Takes the next token into the innermost open node. Does nothing at the end of the script
    /// or once the parser is stuck.
    pub(crate) fn bump(&mut self) {
        if self.stuck_at.is_some() {
            return;
        }
        let Some(token) = self.token_at(self.next) else {
            return;
        };
        self.events.push(Event::Token);
        self.next = self.next.saturating_add(1);
        self.progress.took_token();
        if token.kind == SyntaxKind::TextStart {
            self.text_start = Some(token.span.start);
        }
        if token.kind == SyntaxKind::TextEnd {
            let start = self.text_start.take().unwrap_or(token.span.start);
            self.last = Some(Span::new(start, token.span.end));
        } else if !token.span.is_empty() && token.kind != SyntaxKind::Newline {
            self.last = Some(token.span);
        }
    }

    /// How many tokens the parser has taken, to tell whether a rule took any.
    pub(crate) const fn position(&self) -> usize {
        self.next
    }

    /// The source at `span`.
    pub(crate) fn source_at(&self, span: Span) -> &'a str {
        span.text(self.source)
    }

    /// Notes that the parser has just read an `if`'s final `else` branch.
    pub(crate) const fn read_final_else(&mut self) {
        self.final_else_end = Some(self.next);
    }

    /// Whether the parser has just read an `if`'s final `else` branch, and taken nothing since.
    pub(crate) fn after_final_else(&self) -> bool {
        self.final_else_end == Some(self.next)
    }

    /// The source of the last token taken that isn't empty or a line end, for an error to quote:
    /// the whole text for the `"` that ends a text. `None` before the first token.
    pub(crate) const fn last(&self) -> Option<Span> {
        self.last
    }

    /// The span from `start` to the end of the last token taken, for an error to quote what the
    /// parser just read.
    pub(crate) fn read_since(&self, start: u32) -> Span {
        let end = self.last.map_or(start, |last| last.end.max(start));
        Span::new(start, end)
    }

    /// Reads a name. A keyword where a name goes is reported and read as the name when the token
    /// after it is in `follow`, what comes after the name, as in `let in = 3`. Otherwise a missing
    /// name is reported and nothing is read.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    #[cfg_attr(test, track_caller)]
    pub(crate) fn name(&mut self, follow: &[SyntaxKind]) -> Result<(), Stuck> {
        match self.nth(0)? {
            Some(SyntaxKind::Ident) => self.bump(),
            Some(keyword)
                if is_keyword(keyword)
                    && self.nth(1)?.is_none_or(|next| follow.contains(&next)) =>
            {
                recovery::error_here(self, SyntaxErrorKind::KeywordAsName { keyword })?;
                self.bump();
            }
            _ => recovery::expected(self, Expected::Name)?,
        }
        Ok(())
    }

    /// How far the line holding the byte at `offset` is indented: the spaces and tabs it starts
    /// with, each counted once.
    pub(crate) fn indentation(&self, offset: u32) -> usize {
        let before = self.source.get(..to_usize(offset)).unwrap_or("");
        let line = before
            .rfind('\n')
            .and_then(|end| before.get(end.saturating_add(1)..))
            .unwrap_or(before);
        count_steps(line.len());
        line.bytes()
            .take_while(|byte| matches!(byte, b' ' | b'\t'))
            .count()
    }

    /// The span of the next token, or an empty span at the end of the script.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    #[cfg_attr(test, track_caller)]
    pub(crate) fn next_span(&mut self) -> Result<Span, Stuck> {
        let next = self.nth_token(0)?;
        Ok(span_or_end(next.as_ref(), self.source))
    }

    /// The `index`th token that isn't trivia.
    fn token_at(&self, index: usize) -> Option<Token> {
        let at = self.significant.get(index)?;
        self.lexed.tokens.get(to_usize(*at)).copied()
    }

    /// Opens a node at the next token. Its kind is set when it's completed.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token), and in two more cases only a bug in the
    /// rules reaches, which stop the parser:
    ///
    /// - the node would take the tree past [`SyntaxTree::node_limit`], counting the root and
    ///   the `Error` node the builder may add;
    /// - the parser has already opened and reported [`write_limit`](Self::write_limit) nodes and
    ///   errors.
    ///
    /// The builder checks the node limit too. Checking here as well keeps a buggy parser from
    /// writing events without bound.
    #[cfg_attr(test, track_caller)]
    pub(crate) fn start(&mut self) -> Result<Marker, Stuck> {
        self.look()?;
        // This node, the root and the `Error` node the builder may add.
        let nodes = self
            .open
            .len()
            .saturating_add(self.completed)
            .saturating_add(3);
        if nodes > SyntaxTree::node_limit(self.lexed.tokens.len()) || !self.write() {
            self.stop();
            return Err(Stuck);
        }
        // The write limit keeps the events far below `u32::MAX`, so this never fails. If it did,
        // a wrong index would make `complete` set another node's kind, so it stops instead.
        let Ok(start) = u32::try_from(self.events.len()) else {
            self.stop();
            return Err(Stuck);
        };
        self.events.push(Event::Start {
            kind: None,
            forward_parent: None,
        });
        self.open.push(start);
        Ok(Marker { start })
    }

    /// Reports a syntax error in the innermost open node. The builder keeps it if it's the first
    /// in its statement and among the first 100 (GRAMMAR.md §7, "How many errors").
    ///
    /// Once the parser is stuck the error is dropped, and so is one past
    /// [`write_limit`](Self::write_limit), which stops the parser.
    pub(crate) fn error(&mut self, error: SyntaxError) {
        if self.stuck_at.is_some() {
            return;
        }
        if !self.write() {
            self.stop();
            return;
        }
        self.events.push(Event::Error);
        self.errors.push(error);
    }

    /// Reads one level of nesting in GRAMMAR.md §7's terms with `rule`: a bracket, an `if`, an
    /// operator chain, or a `-` or `not`. `at` is the token that starts it.
    ///
    /// The level is counted while `rule` runs, and only then, so the count can't go wrong. If it
    /// would go past [`MAX_NESTING`](crate::MAX_NESTING), the error is reported, `rule` doesn't
    /// run, and the result is `Ok(None)`.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as `rule` returns it.
    pub(crate) fn nested<T>(
        &mut self,
        at: Span,
        nesting: Nesting,
        rule: impl FnOnce(&mut Self) -> Result<T, Stuck>,
    ) -> Result<Option<T>, Stuck> {
        if let Err(error) = self.depth.enter(at, nesting) {
            self.error(error);
            return Ok(None);
        }
        let read = rule(self);
        self.depth.leave();
        read.map(Some)
    }

    /// Begins a region of an expression at the next token: an operand that a chain of operators
    /// may later wrap. It returns the region around it, for [`end_region`](Self::end_region).
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`nth_token`](Self::nth_token).
    #[cfg_attr(test, track_caller)]
    pub(crate) fn begin_region(&mut self) -> Result<Peak, Stuck> {
        let at = self.next_span()?;
        Ok(self.depth.begin(at))
    }

    /// Ends the region [`begin_region`](Self::begin_region) began, inside `outer`.
    pub(crate) fn end_region(&mut self, outer: Peak) {
        self.depth.end(outer);
    }

    /// Counts the level of a chain of operators or a comparison for its first operand, which the
    /// parser read before it saw the operator: everything since the innermost region began
    /// (GRAMMAR.md §7, "Limits"). The operands after the operator are read inside
    /// [`nested`](Self::nested) as usual, which this makes room for.
    ///
    /// Returns whether there was room. If there wasn't, the error is reported at the first token
    /// that goes past the limit, and the caller doesn't read the chain.
    pub(crate) fn wrap(&mut self, nesting: Nesting) -> bool {
        match self.depth.wrap(nesting) {
            Ok(()) => true,
            Err(error) => {
                self.error(error);
                false
            }
        }
    }

    /// Builds the tree from the events written.
    pub(crate) fn finish(self) -> SyntaxTree {
        builder::build(
            self.source,
            self.lexed,
            self.events,
            self.errors,
            self.stuck_at,
        )
    }

    #[cfg_attr(test, track_caller)]
    fn look(&mut self) -> Result<(), Stuck> {
        if self.stuck_at.is_some() {
            return Err(Stuck);
        }
        let looked = self.progress.look();
        if looked.is_err() {
            self.stop();
        }
        looked
    }

    /// Counts a node opened or an error reported, and says whether it's within
    /// [`write_limit`](Self::write_limit).
    fn write(&mut self) -> bool {
        self.writes = self.writes.saturating_add(1);
        self.writes <= Self::write_limit(self.lexed.tokens.len())
    }

    /// Takes the node whose `Start` is at `start` off the open nodes, if the parser isn't stuck.
    /// It must be the innermost: if it isn't, a bug in the rules, the parser stops. Returns whether
    /// the node was taken off.
    fn close(&mut self, start: u32) -> bool {
        if self.stuck_at.is_some() {
            return false;
        }
        if self.open.last() != Some(&start) {
            self.stop();
            return false;
        }
        self.open.pop();
        true
    }

    /// Stops the parser with an internal error at the next token, unless it has stopped already.
    fn stop(&mut self) {
        if self.stuck_at.is_some() {
            return;
        }
        let next = self
            .significant
            .get(self.next)
            .and_then(|index| self.lexed.tokens.get(to_usize(*index)));
        self.stuck_at = Some(span_or_end(next, self.source));
    }
}

/// Whether a token of `kind` can start a value: an expression (GRAMMAR.md §4).
const fn starts_value(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::Number
            | SyntaxKind::Percent
            | SyntaxKind::Risk
            | SyntaxKind::Timeframe
            | SyntaxKind::Color
            | SyntaxKind::TrueKw
            | SyntaxKind::FalseKw
            | SyntaxKind::NaKw
            | SyntaxKind::TextStart
            | SyntaxKind::Ident
            | SyntaxKind::OpenParen
            | SyntaxKind::Minus
            | SyntaxKind::NotKw
            | SyntaxKind::IfKw
    )
}

/// A node the parser has opened and not yet completed. Dropping it, as `?` does when the parser
/// is stuck, leaves the node out of the tree. Dropping it otherwise is a bug in the rules, which
/// stops the parser when its parent is completed.
#[derive(Debug)]
#[must_use = "a node is only in the tree once it's completed"]
pub(crate) struct Marker {
    /// The index of the node's `Start` event.
    start: u32,
}

impl Marker {
    /// Closes the node as a `kind`, which must be a node kind other than
    /// [`SyntaxKind::Script`], whose node is the builder's.
    ///
    /// The node must be the innermost open one. If it isn't, a bug in the rules, the parser
    /// stops. Once the parser is stuck, completing does nothing, so the node is left out with the
    /// others still open.
    pub(crate) fn complete(self, p: &mut Parser<'_>, kind: SyntaxKind) -> CompletedMarker {
        if p.close(self.start) {
            if let Some(Event::Start { kind: slot, .. }) = p.events.get_mut(to_usize(self.start)) {
                *slot = Some(kind);
            }
            p.events.push(Event::Finish);
            p.completed = p.completed.saturating_add(1);
        }
        CompletedMarker {
            start: self.start,
            kind,
            parent: p.open.last().copied(),
        }
    }

    /// Completes the node as a `kind` if the rule took a token since `from`, its
    /// [`position`](Parser::position) when the node was opened, and abandons it otherwise, so the
    /// tree has no empty node for a part that's missing.
    pub(crate) fn complete_if_any(
        self,
        p: &mut Parser<'_>,
        from: usize,
        kind: SyntaxKind,
    ) -> Option<CompletedMarker> {
        if p.position() == from {
            self.abandon(p);
            return None;
        }
        Some(self.complete(p, kind))
    }

    /// Leaves the node out of the tree: what it read goes to its parent. The node must be the
    /// innermost open one, as for [`complete`](Self::complete).
    pub(crate) fn abandon(self, p: &mut Parser<'_>) {
        // Nothing to undo: the Start has no kind until complete sets one, so the builder skips it.
        // The event stays, because a node this one wraps may point at it.
        p.close(self.start);
    }
}

/// A node the parser has completed, which it can still wrap in a parent.
#[derive(Debug)]
pub(crate) struct CompletedMarker {
    start: u32,
    kind: SyntaxKind,
    /// The `Start` of the node this one was completed in, the innermost open then, if any.
    parent: Option<u32>,
}

impl CompletedMarker {
    /// The node's kind.
    pub(crate) const fn kind(&self) -> SyntaxKind {
        self.kind
    }

    /// Opens a node that wraps this one: it starts where this one starts, and holds this one and
    /// whatever the parser reads until it's completed.
    ///
    /// The node this one was completed in must still be the innermost open one. Were a node opened
    /// since still open, or that node closed since, the wrapper would close in the wrong place.
    ///
    /// # Errors
    ///
    /// [`Stuck`], as for [`Parser::start`], and if the node this one was completed in isn't the
    /// innermost open one, a bug in the rules, which stops the parser.
    #[cfg_attr(test, track_caller)]
    pub(crate) fn precede(self, p: &mut Parser<'_>) -> Result<Marker, Stuck> {
        if p.open.last().copied() != self.parent {
            p.stop();
            return Err(Stuck);
        }
        let wrapper = p.start()?;
        if let Some(Event::Start { forward_parent, .. }) = p.events.get_mut(to_usize(self.start)) {
            *forward_parent = Some(wrapper.start);
        }
        Ok(wrapper)
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    use super::{Parser, Progress, Stuck, parse_lexed};
    use crate::errors::{Nesting, SyntaxError, SyntaxErrorKind};
    use crate::lexer::{lex, lex_up_to};
    use crate::span::Span;
    use crate::testing::{check_tree, check_tree_of_any_depth, children, internal_errors};
    use crate::token::SyntaxKind as K;
    use crate::tree::SyntaxTree;
    use crate::version_line::LanguageVersion;
    use crate::{MAX_ERRORS, MAX_NESTING};

    fn parser(source: &str) -> Parser<'_> {
        Parser::new(source, lex(source).unwrap())
    }

    /// An error that isn't the lexer's, at `span`.
    fn nested_too_deep(span: Span) -> SyntaxError {
        SyntaxError {
            span,
            kind: SyntaxErrorKind::NestedTooDeep {
                nesting: Nesting::Expression,
            },
        }
    }

    // ADR 0016, "What a version promises": a word that version 2 reserves is still a name in a
    // version 1 script, and one that version 2 frees is a name only from there on.
    #[test]
    fn a_script_is_parsed_by_its_version() {
        for (version, reserved, keyword) in [
            (LanguageVersion::V1, "gone_in_two", K::ModKw),
            (LanguageVersion::V2, "new_in_two", K::LetKw),
        ] {
            let source = alloc::format!(
                "chartscript {version}\nindicator \"x\"\nlet new_in_two = 1\nlet gone_in_two = 2"
            );
            let tree = parse_lexed(&source, lex_up_to(&source, LanguageVersion::V2));
            let errors: Vec<(&str, &SyntaxErrorKind)> = tree
                .errors()
                .iter()
                .map(|error| (error.span.text(&source), &error.kind))
                .collect();
            let as_name = SyntaxErrorKind::KeywordAsName { keyword };
            assert_eq!(errors, [(reserved, &as_name)], "version {version}");
            assert_eq!(tree.version(), Some(version), "the tree's version");
            assert_eq!(
                tree.rules_version(),
                version,
                "the rules of the same version"
            );
        }
        let wrong_line = "chartscript 1.0";
        let tree = parse_lexed(wrong_line, lex_up_to(wrong_line, LanguageVersion::V2));
        assert_eq!(tree.version(), None, "the line is wrong");
        assert_eq!(
            tree.rules_version(),
            LanguageVersion::V1,
            "the version its fix writes"
        );
    }

    // LANGUAGE.md §2: a script for a newer version keeps that error alone, while one whose version
    // line is wrong in another way keeps the others too.
    #[test]
    fn a_newer_version_is_the_only_error() {
        let kinds = |line: &str| {
            let source = alloc::format!("{line}\nindicator \"x\"\nlet a = 1_\nx @\n");
            let tree = super::parse(&source).unwrap();
            let too_new: Vec<bool> = tree
                .errors()
                .iter()
                .map(|error| error.kind.is_too_new())
                .collect();
            (too_new, tree.more_errors(), tree.broken_statements().len())
        };
        assert_eq!(kinds("chartscript 9"), (Vec::from([true]), 0, 3));
        assert_eq!(kinds("chartscript 1.0"), (Vec::from([false; 3]), 0, 3));
        assert_eq!(kinds("chartscript 1"), (Vec::from([false; 2]), 0, 2));
    }

    // ADR 0015: the parser sees only the tokens that aren't trivia.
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

    // GRAMMAR.md §7, "Messages": an error quotes the last token taken, a whole text for its
    // closing `"`, but never a line end or a closing bracket the lexer added, which have nothing
    // to show.
    #[test]
    fn the_last_token_is_one_to_quote() {
        let source = "f(\"RSI\"\nlet x";
        let mut p = parser(source);
        assert_eq!(p.last(), None, "nothing taken yet");
        let mut quoted = Vec::new();
        while p.nth(0).unwrap().is_some() {
            p.bump();
            quoted.push(p.last().map(|span| span.text(source)));
        }
        assert_eq!(
            quoted,
            [
                Some("f"),
                Some("("),
                Some("\""),
                Some("RSI"),
                Some("\"RSI\""),
                Some("\"RSI\""),
                Some("\"RSI\""),
                Some("let"),
                Some("x"),
            ],
            "the `)` the lexer added and the line end leave the text quoted"
        );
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

    // ADR 0015, "Limits": past the progress limit the parser is stuck for good. It reports one
    // internal error at the next token, and the builder puts the tokens it didn't take in one
    // `Error` node.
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
        p.error(nested_too_deep(Span::new(8, 9)));
        marker.complete(&mut p, K::LetDecl);
        let tree = p.finish();
        assert_eq!(
            children(&tree),
            [(K::Error, "= 1 2 3")],
            "what wasn't taken; the node completed after the parser stopped is left out"
        );
        assert_eq!(
            tree.errors().len(),
            2,
            "the missing version line, the internal error"
        );
        assert_eq!(
            internal_errors(&tree),
            [Span::new(6, 7)],
            "at the next token"
        );
        assert_eq!(
            tree.errors()[1].message(source).to_string(),
            "the parser stopped here because of a bug in ChartScript; please report it with this \
             script",
            "the message"
        );
        check_tree(&tree);
    }

    // ADR 0015, "Limits": opening a node without taking a token counts as a look, and taking a
    // token resets the count.
    #[test]
    fn opening_nodes_counts_towards_the_limit() {
        // Enough tokens that the write limit, twice the node limit, is past the progress limit.
        let source = "a ".repeat(1_000);
        let mut p = parser(&source);
        for _ in 0..Progress::LIMIT {
            p.start().unwrap().abandon(&mut p);
        }
        p.bump();
        assert!(p.start().is_ok(), "a token resets the count");
        let mut stuck = parser(&source);
        for _ in 0..Progress::LIMIT {
            stuck.start().unwrap().abandon(&mut stuck);
        }
        assert_eq!(stuck.start().map(|_| ()), Err(Stuck), "one node too many");
        let tree = stuck.finish();
        assert_eq!(
            internal_errors(&tree),
            [Span::new(0, 1)],
            "at the first `a`"
        );
    }

    // ADR 0015, "Limits": a parser stuck at the end of the script reports there.
    #[test]
    fn stuck_at_the_end() {
        let mut p = parser("a ");
        p.bump();
        for _ in 0..Progress::LIMIT {
            assert_eq!(p.nth(0), Ok(None), "the end");
        }
        assert_eq!(p.nth(0), Err(Stuck), "stuck");
        let tree = p.finish();
        assert_eq!(internal_errors(&tree), [Span::new(2, 2)], "at the end");
        check_tree(&tree);
    }

    // ADR 0015, "Limits": the parser stops before the tree could pass the node limit, leaving
    // room for the root and an `Error` node.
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
        let tree = p.finish();
        assert_eq!(internal_errors(&tree), [Span::new(0, 1)], "stopped at `a`");
        assert_eq!(children(&tree), [(K::Error, "a")], "what wasn't taken");
        drop(open);
        check_tree(&tree);
    }

    // ADR 0015, "Limits": the nodes completed fill the tree exactly to the node limit.
    #[test]
    fn completed_nodes_fill_the_tree_to_the_limit() {
        let mut p = parser("a");
        let limit = SyntaxTree::node_limit(1);
        let mut open = Vec::new();
        for _ in 0..limit.saturating_sub(2) {
            open.push(p.start().unwrap());
            p.progress.took_token();
        }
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
        check_tree_of_any_depth(&tree);
    }

    // ADR 0015, "Limits": every node opened counts towards the write limit, abandoned ones too,
    // so a parser that opens and abandons nodes forever stops.
    #[test]
    fn abandoned_nodes_count_towards_the_write_limit() {
        let mut p = parser("a");
        let limit = Parser::write_limit(1);
        assert_eq!(limit, 2_056, "twice the node limit");
        for _ in 0..limit {
            p.start().unwrap().abandon(&mut p);
            p.progress.took_token();
        }
        assert_eq!(p.start().map(|_| ()), Err(Stuck), "one node too many");
        let tree = p.finish();
        assert_eq!(internal_errors(&tree), [Span::new(0, 1)], "stopped at `a`");
        check_tree(&tree);
    }

    // ADR 0015, "Limits": errors count towards the write limit too, and one past it stops the
    // parser instead of being stored.
    #[test]
    fn errors_count_towards_the_write_limit() {
        let mut p = parser("a");
        let limit = Parser::write_limit(1);
        for _ in 0..limit {
            p.error(nested_too_deep(Span::new(0, 1)));
        }
        assert_eq!(
            p.errors.len(),
            limit,
            "every error within the limit is stored"
        );
        p.error(nested_too_deep(Span::new(0, 1)));
        assert_eq!(p.errors.len(), limit, "the next isn't");
        assert_eq!(p.nth(0), Err(Stuck), "and the parser stops");
        p.error(nested_too_deep(Span::new(0, 1)));
        assert_eq!(p.errors.len(), limit, "nor any after");
        let tree = p.finish();
        assert_eq!(internal_errors(&tree), [Span::new(0, 1)], "at `a`");
        // Outside every statement, each error is its own: the missing version line and the
        // parser's, 100 of them kept.
        assert_eq!(tree.errors().len(), 101, "100 and the bug");
        assert_eq!(tree.more_errors(), 1_957, "the rest counted");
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
        let expected = "Script@0..5\n  ExprStmt@0..5\n    BinaryExpr@0..5\n      NameExpr@0..1\n\
                        \x20       Ident@0..1 \"a\"\n      Whitespace@1..2 \" \"\n\
                        \x20     Plus@2..3 \"+\"\n      Whitespace@3..4 \" \"\n\
                        \x20     NameExpr@4..5\n        Ident@4..5 \"b\"\n";
        let dump = tree.dump().to_string();
        assert!(dump.starts_with(expected), "the dump:\n{dump}");
        assert_eq!(internal_errors(&tree), [], "no misfit");
        check_tree(&tree);
    }

    // ADR 0015, "The tree": a node completed inside a parent that's still the innermost open
    // node can be wrapped after siblings were completed beside it.
    #[test]
    fn precede_after_a_sibling() {
        let mut p = parser("a b");
        let parent = p.start().unwrap();
        let first = p.start().unwrap();
        p.bump();
        let completed = first.complete(&mut p, K::NameExpr);
        let sibling = p.start().unwrap();
        p.bump();
        sibling.complete(&mut p, K::NameExpr);
        let wrapper = completed.precede(&mut p).unwrap();
        wrapper.complete(&mut p, K::BinaryExpr);
        parent.complete(&mut p, K::ExprStmt);
        let tree = p.finish();
        assert_eq!(internal_errors(&tree), [], "no misfit");
        assert_eq!(children(&tree), [(K::ExprStmt, "a b")], "the statement");
        check_tree(&tree);
    }

    // ADR 0015, "The tree": wrapping a node while a node opened after it is still open would
    // close the wrapper in the wrong place, so the parser stops instead.
    #[test]
    fn precede_refuses_a_node_opened_since() {
        let mut p = parser("a b");
        let first = p.start().unwrap();
        p.bump();
        let completed = first.complete(&mut p, K::NameExpr);
        let later = p.start().unwrap();
        assert_eq!(completed.precede(&mut p).map(|_| ()), Err(Stuck), "refused");
        assert_eq!(p.nth(0), Err(Stuck), "stopped");
        drop(later);
        let tree = p.finish();
        assert_eq!(internal_errors(&tree), [Span::new(2, 3)], "at `b`");
        check_tree(&tree);
    }

    // ADR 0015, "The tree": nor can a node be wrapped once the node it was completed in is
    // closed.
    #[test]
    fn precede_refuses_once_the_parent_is_closed() {
        let mut p = parser("a b");
        let parent = p.start().unwrap();
        let first = p.start().unwrap();
        p.bump();
        let completed = first.complete(&mut p, K::NameExpr);
        parent.complete(&mut p, K::ExprStmt);
        assert_eq!(completed.precede(&mut p).map(|_| ()), Err(Stuck), "refused");
        let tree = p.finish();
        assert_eq!(internal_errors(&tree), [Span::new(2, 3)], "at `b`");
        assert_eq!(
            children(&tree)[0],
            (K::ExprStmt, "a"),
            "the parent as completed"
        );
        check_tree(&tree);
    }

    // ADR 0015: completing or abandoning a node that isn't the innermost open one is a bug in the
    // rules, so the parser stops.
    #[test]
    fn closing_out_of_order_stops_the_parser() {
        let mut p = parser("a b");
        let outer = p.start().unwrap();
        let inner = p.start().unwrap();
        p.bump();
        outer.complete(&mut p, K::ExprStmt);
        assert_eq!(p.nth(0), Err(Stuck), "stopped");
        inner.complete(&mut p, K::NameExpr);
        let tree = p.finish();
        assert_eq!(internal_errors(&tree), [Span::new(2, 3)], "at `b`");
        assert_eq!(
            children(&tree),
            [(K::Error, "b")],
            "nothing completed, `b` not taken"
        );
        let mut abandoning = parser("a b");
        let first = abandoning.start().unwrap();
        let second = abandoning.start().unwrap();
        first.abandon(&mut abandoning);
        assert_eq!(abandoning.nth(0), Err(Stuck), "abandoning stops it too");
        drop(second);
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
        assert_eq!(internal_errors(&tree), [], "no misfit");
    }

    // ADR 0015, "Errors and recovery": the tree holds the lexer's and the parser's errors, in
    // source order, the lexer's first at a tie.
    #[test]
    fn errors_are_merged_in_source_order() {
        let source = "a @ b";
        let mut p = parser(source);
        p.error(nested_too_deep(Span::new(4, 5)));
        p.error(nested_too_deep(Span::new(0, 1)));
        for _ in 0..3 {
            p.bump();
        }
        let tree = p.finish();
        let found: Vec<(u32, bool)> = tree
            .errors()
            .iter()
            .map(|error| {
                let from_parser = matches!(error.kind, SyntaxErrorKind::NestedTooDeep { .. });
                (error.span.start, from_parser)
            })
            .collect();
        assert_eq!(
            found,
            [(0, false), (0, true), (2, false), (4, true)],
            "sorted, the lexer's first at a tie"
        );
    }

    /// Takes tokens up to the next whose text is `text`, which it leaves.
    fn take_until(p: &mut Parser<'_>, text: &str) {
        loop {
            let token = p.nth_token(0).unwrap().unwrap();
            if p.text(token) == text {
                return;
            }
            p.bump();
        }
    }

    /// Reports an error at the next token.
    fn report_here(p: &mut Parser<'_>) {
        let at = p.nth_token(0).unwrap().unwrap().span;
        p.error(nested_too_deep(at));
    }

    // GRAMMAR.md §7, "How many errors": a statement reports at most one syntax error, the first,
    // whether from the parser or the lexer, and a statement in a block one of its own.
    #[test]
    fn one_error_per_statement() {
        let source = "chartscript 1\nif @ { x = @\ny = 1 }\nz = 2";
        let mut p = parser(source);
        let version = p.start().unwrap();
        take_until(&mut p, "if");
        version.complete(&mut p, K::VersionLine);
        let if_stmt = p.start().unwrap();
        let branch = p.start().unwrap();
        p.bump();
        // At the `@`, where the lexer's error comes first.
        report_here(&mut p);
        let condition = p.start().unwrap();
        p.bump();
        condition.complete(&mut p, K::Error);
        report_here(&mut p);
        let block = p.start().unwrap();
        p.bump();
        let first = p.start().unwrap();
        p.bump();
        // At the `=`, before the lexer's at the `@`.
        report_here(&mut p);
        take_until(&mut p, "y");
        first.complete(&mut p, K::AssignStmt);
        let second = p.start().unwrap();
        take_until(&mut p, "1");
        report_here(&mut p);
        p.bump();
        second.complete(&mut p, K::AssignStmt);
        p.bump();
        block.complete(&mut p, K::Block);
        branch.complete(&mut p, K::IfBranch);
        if_stmt.complete(&mut p, K::IfStmt);
        take_until(&mut p, "z");
        let last = p.start().unwrap();
        report_here(&mut p);
        take_until(&mut p, "2");
        report_here(&mut p);
        p.bump();
        last.complete(&mut p, K::AssignStmt);
        let tree = p.finish();
        let kept: Vec<(&str, bool)> = tree
            .errors()
            .iter()
            .map(|error| {
                let from_parser = matches!(error.kind, SyntaxErrorKind::NestedTooDeep { .. });
                (error.span.text(source), from_parser)
            })
            .collect();
        assert_eq!(
            kept,
            [("@", false), ("=", true), ("1", true), ("z", true)],
            "the `if`'s first, its first statement's first, its second's, the last's"
        );
        assert_eq!(internal_errors(&tree), [], "no misfit");
        check_tree(&tree);
    }

    // GRAMMAR.md §7, "How many errors": a script reports at most 100 errors, and counts the rest.
    #[test]
    fn at_most_100_errors() {
        let code = "x\n".repeat(150);
        let source = alloc::format!("chartscript 1\n{code}");
        let mut p = parser(&source);
        let version = p.start().unwrap();
        (0..3).for_each(|_| p.bump());
        version.complete(&mut p, K::VersionLine);
        for _ in 0..150 {
            let statement = p.start().unwrap();
            report_here(&mut p);
            p.bump();
            statement.complete(&mut p, K::Error);
            p.bump();
        }
        let tree = p.finish();
        assert_eq!(tree.errors().len(), MAX_ERRORS, "100 kept");
        assert_eq!(tree.errors()[99].span, Span::new(212, 213), "the first 100");
        assert_eq!(tree.more_errors(), 50, "50 more");
        let dump = tree.dump().to_string();
        assert!(
            dump.ends_with("\nand 50 more errors\n"),
            "the dump says so:\n{dump}"
        );
        check_tree(&tree);
    }

    // ADR 0015, "Limits": an internal error is kept past the 100, so a bug is never hidden.
    #[test]
    fn an_internal_error_is_kept_past_100() {
        let source = "@ ".repeat(120);
        let mut p = parser(&source);
        for _ in 0..120 {
            let statement = p.start().unwrap();
            p.bump();
            statement.complete(&mut p, K::Error);
        }
        p.stop();
        let tree = p.finish();
        assert_eq!(
            tree.errors().len(),
            MAX_ERRORS.saturating_add(1),
            "100 and the bug"
        );
        assert_eq!(internal_errors(&tree), [Span::new(240, 240)], "at the end");
        // The missing version line and 120 `@`s: 121 errors, the first 100 kept.
        assert_eq!(tree.more_errors(), 21, "the rest counted");
    }

    // GRAMMAR.md §7, "Limits": the parser counts levels with `nested`, which reports the 257th
    // and leaves the count right.
    #[test]
    fn the_parser_counts_depth() {
        fn nest(p: &mut Parser<'_>, levels: usize) -> Result<usize, Stuck> {
            if levels == 0 {
                return Ok(p.depth.level());
            }
            let deepest = p.nested(Span::new(0, 1), Nesting::Expression, |inner| {
                nest(inner, levels.saturating_sub(1))
            })?;
            Ok(deepest.unwrap_or(p.depth.level()))
        }
        let mut p = parser("(");
        assert_eq!(nest(&mut p, MAX_NESTING), Ok(MAX_NESTING), "256 levels");
        assert_eq!(p.depth.level(), 0, "back at the top");
        assert!(p.errors.is_empty(), "no error");
        assert_eq!(
            nest(&mut p, MAX_NESTING.saturating_add(1)),
            Ok(MAX_NESTING),
            "the 257th isn't entered"
        );
        assert_eq!(p.depth.level(), 0, "back at the top again");
        let reported: Vec<String> = p
            .errors
            .iter()
            .map(|error| error.message("(").to_string())
            .collect();
        assert_eq!(
            reported,
            ["this nests more than 256 levels deep; move part of it into a `let`"],
            "one error"
        );
        let mut stuck = parser("(");
        stuck.stop();
        assert_eq!(
            stuck.nested(Span::new(0, 1), Nesting::Expression, |inner| inner.nth(0)),
            Err(Stuck),
            "the rule's `Stuck` comes back"
        );
        assert_eq!(stuck.depth.level(), 0, "and the level is left");
    }
}
