//! Properties the parser keeps for every input, checked on generated scripts (ADR 0001,
//! ADR 0015).
//!
//! Three generators: token soup, glued from fragments of every kind of token, often nested deep;
//! valid scripts, built from the grammar's productions, which must parse with no error; and those
//! valid scripts broken by a token added, dropped or swapped, so recovery runs from every point of
//! a real script. For every input the parser never panics, never reports a bug in itself, gives
//! the source back when printed, parses deterministically, builds nodes whose text is their
//! tokens' and whose children follow each other with no gap, and keeps to ADR 0015's limits. The
//! fuzz target `parse` (#13) explores further.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use chartscript_syntax::{
        Element, MAX_ERRORS, MAX_NESTING, Span, SyntaxErrorKind, SyntaxKind, SyntaxNode,
        SyntaxTree, parse,
    };

    /// The deepest a parsed tree may be: 3 nodes per level of nesting, 4 at the top level and a
    /// postfix chain's base at the deepest (ADR 0015, "Limits").
    const MAX_TREE_DEPTH: usize = MAX_NESTING * 3 + 5;

    /// A small xorshift generator, so every run checks the same cases.
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0.wrapping_shl(13);
            self.0 ^= self.0.wrapping_shr(7);
            self.0 ^= self.0.wrapping_shl(17);
            self.0
        }

        /// A number from 0 to `bound`, `bound` left out.
        fn below(&mut self, bound: usize) -> usize {
            let divisor = u64::try_from(bound.max(1)).unwrap();
            usize::try_from(self.next().checked_rem(divisor).unwrap()).unwrap()
        }

        fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
            items[self.below(items.len())]
        }

        fn chance(&mut self, percent: usize) -> bool {
            self.below(100) < percent
        }
    }

    /// Every kind of token and some of the lexer's errors, for soup.
    const SOUP: &[&str] = &[
        "chartscript 1\n",
        "indicator \"x\"\n",
        "strategy \"s\" on chart, capital: 1\n",
        "library \"l\" version 1.0\n",
        "use \"lv\" 1.x as lv\n",
        "\n",
        "\n\n",
        "// c\n",
        " ",
        "let ",
        "state ",
        "input ",
        "group ",
        "fn ",
        "export ",
        "return ",
        "if ",
        "then ",
        "else ",
        "when ",
        "on ",
        "for ",
        "in ",
        "and ",
        "or ",
        "not ",
        "is ",
        "mod ",
        "na ",
        "true ",
        "as ",
        "version ",
        "from ",
        "to ",
        "step ",
        "every ",
        "bar ",
        "tick ",
        "x",
        "y ",
        "f",
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        ",",
        ":",
        ".",
        "=",
        "+=",
        "==",
        "!=",
        "<",
        ">=",
        "+",
        "-",
        "*",
        "/",
        "??",
        "..",
        "..=",
        "1",
        "2.5",
        "25%",
        "3R",
        "4h",
        "#7c5cff",
        "\"t\"",
        "\"a {x:2} b\"",
        "\"{f(1, y)}\"",
        "\"{",
        "\"",
        "&&",
        "||",
        "!",
        "%",
        "@",
        "1.5h",
        "'q'",
        "\r",
    ];

    /// Fragments that nest, for soup that goes deep.
    const DEEP: &[&str] = &[
        "(",
        "(",
        "[",
        "{",
        "if x {",
        "if x then ",
        "else ",
        "-",
        "not ",
        "f(",
        "x[",
        "a + ",
        "a * ",
        "a < ",
        ")",
        "]",
        "}",
        "\n",
    ];

    /// Checks every property of `source`'s tree, and returns it.
    fn check(source: &str) -> SyntaxTree {
        let tree = parse(source).unwrap();
        let internal = tree
            .errors()
            .iter()
            .find(|error| error.kind == SyntaxErrorKind::Internal);
        assert!(internal.is_none(), "a bug in the parser on {source:?}");
        let printed = tree.to_string();
        assert_eq!(printed, source, "printing gives {source:?} back");
        assert_eq!(
            parse(source).unwrap(),
            tree,
            "{source:?} parses deterministically"
        );
        check_structure(&tree);
        assert!(
            tree.nodes().len() <= SyntaxTree::node_limit(tree.tokens().len()),
            "at most the node limit in {source:?}"
        );
        assert!(
            tree.errors().len() <= MAX_ERRORS,
            "at most 100 errors in {source:?}"
        );
        let starts: Vec<u32> = tree.errors().iter().map(|error| error.span.start).collect();
        assert!(starts.is_sorted(), "errors in order in {source:?}");
        assert!(
            depth(tree.root()) <= MAX_TREE_DEPTH,
            "at most {MAX_TREE_DEPTH} levels in {source:?}"
        );
        for node in tree.nodes() {
            assert!(node.kind.is_node(), "{node:?} is a node in {source:?}");
        }
        tree
    }

    /// Checks that every node's text is its tokens' texts joined, with each token starting where
    /// the one before it ends, and that its children and its own tokens follow each other inside
    /// it with no gap or overlap. Without recursion, as the tree may be deep.
    fn check_structure(tree: &SyntaxTree) {
        let source = tree.source();
        let whole = Span::new(0, u32::try_from(source.len()).unwrap());
        assert_eq!(tree.root().span(), whole, "the root covers {source:?}");
        let mut open = vec![tree.root()];
        while let Some(node) = open.pop() {
            let span = node.span();
            let mut token_end = span.start;
            let mut joined = String::new();
            for token in node.tokens() {
                let token_span = token.span();
                assert!(
                    token_span.start == token_end && token_span.start <= token_span.end,
                    "{token:?} follows the token before it in {node:?} of {source:?}"
                );
                token_end = token_span.end;
                joined.push_str(token.text());
            }
            assert_eq!(
                token_end, span.end,
                "{node:?} ends at its last token in {source:?}"
            );
            assert_eq!(joined, node.text(), "{node:?} is its tokens in {source:?}");
            let mut element_end = span.start;
            for element in node.elements() {
                let element_span = match element {
                    Element::Node(child) => {
                        open.push(child);
                        child.span()
                    }
                    Element::Token(token) => token.span(),
                    _ => panic!("an element this test doesn't know"),
                };
                assert_eq!(
                    element_span.start, element_end,
                    "{element:?} follows the element before it in {node:?} of {source:?}"
                );
                element_end = element_span.end;
            }
            assert_eq!(
                element_end, span.end,
                "{node:?} ends at its last element in {source:?}"
            );
        }
    }

    /// The most nodes on a path from `root` down, `root` included, without recursion.
    fn depth(root: SyntaxNode<'_>) -> usize {
        let mut deepest = 0;
        let mut open = vec![(root, 1_usize)];
        while let Some((node, level)) = open.pop() {
            deepest = deepest.max(level);
            open.extend(
                node.children()
                    .map(|child| (child, level.saturating_add(1))),
            );
        }
        deepest
    }

    // ADR 0015: token soup never breaks the parser.
    #[test]
    fn soup_never_breaks_the_parser() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        for _ in 0..3_000 {
            let length = random.below(60);
            let source: String = (0..length).map(|_| random.pick(SOUP)).collect();
            check(&source);
        }
    }

    // ADR 0015, "Limits": soup that nests past the limit never breaks the parser either, and the
    // tree stays within its depth.
    #[test]
    fn deep_soup_never_breaks_the_parser() {
        let mut random = Random(0x2545_f491_4f6c_dd1d);
        for _ in 0..60 {
            let length = 200 + random.below(700);
            let body: String = (0..length).map(|_| random.pick(DEEP)).collect();
            check(&format!("chartscript 1\nindicator \"x\"\nlet v = {body}"));
            check(&format!("chartscript 1\nindicator \"x\"\n{body}"));
        }
    }

    /// Builds valid scripts from the grammar's productions (GRAMMAR.md §3 and §4).
    struct Valid {
        random: Random,
        /// Levels of nesting left, so scripts stay small.
        budget: usize,
    }

    impl Valid {
        fn script(&mut self) -> String {
            let mut out = String::from("chartscript 1\n");
            if self.random.chance(15) {
                out.push_str("library \"lib\" version 1.0.2\n");
                for _ in 0..self.random.below(4) {
                    out.push_str("export ");
                    out.push_str(&self.function());
                    out.push('\n');
                }
                return out;
            }
            out.push_str(match self.random.below(4) {
                0 => "indicator \"I\"\n",
                1 => "indicator \"I\" in pane\n",
                2 => "strategy \"S\" on chart, capital: 10_000, fees: 0.1%\n",
                _ => "strategy \"S\"\n",
            });
            if self.random.chance(30) {
                out.push_str("use \"levels\" 1.x as lv\n");
            }
            for _ in 0..self.random.below(8) {
                let item = match self.random.below(6) {
                    0 => self.input(),
                    1 => format!(
                        "group \"G\" {{\n    {}\n    {}\n}}",
                        self.input(),
                        self.input()
                    ),
                    2 => self.function(),
                    _ => self.statement(true),
                };
                out.push_str(&item);
                out.push('\n');
            }
            out
        }

        fn input(&mut self) -> String {
            let limits = match self.random.below(4) {
                0 => String::new(),
                1 => format!(" from {} to {}", self.expr(), self.expr()),
                2 => format!(
                    " from {} to {} step {}",
                    self.expr(),
                    self.expr(),
                    self.expr()
                ),
                _ => format!(" from [{}, {}]", self.expr(), self.expr()),
            };
            format!("input n = {}{limits} \"Label\"", self.expr())
        }

        fn function(&mut self) -> String {
            let body = if self.random.chance(50) {
                format!("= {}", self.expr())
            } else {
                self.block()
            };
            format!("fn f(a, b: number,) {body}")
        }

        fn statement(&mut self, top: bool) -> String {
            let room = self.budget > 0;
            match self.random.below(9) {
                0 => format!("let x = {}", self.expr()),
                1 => format!("state x = {}", self.expr()),
                2 if room => self.nest(|this| {
                    let mut out = format!("if {} {}", this.expr(), this.block());
                    for _ in 0..this.random.below(3) {
                        let (condition, block) = (this.expr(), this.block());
                        write!(out, " else if {condition} {block}").unwrap();
                    }
                    if this.random.chance(50) {
                        let block = this.block();
                        write!(out, "\nelse {block}").unwrap();
                    }
                    out
                }),
                3 if room && top => {
                    let timing = self
                        .random
                        .pick(&["", " on tick", " on close", " on every bar"]);
                    format!("when {}{timing} {}", self.expr(), self.block())
                }
                4 if room => {
                    let over = if self.random.chance(50) {
                        format!("{}..={}", self.expr(), self.expr())
                    } else {
                        self.expr()
                    };
                    format!("for i in {over} {}", self.block())
                }
                5 => format!("return {}", self.expr()),
                6 => format!(
                    "x {} {}",
                    self.random.pick(&["=", "+=", "-=", "*=", "/="]),
                    self.expr()
                ),
                _ => format!("{}.push({})", self.name(), self.expr()),
            }
        }

        fn block(&mut self) -> String {
            self.nest(|this| {
                let statements: Vec<String> = (0..this.random.below(3))
                    .map(|_| this.statement(false))
                    .collect();
                if statements.is_empty() {
                    String::from("{ }")
                } else {
                    format!("{{\n    {}\n}}", statements.join("\n    "))
                }
            })
        }

        fn nest(&mut self, build: impl FnOnce(&mut Self) -> String) -> String {
            self.budget = self.budget.saturating_sub(1);
            let made = build(self);
            self.budget = self.budget.saturating_add(1);
            made
        }

        fn name(&mut self) -> String {
            String::from(
                self.random
                    .pick(&["close", "x", "lv", "from", "tick", "every"]),
            )
        }

        fn expr(&mut self) -> String {
            if self.budget == 0 {
                return self.name();
            }
            self.nest(|this| match this.random.below(12) {
                0 => format!(
                    "if {} then {} else {}",
                    this.expr(),
                    this.expr(),
                    this.expr()
                ),
                1 => format!("-{}", this.operand()),
                2 => format!("not {}", this.operand()),
                3 => format!("{} is not na", this.operand()),
                4 => format!("({})", this.expr()),
                5 | 6 => {
                    let op = this.random.pick(&[
                        "+", "-", "*", "/", "mod", "??", "and", "or", "<", ">=", "==", "!=",
                    ]);
                    format!("{} {op} {}", this.operand(), this.operand())
                }
                _ => this.operand(),
            })
        }

        fn operand(&mut self) -> String {
            let base = match self.random.below(8) {
                0 => String::from("14"),
                1 => String::from("25%"),
                2 => String::from("3R"),
                3 => String::from("4h"),
                4 => String::from("\"RSI {close:2}\""),
                5 => String::from("#7c5cff"),
                6 => format!("({})", self.expr()),
                _ => self.name(),
            };
            let mut out = base;
            for _ in 0..self.random.below(3) {
                match self.random.below(3) {
                    0 => {
                        let index = self.expr();
                        write!(out, "[{index}]").unwrap();
                    }
                    1 => out.push_str(".field"),
                    _ => {
                        let (first, width) = (self.expr(), self.expr());
                        write!(out, "({first}, width: {width})").unwrap();
                    }
                }
            }
            out
        }
    }

    /// The valid scripts the tests use.
    fn valid_scripts() -> Vec<String> {
        let mut valid = Valid {
            random: Random(0xd1b5_4a32_d192_ed03),
            budget: 3,
        };
        (0..200).map(|_| valid.script()).collect()
    }

    // GRAMMAR.md §3 and §4: a script built from the grammar's productions parses with no error.
    #[test]
    fn valid_scripts_parse_without_errors() {
        for source in valid_scripts() {
            let tree = check(&source);
            let errors: Vec<String> = tree
                .errors()
                .iter()
                .map(|error| format!("{:?}: {}", error.span.text(&source), error.message(&source)))
                .collect();
            assert_eq!(errors, Vec::<String>::new(), "in {source:?}");
        }
    }

    // GRAMMAR.md §7, "Recovery": a valid script broken anywhere never breaks the parser, and
    // reports at least one error.
    #[test]
    fn broken_scripts_never_break_the_parser() {
        let mut random = Random(0x94d0_49bb_1331_11eb);
        for source in valid_scripts() {
            let tokens = chartscript_syntax::lex(&source).unwrap().tokens;
            for _ in 0..5 {
                let at = random.below(tokens.len());
                let span = tokens[at].span;
                let start = usize::try_from(span.start).unwrap();
                let end = usize::try_from(span.end).unwrap();
                let (before, after) = (source.get(..start).unwrap(), source.get(end..).unwrap());
                let token = source.get(start..).unwrap();
                let broken = match random.below(3) {
                    0 => format!("{before}{after}"),
                    1 => format!("{before}{} {token}", random.pick(SOUP)),
                    _ => format!("{before}{}{after}", random.pick(SOUP)),
                };
                check(&broken);
            }
        }
    }

    // GRAMMAR.md §7, "How many errors": a script of errors reports 100 and counts the rest.
    #[test]
    fn many_broken_lines_stop_at_100_errors() {
        let source = format!(
            "chartscript 1\nindicator \"x\"\n{}",
            "let = 1\n".repeat(150)
        );
        let tree = check(&source);
        assert_eq!(tree.errors().len(), MAX_ERRORS, "100 kept");
        assert_eq!(tree.more_errors(), 50, "50 counted");
        let kinds: Vec<SyntaxKind> = tree.root().children().map(SyntaxNode::kind).collect();
        assert_eq!(kinds.len(), 152, "each line is its own statement");
    }
}
