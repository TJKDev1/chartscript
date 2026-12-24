//! The lossless syntax tree (ADR 0015, "The tree").
//!
//! Every token the lexer made is in the tree, trivia included, so printing it gives the source
//! back. The nodes sit in one `Vec` in pre-order and point at ranges of the tokens, so the tree has
//! no pointers, and walking it needs no recursion: a node's children start right after it, and
//! each one's `subtree_end` says where the next starts.
//!
//! [`builder`] turns the parser's events into a tree. Typed views over the nodes are in
//! [`ast`](crate::ast).

pub(crate) mod builder;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::fmt;

use crate::errors::SyntaxError;
use crate::span::{Span, to_u32, to_usize};
use crate::token::{SyntaxKind, Token};
use crate::version_line::LanguageVersion;

/// A script's syntax tree: its source, every token, the nodes over them, and the errors found
/// while reading it.
///
/// Printing it with `Display` gives the source back exactly, by walking the nodes and writing each
/// token in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxTree {
    source: Box<str>,
    /// Every token in source order, trivia included, as the lexer made them.
    tokens: Vec<Token>,
    /// Pre-order: a node comes before its descendants. The root, a [`SyntaxKind::Script`], is
    /// first and covers every token.
    nodes: Vec<Node>,
    /// In the order of their spans' starts, at most one per statement and [`MAX_ERRORS`] in all,
    /// past which only internal errors are kept.
    ///
    /// [`MAX_ERRORS`]: crate::MAX_ERRORS
    errors: Vec<SyntaxError>,
    /// How many errors past [`MAX_ERRORS`](crate::MAX_ERRORS) were left out.
    more_errors: usize,
    /// The statements that hold an error, in pre-order, whether or not the error was kept.
    broken_statements: Vec<NodeId>,
    version: Option<LanguageVersion>,
    rules_version: LanguageVersion,
}

/// One node of a [`SyntaxTree`]: its kind, its tokens and where its descendants end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Node {
    /// What the node is.
    pub kind: SyntaxKind,
    /// The index of the node's first token. A node with no tokens has `first_token == end_token`,
    /// at the token after the place it stands for.
    pub first_token: u32,
    /// The index just past the node's last token: `tokens[first_token..end_token]` are its own and
    /// its descendants'.
    pub end_token: u32,
    /// The index just past the node's last descendant: `nodes[id + 1..subtree_end]` are its
    /// descendants, and its first child, if it has one, is `nodes[id + 1]`.
    pub subtree_end: u32,
}

/// A node's index in [`SyntaxTree::nodes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeId(u32);

impl NodeId {
    /// The index.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    pub(crate) const fn new(index: u32) -> Self {
        Self(index)
    }
}

impl SyntaxTree {
    /// The most nodes a tree of `tokens` tokens may have: four per token plus 1,024, four for each
    /// of the 256 levels of nesting (ADR 0015, "Limits").
    ///
    /// The builder checks it as it goes and stops with an internal error rather than break it.
    #[must_use]
    pub const fn node_limit(tokens: usize) -> usize {
        tokens.saturating_mul(4).saturating_add(1_024)
    }

    /// The source the tree was read from.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Every token in source order, trivia included.
    #[must_use]
    pub fn tokens(&self) -> &[Token] {
        &self.tokens
    }

    /// Every node in pre-order, the root first.
    #[must_use]
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// The errors the lexer and the parser found, in the order of their spans' starts, as
    /// GRAMMAR.md §7, "How many errors", limits them: the first in each statement, and the first
    /// [`MAX_ERRORS`](crate::MAX_ERRORS) of those. An internal error, a bug in ChartScript, is
    /// kept past them, so it's never hidden. A script written for a newer language version than this
    /// compiler's has only that error (LANGUAGE.md §2).
    #[must_use]
    pub fn errors(&self) -> &[SyntaxError] {
        &self.errors
    }

    /// How many errors past the first [`MAX_ERRORS`](crate::MAX_ERRORS) were left out: the 37 of
    /// `and 37 more errors` (GRAMMAR.md §7).
    #[must_use]
    pub const fn more_errors(&self) -> usize {
        self.more_errors
    }

    /// The statements that hold a syntax error, in pre-order: for each error, the innermost
    /// statement open where it was found (GRAMMAR.md §7, "How many errors"). Errors past the
    /// first [`MAX_ERRORS`](crate::MAX_ERRORS) count too, though [`errors`](Self::errors) leaves
    /// them out.
    ///
    /// The checker skips these and checks the rest, so one mistake gives one error (ADR 0015,
    /// "Errors and recovery"). An `Error` node where a statement goes is a statement of its own,
    /// so an error in it leaves the block around it unbroken. An error in no statement, such as
    /// a missing version line, breaks none.
    #[must_use]
    pub fn broken_statements(&self) -> &[NodeId] {
        &self.broken_statements
    }

    /// The language version the version line names, if it's right and supported.
    #[must_use]
    pub const fn version(&self) -> Option<LanguageVersion> {
        self.version
    }

    /// The version whose rules the script is read and checked by, whether or not its version line
    /// is right: [`version`](Self::version), or the one the line's fix writes. If neither is a
    /// version this compiler supports, it's the newest (LANGUAGE.md §2).
    #[must_use]
    pub const fn rules_version(&self) -> LanguageVersion {
        self.rules_version
    }

    /// The root, a [`SyntaxKind::Script`] node over every token.
    #[must_use]
    pub fn root(&self) -> SyntaxNode<'_> {
        self.node(NodeId(0)).unwrap_or(SyntaxNode {
            tree: self,
            id: 0,
            // Only a tree without nodes gets here, and the builder never makes one.
            node: Node {
                kind: SyntaxKind::Script,
                first_token: 0,
                end_token: to_u32(self.tokens.len()),
                subtree_end: 1,
            },
        })
    }

    /// The node with this id, if there is one.
    #[must_use]
    pub fn node(&self, id: NodeId) -> Option<SyntaxNode<'_>> {
        let node = *self.nodes.get(to_usize(id.0))?;
        Some(SyntaxNode {
            tree: self,
            id: id.0,
            node,
        })
    }

    /// The tree in a form for tests and debugging: a line per node and token, indented by depth,
    /// with byte ranges, then a line per error and a line for the errors left out.
    ///
    /// Lines stop indenting further at the deepest a parsed tree goes, 773 levels, so even a tree
    /// a parser bug made deeper dumps in space linear in its size.
    ///
    /// ```text
    /// Script@0..5
    ///   LetKw@0..3 "let"
    ///   Whitespace@3..4 " "
    ///   Ident@4..5 "x"
    /// error@0..3: …
    /// ```
    #[must_use]
    pub fn dump(&self) -> impl fmt::Display + '_ {
        Dump { tree: self }
    }

    fn token(&self, index: u32) -> Option<SyntaxToken<'_>> {
        let token = *self.tokens.get(to_usize(index))?;
        Some(SyntaxToken {
            tree: self,
            index,
            token,
        })
    }
}

/// Writes every token in tree order, which gives the source back.
impl fmt::Display for SyntaxTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.root().walk(|step| match step {
            Step::Token(token) => f.write_str(token.text()),
            Step::Enter(_) | Step::Leave => Ok(()),
        })
    }
}

/// A node of a tree, to read its tokens and children.
#[derive(Clone, Copy)]
pub struct SyntaxNode<'a> {
    tree: &'a SyntaxTree,
    id: u32,
    node: Node,
}

impl<'a> SyntaxNode<'a> {
    /// What the node is.
    #[must_use]
    pub const fn kind(self) -> SyntaxKind {
        self.node.kind
    }

    /// The node's id, its index in [`SyntaxTree::nodes`].
    #[must_use]
    pub const fn id(self) -> NodeId {
        NodeId(self.id)
    }

    /// The tree the node is in.
    #[must_use]
    pub const fn tree(self) -> &'a SyntaxTree {
        self.tree
    }

    /// The source the node covers, from its first token to its last. A node with no tokens gets
    /// an empty span where its token would be.
    #[must_use]
    pub fn span(self) -> Span {
        let tokens = &self.tree.tokens;
        let start = tokens
            .get(to_usize(self.node.first_token))
            .map_or(to_u32(self.tree.source.len()), |token| token.span.start);
        // Tokens follow each other with no gap, so for a node with no tokens the token before it
        // ends where `start` is, and the span comes out empty.
        let end = to_usize(self.node.end_token)
            .checked_sub(1)
            .and_then(|last| tokens.get(last))
            .map_or(start, |token| token.span.end);
        Span::new(start, end)
    }

    /// The source text the node covers, trivia included.
    #[must_use]
    pub fn text(self) -> &'a str {
        self.span().text(&self.tree.source)
    }

    /// The node's children, in order.
    #[must_use]
    pub fn children(self) -> Children<'a> {
        Children {
            tree: self.tree,
            next: self.id.saturating_add(1),
            end: self.node.subtree_end,
        }
    }

    /// The node's children and its own tokens, those in no child, in source order.
    #[must_use]
    pub fn elements(self) -> Elements<'a> {
        Elements {
            tree: self.tree,
            token: self.node.first_token,
            token_end: self.node.end_token,
            child: self.id.saturating_add(1),
            child_end: self.node.subtree_end,
        }
    }

    /// Every token the node covers, its descendants' included, in source order.
    pub fn tokens(self) -> impl Iterator<Item = SyntaxToken<'a>> + 'a {
        let tree = self.tree;
        (self.node.first_token..self.node.end_token).filter_map(move |index| tree.token(index))
    }

    /// Visits the node, its descendants and its tokens in source order, without recursion, so a
    /// deep tree needs no deep stack. Stops at the first error `visit` returns.
    pub(crate) fn walk<E>(self, mut visit: impl FnMut(Step<'a>) -> Result<(), E>) -> Result<(), E> {
        visit(Step::Enter(self))?;
        // The elements still to visit of each node entered and not yet left: one per level.
        let mut open = Vec::from([self.elements()]);
        while let Some(elements) = open.last_mut() {
            match elements.next() {
                Some(Element::Node(child)) => {
                    visit(Step::Enter(child))?;
                    open.push(child.elements());
                }
                Some(Element::Token(token)) => visit(Step::Token(token))?,
                None => {
                    visit(Step::Leave)?;
                    open.pop();
                }
            }
        }
        Ok(())
    }
}

impl fmt::Debug for SyntaxNode<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let span = self.span();
        write!(f, "{:?}@{}..{}", self.kind(), span.start, span.end)
    }
}

/// A token of a tree.
#[derive(Clone, Copy)]
pub struct SyntaxToken<'a> {
    tree: &'a SyntaxTree,
    index: u32,
    token: Token,
}

impl<'a> SyntaxToken<'a> {
    /// What the token is.
    #[must_use]
    pub const fn kind(self) -> SyntaxKind {
        self.token.kind
    }

    /// The source the token covers.
    #[must_use]
    pub const fn span(self) -> Span {
        self.token.span
    }

    /// The token's text.
    #[must_use]
    pub fn text(self) -> &'a str {
        self.token.span.text(&self.tree.source)
    }

    /// The token's index in [`SyntaxTree::tokens`].
    #[must_use]
    pub const fn index(self) -> u32 {
        self.index
    }
}

impl fmt::Debug for SyntaxToken<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let span = self.span();
        write!(
            f,
            "{:?}@{}..{} {:?}",
            self.kind(),
            span.start,
            span.end,
            self.text()
        )
    }
}

/// A node's child or one of its own tokens.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Element<'a> {
    /// A child node.
    Node(SyntaxNode<'a>),
    /// A token in no child.
    Token(SyntaxToken<'a>),
}

/// The children of a node, from [`SyntaxNode::children`].
#[derive(Clone, Debug)]
pub struct Children<'a> {
    tree: &'a SyntaxTree,
    /// The next child's id.
    next: u32,
    /// The parent's `subtree_end`.
    end: u32,
}

impl<'a> Iterator for Children<'a> {
    type Item = SyntaxNode<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.next >= self.end {
            return None;
        }
        let child = self.tree.node(NodeId(self.next))?;
        // `max` keeps the walk moving even if a `subtree_end` were wrong.
        self.next = child.node.subtree_end.max(self.next.saturating_add(1));
        Some(child)
    }
}

/// A node's children and own tokens, from [`SyntaxNode::elements`].
#[derive(Clone, Debug)]
pub struct Elements<'a> {
    tree: &'a SyntaxTree,
    /// The next token that may be the node's own.
    token: u32,
    /// The node's `end_token`.
    token_end: u32,
    /// The next child's id.
    child: u32,
    /// The node's `subtree_end`.
    child_end: u32,
}

impl<'a> Iterator for Elements<'a> {
    type Item = Element<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        // The next child comes first if it starts at or before the next token. A child with no
        // tokens starts at the token after it, so with `<=` it comes before that token.
        let next_child = self
            .next_child()
            .filter(|child| child.node.first_token <= self.token);
        if let Some(node) = next_child {
            // `max` keeps the walk moving even if a range were wrong.
            self.token = self.token.max(node.node.end_token);
            self.child = node.node.subtree_end.max(self.child.saturating_add(1));
            return Some(Element::Node(node));
        }
        if self.token >= self.token_end {
            return None;
        }
        let token = self.tree.token(self.token)?;
        self.token = self.token.saturating_add(1);
        Some(Element::Token(token))
    }
}

impl<'a> Elements<'a> {
    /// The next child, if any is left.
    fn next_child(&self) -> Option<SyntaxNode<'a>> {
        if self.child >= self.child_end {
            return None;
        }
        self.tree.node(NodeId(self.child))
    }
}

/// A step of [`SyntaxNode::walk`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum Step<'a> {
    /// Before a node's children and tokens.
    Enter(SyntaxNode<'a>),
    /// A token.
    Token(SyntaxToken<'a>),
    /// After a node's children and tokens.
    Leave,
}

/// [`SyntaxTree::dump`]'s output.
struct Dump<'a> {
    tree: &'a SyntaxTree,
}

impl fmt::Display for Dump<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut depth: usize = 0;
        self.tree.root().walk(|step| match step {
            Step::Enter(node) => {
                indent(f, depth)?;
                writeln!(f, "{node:?}")?;
                depth = depth.saturating_add(1);
                Ok(())
            }
            Step::Token(token) => {
                indent(f, depth)?;
                writeln!(f, "{token:?}")
            }
            Step::Leave => {
                depth = depth.saturating_sub(1);
                Ok(())
            }
        })?;
        for error in &self.tree.errors {
            let span = error.span;
            let message = error.message(&self.tree.source);
            writeln!(f, "error@{}..{}: {message}", span.start, span.end)?;
        }
        if self.tree.more_errors > 0 {
            writeln!(f, "and {} more errors", self.tree.more_errors)?;
        }
        Ok(())
    }
}

/// The deepest a tree from the parser goes, in nodes from the root down: 3 for each of
/// [`MAX_NESTING`] levels of the language, plus 5 (ADR 0015, "Limits").
///
/// Level 0 can hold four nodes, as in `Script > InputDecl > InputFrom > PostfixExpr` and
/// `Script > StrategyHeader > Arg > PostfixExpr`. The fifth is a postfix chain's base at the
/// deepest level, `a` in `a.b`, which no level below it sits beside.
///
/// [`MAX_NESTING`]: crate::MAX_NESTING
pub(crate) const MAX_TREE_DEPTH: usize = crate::MAX_NESTING.saturating_mul(3).saturating_add(5);

/// Two spaces per level of `depth`, up to [`MAX_TREE_DEPTH`].
fn indent(f: &mut fmt::Formatter<'_>, depth: usize) -> fmt::Result {
    for _ in 0..depth.min(MAX_TREE_DEPTH) {
        f.write_str("  ")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    use super::{Element, MAX_TREE_DEPTH, NodeId, SyntaxNode, SyntaxToken, SyntaxTree};
    use crate::span::Span;
    use crate::testing::{check_tree, tree};
    use crate::token::SyntaxKind as K;
    use crate::version_line::LanguageVersion;

    /// The kinds and texts of `tree`'s nodes that hold a comment, and the comments, in order.
    fn comment_owners(tree: &SyntaxTree) -> Vec<(K, String)> {
        let mut owners = Vec::new();
        let mut open = Vec::new();
        tree.root()
            .walk(|step| {
                match step {
                    super::Step::Enter(node) => open.push(node.kind()),
                    super::Step::Leave => {
                        open.pop();
                    }
                    super::Step::Token(token) if token.kind() == K::Comment => {
                        owners.push((*open.last().unwrap(), token.text().to_owned()));
                    }
                    super::Step::Token(_) => {}
                }
                Ok::<(), ()>(())
            })
            .unwrap();
        owners
    }

    /// A script with every place a comment can be, and the events a parser would write for it.
    const SOURCE: &str = "\u{feff}// top\nchartscript 1\n\n// about x\n\
                          let x = a + b // sum\n\
                          if c {  // c\n  // own\n  y = 1 // one\n  // last\n}\n// end\n";
    const SHAPE: &str = "(VersionLine chartscript 1 ;) \
                         (LetDecl let x = (BinaryExpr (NameExpr a) + (NameExpr b))) ; \
                         (IfStmt (IfBranch if (NameExpr c) \
                         (Block { (AssignStmt (NameExpr y) = (Literal 1)) }))) ;";

    /// [`SOURCE`]'s dump.
    const DUMP: &str = r#"Script@0..113
  Bom@0..3 "\u{feff}"
  VersionLine@3..24
    Comment@3..9 "// top"
    LineEnd@9..10 "\n"
    ChartscriptKw@10..21 "chartscript"
    Whitespace@21..22 " "
    LanguageVersion@22..23 "1"
    Newline@23..24 "\n"
  LineEnd@24..25 "\n"
  LetDecl@25..56
    Comment@25..35 "// about x"
    LineEnd@35..36 "\n"
    LetKw@36..39 "let"
    Whitespace@39..40 " "
    Ident@40..41 "x"
    Whitespace@41..42 " "
    Equals@42..43 "="
    Whitespace@43..44 " "
    BinaryExpr@44..49
      NameExpr@44..45
        Ident@44..45 "a"
      Whitespace@45..46 " "
      Plus@46..47 "+"
      Whitespace@47..48 " "
      NameExpr@48..49
        Ident@48..49 "b"
    Whitespace@49..50 " "
    Comment@50..56 "// sum"
  Newline@56..57 "\n"
  IfStmt@57..105
    IfBranch@57..105
      IfKw@57..59 "if"
      Whitespace@59..60 " "
      NameExpr@60..61
        Ident@60..61 "c"
      Whitespace@61..62 " "
      Block@62..105
        OpenBrace@62..63 "{"
        Whitespace@63..65 "  "
        Comment@65..69 "// c"
        LineEnd@69..70 "\n"
        Whitespace@70..72 "  "
        AssignStmt@72..93
          Comment@72..78 "// own"
          LineEnd@78..79 "\n"
          Whitespace@79..81 "  "
          NameExpr@81..82
            Ident@81..82 "y"
          Whitespace@82..83 " "
          Equals@83..84 "="
          Whitespace@84..85 " "
          Literal@85..86
            Number@85..86 "1"
          Whitespace@86..87 " "
          Comment@87..93 "// one"
        LineEnd@93..94 "\n"
        Whitespace@94..96 "  "
        Comment@96..103 "// last"
        LineEnd@103..104 "\n"
        CloseBrace@104..105 "}"
  Newline@105..106 "\n"
  Comment@106..112 "// end"
  LineEnd@112..113 "\n"
"#;

    // ADR 0015, "The tree": the dump shows every node and token with its range, so a test can
    // check where the builder put each piece of trivia.
    #[test]
    fn the_dump_shows_every_token_where_it_is() {
        let built = tree(SOURCE, SHAPE);
        assert_eq!(built.dump().to_string(), DUMP, "the dump");
        check_tree(&built);
    }

    // ADR 0015, "The tree": where each comment goes.
    #[test]
    fn comments_go_to_their_statements() {
        let built = tree(SOURCE, SHAPE);
        let expected = [
            (K::VersionLine, "// top"),
            (K::LetDecl, "// about x"),
            (K::LetDecl, "// sum"),
            (K::Block, "// c"),
            (K::AssignStmt, "// own"),
            (K::AssignStmt, "// one"),
            (K::Block, "// last"),
            (K::Script, "// end"),
        ];
        let owners = comment_owners(&built);
        let found: Vec<(K, &str)> = owners
            .iter()
            .map(|(kind, text)| (*kind, text.as_str()))
            .collect();
        assert_eq!(found, expected, "each comment's node");
    }

    // ADR 0015, "The tree": a comment on a line of its own goes to the statement after it only if
    // a statement opens there. Inside an expression it stays with the innermost node, like spaces.
    #[test]
    fn a_comment_inside_an_expression_stays_where_it_is() {
        let source = "let x = f(\n  // the first\n  a)";
        let built = tree(
            source,
            "(LetDecl let x = \
             (PostfixExpr (NameExpr f) (CallSuffix '(' (Arg (NameExpr a)) ')')))",
        );
        let owners = comment_owners(&built);
        assert_eq!(owners.len(), 1, "one comment");
        assert_eq!(owners[0].0, K::CallSuffix, "in the call's brackets");
    }

    // ADR 0015, "The tree": a comment after code goes to the statement on that line, and with a
    // line end before it, a comment is on a line of its own.
    #[test]
    fn a_comment_after_a_line_end_is_not_on_the_statements_line() {
        let source = "chartscript 1\n// next\nlet a = 1";
        let built = tree(
            source,
            "(VersionLine chartscript 1 ;) (LetDecl let a = (Literal 1))",
        );
        let owners = comment_owners(&built);
        assert_eq!(owners[0].0, K::LetDecl, "the statement after it");
    }

    // ADR 0015, "The tree": a statement that wraps another node, as an assignment wraps its target,
    // still takes the comment before it.
    #[test]
    fn a_wrapping_statement_takes_the_comment() {
        let built = tree("// c\nx = 1", "(AssignStmt (NameExpr x) = (Literal 1))");
        let assign = built.root().children().next().unwrap();
        assert_eq!(
            assign.text(),
            "// c\nx = 1",
            "the comment is the statement's"
        );
        let target = assign.children().next().unwrap();
        assert_eq!(target.text(), "x", "not the target's");
    }

    // ADR 0015, "The tree": spaces go to the innermost node open there, so a node starts at its
    // first token and ends at its last.
    #[test]
    fn nodes_are_tight_around_their_tokens() {
        let built = tree(" ( a ) ", "(ParenExpr '(' (NameExpr a) ')')");
        let paren = built.root().children().next().unwrap();
        assert_eq!(paren.text(), "( a )", "the brackets' spaces are outside");
        assert_eq!(paren.span(), Span::new(1, 6), "its span");
        let name = paren.children().next().unwrap();
        assert_eq!(name.text(), "a", "and inside");
    }

    #[test]
    fn elements_interleave_children_and_tokens() {
        let built = tree("a + b", "(BinaryExpr (NameExpr a) + (NameExpr b))");
        let chain = built.root().children().next().unwrap();
        let elements: Vec<String> = chain
            .elements()
            .map(|element| match element {
                Element::Node(node) => alloc::format!("{:?}", node.kind()),
                Element::Token(token) => token.text().to_owned(),
            })
            .collect();
        assert_eq!(
            elements,
            ["NameExpr", " ", "+", " ", "NameExpr"],
            "in source order"
        );
        let tokens: Vec<&str> = chain.tokens().map(SyntaxToken::text).collect();
        assert_eq!(tokens, ["a", " ", "+", " ", "b"], "every token it covers");
    }

    // ADR 0015, "The tree": a node can hold no tokens, as one for a missing part could.
    #[test]
    fn a_node_with_no_tokens() {
        let built = tree("a", "(NameExpr a) (Error) (Block)");
        let children: Vec<_> = built.root().children().collect();
        assert_eq!(children.len(), 3, "three children");
        assert_eq!(children[1].text(), "", "the empty node");
        assert_eq!(children[1].span(), Span::new(1, 1), "at the end");
        assert_eq!(children[1].elements().count(), 0, "nothing inside");
        assert_eq!(children[1].tokens().count(), 0, "no tokens");
        let elements = built.root().elements().count();
        assert_eq!(elements, 3, "both empty nodes are elements");
        check_tree(&built);
    }

    #[test]
    fn an_empty_node_before_a_token() {
        let built = tree("a b", "(Error) (NameExpr a) (Error) (NameExpr b)");
        let spans: Vec<Span> = built.root().children().map(SyntaxNode::span).collect();
        let expected = [
            Span::new(0, 0),
            Span::new(0, 1),
            Span::new(2, 2),
            Span::new(2, 3),
        ];
        assert_eq!(spans, expected, "each at its token");
        check_tree(&built);
    }

    #[test]
    fn the_tree_keeps_what_the_lexer_found() {
        let source = "chartscript 1\nx @";
        let built = tree(
            source,
            "(VersionLine chartscript 1 ;) (ExprStmt (NameExpr x) @)",
        );
        assert_eq!(built.source(), source, "the source");
        assert_eq!(built.version(), Some(LanguageVersion::V1), "the version");
        assert_eq!(built.tokens().len(), 7, "every token");
        assert_eq!(built.nodes().len(), 4, "the root and three nodes");
        assert_eq!(built.errors().len(), 1, "the lexer's error");
        assert_eq!(built.errors()[0].span, Span::new(16, 17), "at the `@`");
        assert_eq!(built.to_string(), source, "printing gives the source");
        let statement = built.node(NodeId(2)).unwrap();
        assert_eq!(statement.kind(), K::ExprStmt, "by id");
        assert_eq!(statement.id(), NodeId(2), "its id");
        assert_eq!(statement.id().get(), 2, "its index");
        assert_eq!(statement.tree(), &built, "its tree");
        assert!(built.node(NodeId(4)).is_none(), "past the last node");
    }

    #[test]
    fn nodes_and_tokens_debug_as_kind_and_range() {
        let built = tree("let x", "(LetDecl let x)");
        let decl = built.root().children().next().unwrap();
        assert_eq!(alloc::format!("{decl:?}"), "LetDecl@0..5", "a node");
        let token = decl.tokens().nth(2).unwrap();
        assert_eq!(alloc::format!("{token:?}"), "Ident@4..5 \"x\"", "a token");
        assert_eq!(token.index(), 2, "its index");
        assert_eq!(token.span(), Span::new(4, 5), "its span");
    }

    #[test]
    fn the_dump_lists_the_errors() {
        let built = tree("@", "@");
        let expected = "Script@0..1\n  Error@0..1 \"@\"\n\
                        error@0..1: a script starts with the ChartScript version it's written for; \
                        add `chartscript 1` as its first line\n\
                        error@0..1: `@` can only appear in text and comments\n";
        assert_eq!(built.dump().to_string(), expected, "the dump");
    }

    // ADR 0015, "Limits": four nodes per token plus four per level of nesting.
    #[test]
    fn the_node_limit() {
        assert_eq!(SyntaxTree::node_limit(0), 1_024, "no tokens");
        assert_eq!(SyntaxTree::node_limit(10), 1_064, "ten tokens");
        assert_eq!(SyntaxTree::node_limit(usize::MAX), usize::MAX, "saturates");
    }

    // ADR 0015, "Limits": a tree from the parser is at most 773 levels deep, and the dump indents
    // no further than that, so a deeper tree can't make it quadratic.
    #[test]
    fn the_dump_stops_indenting_at_the_deepest_parsed_tree() {
        assert_eq!(MAX_TREE_DEPTH, 773, "3 × 256 + 5");
        let depth = MAX_TREE_DEPTH.saturating_add(5);
        let shape = alloc::format!("{}a{}", "(Block ".repeat(depth), ")".repeat(depth));
        let built = tree("a", &shape);
        let dump = built.dump().to_string();
        let widest = dump
            .lines()
            .map(|line| line.len().saturating_sub(line.trim_start().len()))
            .max();
        assert_eq!(widest, Some(1_546), "773 levels of two spaces");
        let ident = dump.lines().find(|line| line.contains("Ident")).unwrap();
        assert_eq!(
            ident,
            alloc::format!("{}Ident@0..1 \"a\"", " ".repeat(1_546)),
            "the token"
        );
    }
}
