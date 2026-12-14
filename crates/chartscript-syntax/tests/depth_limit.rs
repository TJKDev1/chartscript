//! A script at the nesting limit, built from each kind of level, parses within the plugin's stack,
//! and one level more is an error (GRAMMAR.md §7, "Limits"; ADR 0015, "Limits").
//!
//! On WASM the tests run in `PLUGIN_STACK_SIZE` bytes of stack, the stack the plugin is linked
//! with (`scripts/check-no-std.sh --wasm-tests`). Elsewhere each script is parsed on a thread with
//! that much stack. Each test also walks the tree by recursion, as later passes may, to show the
//! tree's depth fits in the same stack. The checker walks the tree with a stack of its own, and
//! `chartscript-check/tests/limits.rs` runs it on scripts at the limit in the same stack.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_syntax::{MAX_NESTING, PLUGIN_STACK_SIZE, SyntaxNode, SyntaxTree, parse};

    /// The deepest a parsed tree may be: 3 nodes per level of nesting, 4 at the top level and a
    /// postfix chain's base at the deepest (ADR 0015, "Limits").
    const MAX_TREE_DEPTH: usize = MAX_NESTING * 3 + 5;

    /// Runs `work` in a stack of `PLUGIN_STACK_SIZE` bytes: the program's own on WASM, which the
    /// tests are linked with, and a thread's elsewhere.
    fn in_plugin_stack<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        if cfg!(target_family = "wasm") {
            return work();
        }
        std::thread::Builder::new()
            .stack_size(PLUGIN_STACK_SIZE)
            .spawn(work)
            .unwrap()
            .join()
            .unwrap()
    }

    /// The deepest path from `node` down, `node` included, found by recursion, as a later pass
    /// walks the tree.
    fn depth_by_recursion(node: SyntaxNode<'_>) -> usize {
        node.children()
            .map(depth_by_recursion)
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    }

    /// What parsing a script found: its errors, as text and message, and its tree's depth.
    #[derive(Debug, PartialEq, Eq)]
    struct Parsed {
        errors: Vec<(String, String)>,
        depth: usize,
    }

    /// Parses `code` after a version line and a header, in the plugin's stack.
    fn parse_in_plugin_stack(code: &str) -> Parsed {
        parse_script_in_plugin_stack(format!("chartscript 1\nindicator \"deep\"\n{code}\n"))
    }

    /// Parses a whole script, `source`, in the plugin's stack.
    fn parse_script_in_plugin_stack(source: String) -> Parsed {
        in_plugin_stack(move || {
            let tree: SyntaxTree = parse(&source).unwrap();
            assert_eq!(tree.to_string(), source, "printing gives the source back");
            let errors = tree
                .errors()
                .iter()
                .map(|error| {
                    let text = error.span.text(&source).to_owned();
                    (text, error.message(&source).to_string())
                })
                .collect();
            Parsed {
                errors,
                depth: depth_by_recursion(tree.root()),
            }
        })
    }

    /// The error for a level past the limit in an expression.
    fn too_deep_in_expression(at: &str) -> Vec<(String, String)> {
        let message = "this nests more than 256 levels deep; move part of it into a `let`";
        vec![(at.to_owned(), message.to_owned())]
    }

    /// The error for a level past the limit in blocks.
    fn too_deep_in_blocks(at: &str) -> Vec<(String, String)> {
        let message = "this nests more than 256 levels deep; move part of it into a function";
        vec![(at.to_owned(), message.to_owned())]
    }

    /// Checks a script of `levels(256)` parses with no error within the tree's depth, and one of
    /// `levels(257)` reports `too_deep`. Returns the depth of the tree at the limit.
    fn check_kind(levels: impl Fn(usize) -> String, too_deep: &[(String, String)]) -> usize {
        check_scripts(
            |n| format!("chartscript 1\nindicator \"deep\"\n{}\n", levels(n)),
            too_deep,
        )
    }

    /// Checks a whole script of `levels(256)`, as [`check_kind`] does for code after a header.
    fn check_scripts(levels: impl Fn(usize) -> String, too_deep: &[(String, String)]) -> usize {
        let at_limit = parse_script_in_plugin_stack(levels(MAX_NESTING));
        assert_eq!(at_limit.errors, [], "256 levels are allowed");
        assert!(
            at_limit.depth <= MAX_TREE_DEPTH,
            "{} levels of nodes",
            at_limit.depth
        );
        let past = parse_script_in_plugin_stack(levels(MAX_NESTING + 1));
        assert_eq!(past.errors, too_deep, "257 levels aren't");
        assert!(
            past.depth <= MAX_TREE_DEPTH,
            "{} levels of nodes",
            past.depth
        );
        at_limit.depth
    }

    /// `n` levels of calls around a field, `f(f(…a.b…))`: the deepest level holds a postfix
    /// chain's base, a node below the level's own three.
    fn calls_around_a_field(n: usize) -> String {
        format!("{}a.b{}", "f(".repeat(n), ")".repeat(n))
    }

    // GRAMMAR.md §7, "Limits": an input's default, bounds and step are parts of a top-level item,
    // the deepest place level 0 holds, and a field at the deepest level adds its base: so these
    // reach the tree's whole depth, 3 × 256 + 5 (ADR 0015, "Limits").
    #[test]
    fn input_parts() {
        for part in [
            "input x = {} \"L\"",
            "input x = 1 from {} to 2 \"L\"",
            "input x = 1 from 0 to {} \"L\"",
            "input x = 1 step {} \"L\"",
        ] {
            let depth = check_kind(
                |n| part.replace("{}", &calls_around_a_field(n)),
                &too_deep_in_expression("("),
            );
            assert_eq!(depth, MAX_TREE_DEPTH, "the deepest tree, for {part}");
        }
    }

    // GRAMMAR.md §7, "Limits": a strategy's option is a part of the header, as deep as an input's.
    #[test]
    fn header_arguments() {
        let depth = check_scripts(
            |n| {
                format!(
                    "chartscript 1\nstrategy \"deep\", capital: {}\n",
                    calls_around_a_field(n)
                )
            },
            &too_deep_in_expression("("),
        );
        assert_eq!(depth, MAX_TREE_DEPTH, "the deepest tree");
    }

    // GRAMMAR.md §7, "Limits": a `{…}` in text is a level, in a statement, an input's default or
    // label, and a header's title or option.
    #[test]
    fn interpolations() {
        let inside = |n: usize| format!("\"{{{}}}\"", calls_around_a_field(n - 1));
        check_kind(
            |n| format!("let x = {}", inside(n)),
            &too_deep_in_expression("("),
        );
        check_kind(
            |n| format!("input x = {} \"L\"", inside(n)),
            &too_deep_in_expression("("),
        );
        check_kind(
            |n| format!("input x = 1 {}", inside(n)),
            &too_deep_in_expression("("),
        );
        check_scripts(
            |n| format!("chartscript 1\nindicator {}\n", inside(n)),
            &too_deep_in_expression("("),
        );
        check_scripts(
            |n| format!("chartscript 1\nstrategy \"s\", capital: {}\n", inside(n)),
            &too_deep_in_expression("("),
        );
    }

    // GRAMMAR.md §7, "Limits": an input's choices are in brackets, a level.
    #[test]
    fn choices() {
        check_kind(
            |n| format!("input x = 1 from [{}] \"L\"", calls_around_a_field(n - 1)),
            &too_deep_in_expression("("),
        );
    }

    // GRAMMAR.md §7, "Limits": a group's braces are a level, like a block's.
    #[test]
    fn group_braces() {
        check_kind(
            |n| {
                format!(
                    "group \"G\" {{\ninput x = {} \"L\"\n}}",
                    calls_around_a_field(n - 1)
                )
            },
            &too_deep_in_expression("("),
        );
    }

    // GRAMMAR.md §7, "Limits": a pair of brackets is a level.
    #[test]
    fn brackets() {
        check_kind(
            |n| format!("let x = {}1{}", "(".repeat(n), ")".repeat(n)),
            &too_deep_in_expression("("),
        );
    }

    // GRAMMAR.md §7, "Limits": an index's brackets are a level.
    #[test]
    fn indexes() {
        check_kind(
            |n| format!("let x = {}1{}", "a[".repeat(n), "]".repeat(n)),
            &too_deep_in_expression("["),
        );
    }

    // GRAMMAR.md §7, "Limits": a call's arguments are a level.
    #[test]
    fn calls() {
        check_kind(
            |n| format!("plot({}1{}, \"x\")", "f(".repeat(n - 1), ")".repeat(n - 1)),
            &too_deep_in_expression("("),
        );
    }

    // GRAMMAR.md §7, "Limits": each `-` in front of a value is a level.
    #[test]
    fn negations() {
        check_kind(
            |n| format!("let x = {}1", "-".repeat(n)),
            &too_deep_in_expression("-"),
        );
    }

    // GRAMMAR.md §7, "Limits": each `not` in front of a value is a level.
    #[test]
    fn nots() {
        check_kind(
            |n| format!("let x = {}a", "not ".repeat(n)),
            &too_deep_in_expression("not"),
        );
    }

    // GRAMMAR.md §7, "Limits": an `if` expression is a level.
    #[test]
    fn if_expressions() {
        check_kind(
            |n| format!("let x = {}b{}", "if a then ".repeat(n), " else c".repeat(n)),
            &too_deep_in_expression("if"),
        );
    }

    // GRAMMAR.md §7, "Limits": a chain of operators is a level, and so is a pair of brackets.
    #[test]
    fn chains_in_brackets() {
        check_kind(
            |n| {
                let pairs = n.checked_div(2).unwrap();
                let extra = if n % 2 == 1 { "-" } else { "" };
                format!(
                    "let x = {}{extra}1{}",
                    "(a + ".repeat(pairs),
                    ")".repeat(pairs)
                )
            },
            &too_deep_in_expression("-"),
        );
    }

    // GRAMMAR.md §7, "Limits": a chain is a level for its first operand too, which the parser
    // reads before it sees the chain. Past the limit, the error is at the first token too deep.
    #[test]
    fn chains_around_their_first_operand() {
        check_kind(
            |n| {
                let pairs = n.checked_div(2).unwrap();
                let outer = if n % 2 == 1 { " * 2" } else { "" };
                let inner = format!("{}1{}", "(".repeat(pairs), " + 1)".repeat(pairs));
                format!("let x = {inner}{outer}")
            },
            &too_deep_in_expression("1"),
        );
    }

    // GRAMMAR.md §7, "Limits": a block is a level.
    #[test]
    fn blocks() {
        check_kind(
            |n| format!("{}x = 1{}", "for i in a {\n".repeat(n), "\n}".repeat(n)),
            &too_deep_in_blocks("{"),
        );
    }

    // GRAMMAR.md §7, "Limits": an `if` statement is a level, and its block another.
    #[test]
    fn if_statements() {
        check_kind(
            |n| {
                let ifs = n.checked_div(2).unwrap();
                let extra = if n % 2 == 1 { "if a { }" } else { "x = 1" };
                format!("{}{extra}{}", "if a {\n".repeat(ifs), "\n}".repeat(ifs))
            },
            &too_deep_in_blocks("if"),
        );
    }

    // GRAMMAR.md §7, "Limits": every kind of level, mixed, so the deepest of them in each pass
    // is covered.
    #[test]
    fn every_kind_mixed() {
        // Each piece opens levels, and leaves a place where any expression, or for the first two
        // any statement, can go.
        let pieces: [(&str, &str, usize); 9] = [
            ("if a {\n", "\n}", 2),
            ("for i in a {\n", "\n}", 1),
            ("f(", ")", 1),
            ("(", ")", 1),
            ("-(", ")", 2),
            ("not ", "", 1),
            ("a[", "]", 1),
            ("if a then ", " else b", 1),
            ("(a + (", "))", 3),
        ];
        let mut opened: Vec<(&str, &str)> = Vec::new();
        let mut levels = 0;
        // Blocks only go before the first expression, which a call opens.
        let mut in_expression = false;
        for index in 0..10 * MAX_NESTING {
            let (open, close, adds) = pieces[index % pieces.len()];
            let is_block = open.ends_with('\n');
            if levels + adds > MAX_NESTING {
                continue;
            }
            if is_block && in_expression {
                continue;
            }
            if !is_block && !in_expression {
                in_expression = true;
                opened.push(("plot(", ", \"x\")"));
                levels += 1;
                continue;
            }
            levels += adds;
            opened.push((open, close));
        }
        assert_eq!(levels, MAX_NESTING, "at the limit");
        let mut code: String = opened.iter().map(|(open, _)| *open).collect();
        code.push('1');
        code.extend(opened.iter().rev().map(|(_, close)| *close));
        let parsed = parse_in_plugin_stack(&code);
        assert_eq!(parsed.errors, [], "256 levels are allowed");
        assert!(
            parsed.depth <= MAX_TREE_DEPTH,
            "{} levels of nodes",
            parsed.depth
        );
    }

    // ADR 0015, "Limits": the WASM tests run in the plugin's stack, which the script that runs
    // them sets.
    #[test]
    fn the_wasm_tests_get_the_plugins_stack() {
        let script = include_str!("../../../scripts/check-no-std.sh");
        let flag = format!("-zstack-size={PLUGIN_STACK_SIZE}");
        assert!(script.contains(&flag), "check-no-std.sh links with {flag}");
    }

    // GRAMMAR.md §7, "Limits": a script far past the limit reports it once.
    #[test]
    fn one_error_however_deep() {
        let deep = 10_000;
        let code = format!("let x = {}1{}", "(".repeat(deep), ")".repeat(deep));
        let parsed = parse_in_plugin_stack(&code);
        assert_eq!(parsed.errors, too_deep_in_expression("("), "one error");
    }
}
