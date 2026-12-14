//! Helpers for the unit tests.

use alloc::borrow::ToOwned;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::ast::{AstNode, Item, Script, Stmt};
use crate::lexer::lex;
use crate::parser::{Marker, Parser};
use crate::token::{NODE_KINDS, SyntaxKind};
use crate::tree::{MAX_TREE_DEPTH, NodeId, Step, SyntaxTree};

/// How many significant tokens the version line `chartscript 1` and its line end are:
/// `chartscript`, `1` and `NL`.
pub(crate) const VERSION_LINE_TOKENS: usize = 3;

/// `code` as a script: the version line, then `code` on the next line.
pub(crate) fn script(code: &str) -> String {
    alloc::format!("chartscript 1\n{code}")
}

/// The tokens of `source` that the parser sees, as kinds and text.
pub(crate) fn significant(source: &str) -> Vec<(SyntaxKind, &str)> {
    let lexed = lex(source).expect("test scripts are small");
    lexed
        .tokens
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .map(|token| (token.kind, token.span.text(source)))
        .collect()
}

/// The tokens the parser sees in `code`, after the version line.
pub(crate) fn tokens_after_version_line(code: &str) -> Vec<(SyntaxKind, String)> {
    let source = script(code);
    significant(&source)
        .iter()
        .skip(VERSION_LINE_TOKENS)
        .map(|(kind, text)| (*kind, (*text).to_owned()))
        .collect()
}

/// The errors of `source`, as the text each points at and its message.
pub(crate) fn errors(source: &str) -> Vec<(&str, String)> {
    let lexed = lex(source).expect("test scripts are small");
    lexed
        .errors
        .iter()
        .map(|error| (error.span.text(source), error.message(source).to_string()))
        .collect()
}

/// The errors of `code` after the version line, as the text each points at and its message.
pub(crate) fn failures(code: &str) -> Vec<(String, String)> {
    let source = script(code);
    errors(&source)
        .into_iter()
        .map(|(text, message)| (text.to_owned(), message))
        .collect()
}

/// The significant tokens of `code` after the version line, separated by spaces, with each `NL`
/// shown as `;`. An empty token, a closing bracket the lexer added or the end of a text that
/// wasn't closed, shows as its text in angle brackets, such as `<)>`.
pub(crate) fn shape(code: &str) -> String {
    let source = script(code);
    let lexed = lex(&source).expect("test scripts are small");
    let shown: Vec<String> = lexed
        .tokens
        .iter()
        .filter(|token| !token.kind.is_trivia())
        .skip(VERSION_LINE_TOKENS)
        .map(|token| {
            let text = token.span.text(&source);
            if token.kind == SyntaxKind::Newline {
                ";".to_owned()
            } else if text.is_empty() {
                let missing = token.kind.text().unwrap_or("\"");
                alloc::format!("<{missing}>")
            } else {
                text.to_owned()
            }
        })
        .collect();
    shown.join(" ")
}

/// Pairs of text, owned, to compare with what [`failures`] and [`tokens_after_version_line`]
/// return.
pub(crate) fn owned(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(first, second)| ((*first).to_owned(), (*second).to_owned()))
        .collect()
}

/// Kinds and text, owned, to compare with what [`tokens_after_version_line`] returns.
pub(crate) fn owned_tokens(tokens: &[(SyntaxKind, &str)]) -> Vec<(SyntaxKind, String)> {
    tokens
        .iter()
        .map(|(kind, text)| (*kind, (*text).to_owned()))
        .collect()
}

/// The tree of `source` built from `shape`, which spells out the events a parser would write, so
/// tests cover the tree and the views before the parser exists.
///
/// `(Kind` opens a node and `)` completes the innermost one; `(Kind)` is a node with no tokens.
/// Any other word takes the next token, which must have that text: `;` stands for a `Newline`,
/// `_` for any token, `<)>` for an empty `)` the lexer added, and `'('` and `')'` for brackets.
/// `)`s may follow a word directly, as in `(NameExpr a)`.
pub(crate) fn tree(source: &str, shape: &str) -> SyntaxTree {
    let mut parser = Parser::new(source, lex(source).expect("test scripts are small"));
    let mut open: Vec<(Marker, SyntaxKind)> = Vec::new();
    for word in shape.split_whitespace() {
        let Word {
            opens,
            text,
            closes,
        } = split_word(word);
        if let Some(name) = opens {
            let kind = node_kind(name).unwrap_or_else(|| panic!("{name} is a node kind"));
            open.push((parser.start().expect("tests don't get stuck"), kind));
        }
        if !text.is_empty() {
            take(&mut parser, source, text);
        }
        close(&mut parser, &mut open, closes);
    }
    assert!(open.is_empty(), "every node in {shape:?} is closed");
    parser.finish()
}

/// A word of a shape: the kind of node it opens, the text of the token it takes, and how many
/// nodes it closes after that.
struct Word<'a> {
    opens: Option<&'a str>,
    text: &'a str,
    closes: usize,
}

/// Splits a word of a shape into its parts.
fn split_word(word: &str) -> Word<'_> {
    if let Some(opened) = word
        .strip_prefix('(')
        .filter(|name| !name.starts_with('\''))
    {
        // A word like `(Kind)` or `(Kind))` also closes nodes.
        let name = opened.trim_end_matches(')');
        return Word {
            opens: Some(name),
            text: "",
            closes: opened.len().saturating_sub(name.len()),
        };
    }
    // A quoted bracket is three characters, and `)`s after it close nodes.
    let quoted = ["'('", "')'"]
        .into_iter()
        .find(|bracket| word.starts_with(bracket));
    let (text, rest) = if let Some(bracket) = quoted {
        (bracket.get(1..2).unwrap(), word.get(3..).unwrap())
    } else {
        let bare = word.trim_end_matches(')');
        (bare, word.get(bare.len()..).unwrap())
    };
    Word {
        opens: None,
        text,
        closes: rest.len(),
    }
}

/// Completes the `count` innermost open nodes.
fn close(parser: &mut Parser<'_>, open: &mut Vec<(Marker, SyntaxKind)>, count: usize) {
    for _ in 0..count {
        let (marker, kind) = open.pop().expect("a `)` closes an open node");
        marker.complete(parser, kind);
    }
}

/// Takes the next token, checking that its text is `expected`.
fn take(parser: &mut Parser<'_>, source: &str, expected: &str) {
    let token = parser
        .nth_token(0)
        .expect("tests don't get stuck")
        .unwrap_or_else(|| panic!("a token {expected:?} is left"));
    let text = token.span.text(source);
    let matches = match expected {
        "_" => true,
        ";" => token.kind == SyntaxKind::Newline,
        _ if expected.starts_with('<') && expected.len() > 2 => {
            text.is_empty()
                && token.kind.text() == expected.get(1..expected.len().saturating_sub(1))
        }
        _ => text == expected,
    };
    assert!(matches, "expected {expected:?}, found {text:?}");
    parser.bump();
}

/// The node kind called `name`.
fn node_kind(name: &str) -> Option<SyntaxKind> {
    NODE_KINDS
        .iter()
        .copied()
        .find(|kind| alloc::format!("{kind:?}") == name)
}

/// Checks what a tree promises (ADR 0015): [`check_tree_of_any_depth`]'s checks, and at most
/// [`MAX_TREE_DEPTH`] levels of nodes, the most the parser makes.
pub(crate) fn check_tree(tree: &SyntaxTree) {
    check_tree_of_any_depth(tree);
    assert!(
        depth(tree) <= MAX_TREE_DEPTH,
        "at most {MAX_TREE_DEPTH} levels in {:?}",
        tree.source()
    );
}

/// The most nodes on a path from the root down, the root included.
pub(crate) fn depth(tree: &SyntaxTree) -> usize {
    let mut depth: usize = 0;
    let mut deepest: usize = 0;
    tree.root()
        .walk(|step| {
            match step {
                Step::Enter(_) => {
                    depth = depth.saturating_add(1);
                    deepest = deepest.max(depth);
                }
                Step::Leave => depth = depth.saturating_sub(1),
                Step::Token(_) => {}
            }
            Ok::<(), ()>(())
        })
        .unwrap();
    deepest
}

/// Checks what every tree promises, whatever events built it, however deep (ADR 0015): one root
/// over every token, nodes in pre-order whose ranges nest, at most [`SyntaxTree::node_limit`]
/// nodes, errors in source order, and printing gives the source back.
pub(crate) fn check_tree_of_any_depth(tree: &SyntaxTree) {
    let source = tree.source();
    let nodes = tree.nodes();
    let tokens = u32::try_from(tree.tokens().len()).unwrap();
    let count = u32::try_from(nodes.len()).unwrap();
    let root = nodes.first().expect("a root");
    assert_eq!(
        (
            root.kind,
            root.first_token,
            root.end_token,
            root.subtree_end
        ),
        (SyntaxKind::Script, 0, tokens, count),
        "the root covers everything in {source:?}"
    );
    check_nodes(tree);
    let mut printed = String::new();
    tree.root()
        .walk(|step| {
            if let Step::Token(token) = step {
                printed.push_str(token.text());
            }
            Ok::<(), ()>(())
        })
        .unwrap();
    assert_eq!(printed, source, "walking the tree gives the source back");
    assert_eq!(
        tree.to_string(),
        source,
        "printing the tree gives the source back"
    );
    assert!(
        nodes.len() <= SyntaxTree::node_limit(tree.tokens().len()),
        "at most the node limit in {source:?}"
    );
    let starts: Vec<u32> = tree.errors().iter().map(|error| error.span.start).collect();
    assert!(starts.is_sorted(), "errors in source order in {source:?}");
}

/// Checks that each node of `tree` has a node kind and ranges inside the tree's, and that its
/// children are inside it, in order.
fn check_nodes(tree: &SyntaxTree) {
    let source = tree.source();
    let nodes = tree.nodes();
    let tokens = u32::try_from(tree.tokens().len()).unwrap();
    let count = u32::try_from(nodes.len()).unwrap();
    for (index, node) in nodes.iter().enumerate() {
        let id = u32::try_from(index).unwrap();
        assert!(node.kind.is_node(), "{node:?} has a node kind");
        assert!(
            node.first_token <= node.end_token && node.end_token <= tokens,
            "{node:?} has a range of tokens"
        );
        assert!(
            id < node.subtree_end && node.subtree_end <= count,
            "{node:?} has a range of nodes"
        );
        let parent = tree.node(NodeId::for_tests(id)).unwrap();
        let mut end = node.first_token;
        for child in parent.children() {
            let child_node = nodes[usize::try_from(child.id().get()).unwrap()];
            assert!(
                end <= child_node.first_token && child_node.end_token <= node.end_token,
                "{child:?} is inside {parent:?}, after its siblings, in {source:?}"
            );
            assert!(
                child_node.subtree_end <= node.subtree_end,
                "{child:?}'s descendants are {parent:?}'s"
            );
            end = child_node.end_token;
        }
    }
}

/// The text of the node under `view`, if there is one.
pub(crate) fn text<'a>(view: Option<impl AstNode<'a>>) -> Option<&'a str> {
    view.map(|found| found.syntax().text())
}

/// The kinds of the root's children and their texts.
pub(crate) fn children(tree: &SyntaxTree) -> Vec<(SyntaxKind, &str)> {
    tree.root()
        .children()
        .map(|child| (child.kind(), child.text()))
        .collect()
}

/// The spans of the tree's internal errors.
pub(crate) fn internal_errors(tree: &SyntaxTree) -> Vec<crate::span::Span> {
    tree.errors()
        .iter()
        .filter(|error| error.kind == crate::errors::SyntaxErrorKind::Internal)
        .map(|error| error.span)
        .collect()
}

/// The value of the script's first item, which is a `let`, as a `T`.
pub(crate) fn value_as<'a, T: AstNode<'a>>(built: &'a SyntaxTree) -> T {
    let script = Script::cast(built.root()).expect("the root is a script");
    let Some(Item::Stmt(Stmt::Let(decl))) = script.items().next() else {
        panic!("a `let` comes first");
    };
    let value = decl.value().expect("a value");
    T::cast(value.syntax()).unwrap_or_else(|| panic!("{value:?} isn't the view asked for"))
}

/// A small xorshift generator, so every run checks the same cases.
pub(crate) struct Random(pub(crate) u64);

impl Random {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0.wrapping_shl(13);
        self.0 ^= self.0.wrapping_shr(7);
        self.0 ^= self.0.wrapping_shl(17);
        self.0
    }

    /// A number from 0 to `bound`, `bound` left out.
    pub(crate) fn below(&mut self, bound: usize) -> usize {
        let divisor = u64::try_from(bound.max(1)).unwrap();
        usize::try_from(self.next().checked_rem(divisor).unwrap()).unwrap()
    }

    /// One of `items`.
    pub(crate) fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }

    /// A script of up to `most` fragments, chosen to hit the trivia rules: comments on lines of
    /// their own and after code, blank lines, brackets and texts.
    pub(crate) fn script(&mut self, most: usize) -> String {
        const FRAGMENTS: &[&str] = &[
            "chartscript 1\n",
            "\u{feff}",
            " ",
            "\n",
            "\r\n",
            "// c\n",
            " // after\n",
            "let ",
            "x",
            " = ",
            "+",
            "(",
            ")",
            "{",
            "}",
            "\"t {x:1}\"",
            "if ",
            "else ",
            "@",
            "1",
        ];
        let length = self.below(most);
        (0..length).map(|_| self.pick(FRAGMENTS)).collect()
    }
}

/// The source the parser tests read `code` in: after the version line and an indicator's header.
pub(crate) fn in_indicator(code: &str) -> String {
    alloc::format!("chartscript 1\nindicator \"t\"\n{code}")
}

/// `node` and what's under it in the form [`tree`] reads, trivia left out: `(Kind token …)`, with
/// `;` for a `Newline` and `<)>` for an empty `)` the lexer added.
pub(crate) fn shape_of(node: crate::tree::SyntaxNode<'_>) -> String {
    let mut parts: Vec<String> = Vec::new();
    for element in node.elements() {
        match element {
            crate::tree::Element::Node(child) => parts.push(shape_of(child)),
            crate::tree::Element::Token(token) if !token.kind().is_trivia() => {
                parts.push(token_shape(token));
            }
            crate::tree::Element::Token(_) => {}
        }
    }
    let kind = alloc::format!("{:?}", node.kind());
    if parts.is_empty() {
        alloc::format!("({kind})")
    } else {
        alloc::format!("({kind} {})", parts.join(" "))
    }
}

/// A token as [`shape_of`] shows it.
fn token_shape(token: crate::tree::SyntaxToken<'_>) -> String {
    if token.kind() == SyntaxKind::Newline {
        return ";".to_owned();
    }
    let text = token.text();
    if text.is_empty() {
        let missing = token.kind().text().unwrap_or("\"");
        return alloc::format!("<{missing}>");
    }
    text.to_owned()
}

/// The shapes of what the parser reads in `code` after the version line and the header, as
/// [`shape_of`] shows them, separated by spaces.
pub(crate) fn parsed(code: &str) -> String {
    let source = in_indicator(code);
    let tree = crate::parse(&source).expect("test scripts are small");
    check_tree(&tree);
    let shown: Vec<String> = tree
        .root()
        .elements()
        .filter_map(|element| match element {
            crate::tree::Element::Node(child) => Some(shape_of(child)),
            crate::tree::Element::Token(token) if !token.kind().is_trivia() => {
                Some(token_shape(token))
            }
            crate::tree::Element::Token(_) => None,
        })
        .skip(3)
        .collect();
    shown.join(" ")
}

/// The errors the parser reports in `code` after the version line and the header, as the text
/// each points at and its message.
pub(crate) fn parse_errors(code: &str) -> Vec<(String, String)> {
    let source = in_indicator(code);
    let tree = crate::parse(&source).expect("test scripts are small");
    check_tree(&tree);
    tree.errors()
        .iter()
        .map(|error| {
            let text = error.span.text(&source).to_owned();
            (text, error.message(&source).to_string())
        })
        .collect()
}

/// A case for [`check_parses`]: code, the shape [`parsed`] shows, and the errors
/// [`parse_errors`] gives.
pub(crate) type Case<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

/// Checks that each case's code, after the version line and an indicator's header, parses to its
/// shape with its errors, given as the text each points at and its full message.
pub(crate) fn check_parses(cases: &[Case<'_>]) {
    for (code, shape, errors) in cases {
        assert_eq!(parsed(code), *shape, "the tree of {code:?}");
        assert_eq!(parse_errors(code), owned(errors), "the errors of {code:?}");
    }
}

/// The shapes of a whole script's top-level nodes and tokens, as [`shape_of`] shows them.
pub(crate) fn parsed_script(source: &str) -> String {
    let tree = crate::parse(source).expect("test scripts are small");
    check_tree(&tree);
    let shown: Vec<String> = tree
        .root()
        .elements()
        .filter_map(|element| match element {
            crate::tree::Element::Node(child) => Some(shape_of(child)),
            crate::tree::Element::Token(token) if !token.kind().is_trivia() => {
                Some(token_shape(token))
            }
            crate::tree::Element::Token(_) => None,
        })
        .collect();
    shown.join(" ")
}

/// The errors of a whole script, as the text each points at and its message.
pub(crate) fn script_errors(source: &str) -> Vec<(String, String)> {
    let tree = crate::parse(source).expect("test scripts are small");
    tree.errors()
        .iter()
        .map(|error| {
            let text = error.span.text(source).to_owned();
            (text, error.message(source).to_string())
        })
        .collect()
}

/// Checks that each case's whole script parses to its shape with its errors, as
/// [`check_parses`] does for code after a header.
pub(crate) fn check_scripts(cases: &[Case<'_>]) {
    for (source, shape, errors) in cases {
        assert_eq!(parsed_script(source), *shape, "the tree of {source:?}");
        assert_eq!(
            script_errors(source),
            owned(errors),
            "the errors of {source:?}"
        );
    }
}
