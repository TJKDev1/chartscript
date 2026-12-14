//! The checker on hostile scripts: as large as a script may be, as deep as it may nest, and with
//! names as long as fit (ADR 0001, "Hostile input"; GRAMMAR.md §7, "Limits").
//!
//! Each finishes in time linear in the script, give or take a logarithm, and the deep ones run in
//! `PLUGIN_STACK_SIZE` bytes of stack, the stack the plugin is linked with: the program's own on
//! WASM (`scripts/check-no-std.sh --wasm-tests`), and a thread's elsewhere.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use chartscript_check::{CheckErrorKind, Names, resolve_names};
    use chartscript_syntax::{MAX_NESTING, MAX_SCRIPT_BYTES, PLUGIN_STACK_SIZE, parse};

    /// Runs `work` in a stack of `PLUGIN_STACK_SIZE` bytes.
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

    /// The names of `code` after a version line and a header, with its syntax errors, as the
    /// text each points at.
    fn resolve_in_plugin_stack(code: String) -> (Vec<String>, Names, String) {
        in_plugin_stack(move || {
            let source = format!("chartscript 1\nindicator \"deep\"\n{code}\n");
            let tree = parse(&source).unwrap();
            let syntax = tree
                .errors()
                .iter()
                .map(|error| error.span.text(&source).to_owned())
                .collect();
            let names = resolve_names(&tree);
            (syntax, names, source)
        })
    }

    /// The text each error points at.
    fn error_texts(names: &Names, source: &str) -> Vec<String> {
        names
            .errors()
            .iter()
            .map(|error| error.span.text(source).to_owned())
            .collect()
    }

    // GRAMMAR.md §7, "Limits": blocks at the limit, each declaring a name, with a use of all of
    // them and an unknown name at the bottom, which looks through every scope for a suggestion.
    // The sum is a level of its own, so 255 loops and the sum reach 256.
    #[test]
    fn blocks_at_the_limit() {
        let loops = MAX_NESTING - 1;
        let mut code = String::new();
        for level in 0..loops {
            writeln!(code, "for v{level} in 0..2 {{").unwrap();
        }
        let sum: Vec<String> = (0..loops).map(|level| format!("v{level}")).collect();
        writeln!(code, "let all_of_them = {}", sum.join(" + ")).unwrap();
        code.push_str("let near = v100x\n");
        code.push_str(&"}\n".repeat(loops));
        let (syntax, names, source) = resolve_in_plugin_stack(code);
        assert_eq!(syntax, Vec::<String>::new(), "256 levels are allowed");
        assert_eq!(
            error_texts(&names, &source),
            ["v100x"],
            "only the unknown name"
        );
        assert_eq!(
            names.errors()[0].kind,
            CheckErrorKind::UnknownName {
                suggestion: Some(String::from("v100"))
            },
            "found 154 scopes up"
        );
        assert_eq!(
            names.declarations().len(),
            loops + 2,
            "each loop and the `let`s"
        );
    }

    // GRAMMAR.md §7, "Limits": blocks past the limit give the parser's error, and the checker
    // skips the statement that holds it.
    #[test]
    fn blocks_past_the_limit() {
        let levels = MAX_NESTING * 4;
        let code = format!(
            "{}x = nope{}",
            "if a {\n".repeat(levels),
            "\n}".repeat(levels)
        );
        let (syntax, names, _) = resolve_in_plugin_stack(format!("let a = true\n{code}"));
        assert_eq!(syntax.len(), 1, "one syntax error");
        assert_eq!(names.errors(), [], "no knock-on error");
    }

    // GRAMMAR.md §7, "Limits": an expression at the limit, every level holding a name.
    #[test]
    fn expressions_at_the_limit() {
        let code = format!(
            "fn f(a) = a\nlet x = 1\nlet y = {}x.field{}",
            "f(x + ".repeat(MAX_NESTING.checked_div(2).unwrap()),
            ")".repeat(MAX_NESTING.checked_div(2).unwrap())
        );
        let (syntax, names, source) = resolve_in_plugin_stack(code);
        assert_eq!(syntax, Vec::<String>::new(), "256 levels are allowed");
        assert_eq!(
            error_texts(&names, &source),
            Vec::<String>::new(),
            "every name resolves"
        );
        assert_eq!(
            names.uses().len(),
            1 + MAX_NESTING + 1,
            "`a`, `f` and `x` each level"
        );
    }

    // GRAMMAR.md §7, "Limits": a function's body at the limit, reading the script's `let` at the
    // bottom.
    #[test]
    fn a_function_at_the_limit() {
        let ifs = MAX_NESTING.checked_div(2).unwrap();
        let code = format!(
            "let outside = 1\nfn f(a) {{\n{}return outside{}\n    return a\n}}",
            "if a > 0 {\n".repeat(ifs - 1),
            "\n}".repeat(ifs - 1)
        );
        let (syntax, names, source) = resolve_in_plugin_stack(code);
        assert_eq!(syntax, Vec::<String>::new(), "within the limit");
        let messages: Vec<String> = names
            .errors()
            .iter()
            .map(|error| error.message(&source).to_string())
            .collect();
        assert_eq!(
            messages,
            [
                "`outside` is the script's `let`, which a function can't read; pass it in as a \
              parameter"
            ],
            "found from the bottom"
        );
    }

    /// `count` declarations, each reading the one before, as large as fits in `bytes`.
    fn declarations(bytes: usize) -> (String, usize) {
        let mut code = String::from("let d0 = 1\n");
        let mut count = 1_usize;
        while code.len() < bytes {
            writeln!(
                code,
                "let d{count} = d{} + 1",
                count.checked_sub(1).unwrap()
            )
            .unwrap();
            count = count.saturating_add(1);
        }
        (code, count)
    }

    // ADR 0001, "Hostile input": a script of 1 MiB of declarations resolves in one pass.
    #[test]
    fn a_mebibyte_of_declarations() {
        let (mut code, count) = declarations(MAX_SCRIPT_BYTES - 1_000);
        let last = count - 1;
        writeln!(code, "plot(d1x + d{last}x, \"P\")").unwrap();
        let source = format!("chartscript 1\nindicator \"x\"\n{code}");
        assert!(source.len() <= MAX_SCRIPT_BYTES, "within the limit");
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors(), [], "parses");
        let names = resolve_names(&tree);
        assert_eq!(names.declarations().len(), count, "every declaration");
        let last_unknown = format!("d{last}x");
        assert_eq!(
            error_texts(&names, &source),
            ["d1x", last_unknown.as_str()],
            "the unknown names"
        );
        // `d1` is thousands of declarations above, past the nearest 500.
        let kinds: Vec<&CheckErrorKind> = names.errors().iter().map(|error| &error.kind).collect();
        assert_eq!(
            kinds,
            [
                &CheckErrorKind::UnknownName { suggestion: None },
                &CheckErrorKind::UnknownName {
                    suggestion: Some(format!("d{last}"))
                },
            ],
            "only the near one"
        );
    }

    // ADR 0001, "Hostile input": a suggestion looks at the nearest 500 declarations above the
    // name, the newest first.
    #[test]
    fn suggestions_look_at_the_nearest_500() {
        let check = |between: usize, expected: Option<&str>| {
            let others = (0..between)
                .map(|n| {
                    format!(
                        "let other{n} = 1
"
                    )
                })
                .collect::<Vec<String>>()
                .concat();
            let source =
                format!("chartscript 1\nindicator \"x\"\nlet anchor = 1\n{others}let y = ancohr\n");
            let names = resolve_names(&parse(&source).unwrap());
            assert_eq!(
                names.errors()[0].kind,
                CheckErrorKind::UnknownName {
                    suggestion: expected.map(String::from)
                },
                "with {between} between"
            );
        };
        check(499, Some("anchor"));
        check(500, None);
    }

    // ADR 0001, "Hostile input": 1 MiB of unknown names keeps 100 errors and counts the rest,
    // working out only the kept ones.
    #[test]
    fn a_mebibyte_of_unknown_names() {
        let mut code = String::from("let total = 0\n");
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "total += unknown{count}").unwrap();
            count += 1;
        }
        let source = format!("chartscript 1\nindicator \"x\"\n{code}");
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors(), [], "parses");
        let names = resolve_names(&tree);
        assert_eq!(names.errors().len(), 100, "100 kept");
        assert_eq!(names.more_errors(), count - 100, "the rest counted");
    }

    // ADR 0001, "Hostile input": a name as long as a script may be is declared and used, and an
    // unknown one gets no suggestion.
    #[test]
    fn long_names() {
        let long = "n".repeat(MAX_SCRIPT_BYTES.checked_div(5).unwrap());
        let mut unknown = long.clone();
        unknown.push('x');
        let source =
            format!("chartscript 1\nindicator \"x\"\nlet {long} = 1\nlet y = {long} + {unknown}\n");
        assert!(source.len() <= MAX_SCRIPT_BYTES, "within the limit");
        let names = resolve_names(&parse(&source).unwrap());
        assert_eq!(names.errors().len(), 1, "the unknown name");
        assert_eq!(
            names.errors()[0].kind,
            CheckErrorKind::UnknownName { suggestion: None },
            "too long to suggest"
        );
    }

    // ADR 0001, "Hostile input": a name declared 80,000 times in one scope.
    #[test]
    fn one_name_declared_again_and_again() {
        let code = "let same = 1\n".repeat(80_000);
        let source = format!("chartscript 1\nindicator \"x\"\n{code}plot(same, \"S\")\n");
        let names = resolve_names(&parse(&source).unwrap());
        assert_eq!(names.errors().len(), 100, "100 kept");
        assert_eq!(names.more_errors(), 80_000 - 1 - 100, "the rest counted");
    }
}
