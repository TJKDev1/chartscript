//! The checker on hostile scripts: as large as a script may be, as deep as it may nest, and with
//! names as long as fit (ADR 0001, "Hostile input"; GRAMMAR.md §7, "Limits"). Each check runs
//! after the names are resolved, so the types are checked too.
//!
//! Each finishes in time linear in the script, give or take a logarithm, and the deep ones run in
//! `PLUGIN_STACK_SIZE` bytes of stack, the stack the plugin is linked with: the program's own on
//! WASM (`scripts/check-no-std.sh --wasm-tests`), and a thread's elsewhere.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use chartscript_check::{
        CheckErrorKind, Names, Placement, ScriptText, check, check_history, check_types,
        resolve_names,
    };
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

    /// What the error of each unknown name suggests.
    fn suggestions(names: &Names) -> Vec<Option<&str>> {
        names
            .errors()
            .iter()
            .filter_map(|error| {
                let CheckErrorKind::UnknownName { suggestion } = &error.kind else {
                    return None;
                };
                Some(suggestion.as_ref().map(ScriptText::as_str))
            })
            .collect()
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
        assert_eq!(suggestions(&names), [Some("v100")], "found 154 scopes up");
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
        assert_eq!(
            suggestions(&names),
            [None, Some(format!("d{last}").as_str())],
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
            assert_eq!(suggestions(&names), [expected], "with {between} between");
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

    // ADR 0001, "Hostile input": an unknown name above 100 errors the walk finds first keeps its
    // suggestion, because its error starts before theirs.
    #[test]
    fn an_unknown_name_above_100_errors() {
        let code = "let same = 1\n".repeat(200);
        let source = format!("chartscript 1\nindicator \"x\"\nlet a = closx\n{code}");
        let names = resolve_names(&parse(&source).unwrap());
        assert_eq!(names.errors().len(), 100, "100 kept");
        assert_eq!(names.more_errors(), 100, "the rest counted");
        assert_eq!(
            suggestions(&names)[0],
            Some("close"),
            "the unknown name first, with its suggestion"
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

    /// The errors in `code` after a version line and a header, names' and types', as the text
    /// each points at and its message, checked in `PLUGIN_STACK_SIZE` bytes of stack. Panics on a
    /// syntax error.
    fn type_check_in_plugin_stack(code: String) -> (Vec<(String, String)>, usize) {
        in_plugin_stack(move || {
            let source = format!("chartscript 1\nindicator \"deep\"\n{code}\n");
            assert!(source.len() <= MAX_SCRIPT_BYTES, "within the limit");
            let tree = parse(&source).unwrap();
            assert_eq!(tree.errors(), [], "parses");
            let names = resolve_names(&tree);
            let types = check_types(&tree, &names);
            let errors = names
                .errors()
                .iter()
                .chain(types.errors())
                .map(|error| {
                    let text = error.span.text(&source).to_owned();
                    (text, error.message(&source).to_string())
                })
                .collect();
            (errors, types.more_errors())
        })
    }

    /// The one error text joined to a number gives, at `at`.
    fn join_error(at: &str) -> Vec<(String, String)> {
        vec![(
            String::from(at),
            String::from(
                "`+` joins text only to text; to put a value in text, write it in braces, as in \
                 `\"RSI {r}\"`",
            ),
        )]
    }

    // GRAMMAR.md §7, "Limits": each kind of expression nested to the limit type-checks, and an
    // error at the bottom is found. The `let` is level 0, and its value starts at level 1.
    #[test]
    fn types_of_expressions_at_the_limit() {
        let half = MAX_NESTING.checked_div(2).unwrap();
        let deep = MAX_NESTING - 1;
        let cases = [
            format!(
                "fn f(a) = a\nlet y = {}\"a\" + 1{}",
                "f(\"a\" + ".repeat(half - 1),
                ")".repeat(half - 1)
            ),
            format!(
                "let y = {}1 + \"a\"{}",
                "(".repeat(deep - 1),
                ")".repeat(deep - 1)
            ),
            format!("let y = {}(1 + \"a\")", "-".repeat(deep - 2)),
            format!("let y = {}(1 + \"a\" == \"a\")", "not ".repeat(deep - 3)),
            format!(
                "let y = {}1 + \"a\"{}",
                "if true then ".repeat(deep - 2),
                " else 1".repeat(deep - 2)
            ),
        ];
        for code in cases {
            let (errors, _) = type_check_in_plugin_stack(code.clone());
            assert_eq!(
                errors,
                join_error("1"),
                "for {}",
                code.get(..60).unwrap_or(&code)
            );
        }
    }

    // GRAMMAR.md §7, "Limits": blocks nested to half the limit, each `if` and its block two
    // levels, with an expression nested to the rest of it at the bottom.
    #[test]
    fn types_of_blocks_at_the_limit() {
        let quarter = MAX_NESTING.checked_div(4).unwrap();
        let calls = MAX_NESTING - 2 * quarter - 2;
        let code = format!(
            "fn f(a) = a\n{}let y = {}1 + \"a\"{}\n{}",
            "if true {\n".repeat(quarter),
            "f(".repeat(calls),
            ")".repeat(calls),
            "}\n".repeat(quarter),
        );
        let (errors, _) = type_check_in_plugin_stack(code);
        assert_eq!(errors, join_error("1"), "found at the bottom");
    }

    // ADR 0001, "Hostile input": a script of 1 MiB of declarations type-checks in one pass.
    #[test]
    fn types_of_a_mebibyte_of_declarations() {
        let (code, _) = declarations(MAX_SCRIPT_BYTES - 1_000);
        let (errors, more) = type_check_in_plugin_stack(code);
        assert_eq!(errors, Vec::<(String, String)>::new(), "no errors");
        assert_eq!(more, 0, "none left out");
    }

    // ADR 0001, "Hostile input": 1 MiB of type errors keeps 100 and counts the rest.
    #[test]
    fn a_mebibyte_of_type_errors() {
        let mut code = String::new();
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "let e{count} = 1 + \"a\"").unwrap();
            count += 1;
        }
        let (errors, more) = type_check_in_plugin_stack(code);
        assert_eq!(errors.len(), 100, "100 kept");
        assert_eq!(more, count - 100, "the rest counted");
    }

    // ADR 0014: a record has at most 64 fields, counting those of the records inside it, so
    // records nested 70 deep give one error, at the 64th.
    #[test]
    fn records_nested_past_the_limit() {
        let mut code = String::from("let r0 = record(a: 1)\n");
        for level in 1..70 {
            writeln!(code, "let r{level} = record(a: r{})", level - 1).unwrap();
        }
        let (errors, _) = type_check_in_plugin_stack(code);
        let message = "a record has at most 64 fields, counting those of the records inside it";
        assert_eq!(
            errors,
            [(String::from("record(a: r63)"), String::from(message))],
            "the record with 65 fields"
        );
    }

    // ADR 0001, "Hostile input": records that double at each level through list items bound
    // only after they're built. Each one is small when it's built, so `finish` finds the ones
    // that grew past 64 fields, without walking the 2^200 fields of the largest. Nor does any other
    // pass, for the history of one or of a field in it.
    #[test]
    fn records_that_grow_after_they_are_built() {
        let levels = 200;
        let mut code = String::new();
        for level in 0..=levels {
            writeln!(code, "state l{level} = list(capacity: 1)").unwrap();
        }
        for level in 1..=levels {
            let below = level - 1;
            writeln!(
                code,
                "let r{level} = record(a: l{below}.at(0), b: l{below}.at(0))"
            )
            .unwrap();
        }
        for level in (1..=levels).rev() {
            writeln!(code, "l{level}.push(r{level})").unwrap();
        }
        code.push_str("l0.push(1)\nlet deep = l3.at(0).a.b.a == 1\n");
        writeln!(code, "let old = r{levels}[1]\nlet field = r{levels}[1].a").unwrap();
        let (errors, more) = type_check_in_plugin_stack(code.clone());
        // r1 has 2 fields, r2 6, r3 14, r4 30, r5 62 and r6 126.
        assert_eq!(
            errors.len() + more,
            levels - 5,
            "r6 and every record above it"
        );
        assert!(
            errors
                .iter()
                .all(|(text, _)| text.starts_with("record(a: l")),
            "each at its `record`"
        );
        let (all, _) = check_in_plugin_stack(code);
        assert_eq!(all.len(), 100, "no other pass adds one");
        assert!(all.iter().all(|(text, _)| text.starts_with("record(a: l")));
    }

    // ADR 0001, "Hostile input": 1 MiB of list items made one type through each other, in the
    // order that links each variable to the one after it, ends with every item a number.
    #[test]
    fn a_mebibyte_of_linked_list_items() {
        let mut code = String::new();
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES.checked_div(2).unwrap() {
            writeln!(code, "state l{count} = list(capacity: 1)").unwrap();
            count += 1;
        }
        for level in 1..count {
            writeln!(code, "l{level}.push(l{}.at(0))", level - 1).unwrap();
        }
        writeln!(code, "l0.push(1)\nl{}.push(\"a\")", count - 1).unwrap();
        let (errors, _) = type_check_in_plugin_stack(code);
        assert_eq!(
            errors,
            [(
                String::from("\"a\""),
                String::from("this list holds numbers; this is text")
            )],
            "every item is a number"
        );
    }

    // ADR 0001, "Hostile input": functions that each call the one before, so each parameter's
    // type is linked to the next.
    #[test]
    fn a_long_chain_of_functions() {
        let mut code = String::from("fn f0(a) = a\n");
        let mut count = 1_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "fn f{count}(a) = f{}(a)", count - 1).unwrap();
            count += 1;
        }
        let (errors, _) = type_check_in_plugin_stack(code);
        assert_eq!(errors, Vec::<(String, String)>::new(), "no errors");
    }

    /// Runs `work` and checks it took less than `limit`, which is far more than it takes, so
    /// only work that grows faster than the script fails it.
    #[expect(
        clippy::disallowed_methods,
        reason = "a test's time limit, not a script's clock (LANGUAGE.md §1)"
    )]
    fn within<T>(limit: core::time::Duration, work: impl FnOnce() -> T) -> T {
        let start = std::time::Instant::now();
        let done = work();
        let took = start.elapsed();
        assert!(took < limit, "took {took:?}, over {limit:?}");
        done
    }

    // ADR 0001, "Hostile input": a `record` with 80,000 fields stops collecting them past 64,
    // finds a field named twice without comparing every pair, and checks every value.
    #[test]
    fn a_record_of_80_000_fields() {
        let mut fields: Vec<String> = (0..80_000).map(|n| format!("a{n}: 1")).collect();
        fields.push(String::from("a5: 1"));
        fields.push(String::from("z: 1 + \"a\""));
        let code = format!("let r = record({})", fields.join(", "));
        let (errors, more) = within(core::time::Duration::from_secs(30), || {
            type_check_in_plugin_stack(code)
        });
        let texts: Vec<&str> = errors.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert!(
            texts[0].starts_with("record(a0: 1"),
            "too large: {}",
            texts[0]
        );
        assert_eq!(&texts[1..], ["a5", "1"], "named twice, and the last value");
        assert_eq!(more, 0, "no more");
    }

    // ADR 0001, "Hostile input": a function with 60,000 parameters called 100,000 times with
    // none. Each call shares the function's parameters and looks at the first only, each kept
    // error lists a few, and the errors past 100 are counted, not stored.
    #[test]
    fn a_long_signature_called_again_and_again() {
        let params: Vec<String> = (0..60_000).map(|n| format!("a{n}")).collect();
        let mut code = format!("fn f({}) = 1\n", params.join(","));
        let mut calls = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            code.push_str("f()\n");
            calls += 1;
        }
        let (errors, more) = within(core::time::Duration::from_secs(30), || {
            type_check_in_plugin_stack(code)
        });
        assert_eq!(errors.len(), 100, "100 kept");
        assert_eq!(
            more,
            2 * calls - 100,
            "a missing argument and an unused value each"
        );
        let longest = errors.iter().map(|(_, message)| message.len()).max();
        assert!(longest < Some(100), "short messages: {longest:?}");
        assert_eq!(
            errors[0].1, "`f` needs `a0`; it takes `(a0, a1, …, a59999)`",
            "the first and the last"
        );
    }

    // ADR 0001, "Hostile input": an unknown named argument to a function with 60,000 parameters,
    // 20,000 times. Only a kept error looks through the parameters for the closest name and
    // writes them out; doing so for each call takes about 2 ms, which the limit catches.
    #[test]
    fn an_unknown_argument_again_and_again() {
        let params: Vec<String> = (0..60_000).map(|n| format!("a{n}")).collect();
        let mut code = format!("fn f({}) = 1\nlet x = f(a1x: 1)\n", params.join(","));
        for _ in 0..20_000 {
            code.push_str("f(zz: 1)\n");
        }
        let (errors, more) = within(core::time::Duration::from_secs(20), || {
            type_check_in_plugin_stack(code)
        });
        assert_eq!(errors.len(), 100, "100 kept");
        assert_eq!(more, 3 * 20_000 + 2 - 100, "the rest counted");
        assert_eq!(
            errors[1].1, "`f` has no `a1x:`; did you mean `a1:`?",
            "a kept error has its suggestion"
        );
    }

    /// The errors of every pass in `code` after a version line and a header, as the text each
    /// points at and its message, how many history errors were left out, and how many reads of
    /// history the script has, checked in `PLUGIN_STACK_SIZE` bytes of stack. Panics on a syntax
    /// error.
    fn history_in_plugin_stack(code: String) -> (Vec<(String, String)>, usize, usize) {
        in_plugin_stack(move || {
            let source = format!("chartscript 1\nindicator \"deep\"\n{code}\n");
            assert!(source.len() <= MAX_SCRIPT_BYTES, "within the limit");
            let tree = parse(&source).unwrap();
            assert_eq!(tree.errors(), [], "parses");
            let names = resolve_names(&tree);
            let types = check_types(&tree, &names);
            let history = check_history(&tree, &names, &types);
            let errors = names
                .errors()
                .iter()
                .chain(types.errors())
                .chain(history.errors())
                .map(|error| {
                    let text = error.span.text(&source).to_owned();
                    (text, error.message(&source).to_string())
                })
                .collect();
            (errors, history.more_errors(), history.reads().len())
        })
    }

    /// The one error for a negative index, at `at`, which a message too long to quote shows as
    /// `x`.
    fn negative_index(at: &str) -> Vec<(String, String)> {
        let shown = if at.len() > 40 { "x" } else { at };
        vec![(
            String::from(at),
            format!(
                "`[…]` counts bars back from 0, so `{shown}` would be a bar that hasn't happened \
                 yet; write `1` for the bar before"
            ),
        )]
    }

    // GRAMMAR.md §7, "Limits": indexes nested to the limit, with the error at the bottom.
    #[test]
    fn history_of_indexes_at_the_limit() {
        let half = MAX_NESTING.checked_div(2).unwrap();
        let code = format!(
            "let y = {}close[-1]{}",
            "close[".repeat(half - 1),
            "]".repeat(half - 1)
        );
        let (errors, _, reads) = history_in_plugin_stack(code);
        assert_eq!(errors, negative_index("-1"), "found at the bottom");
        assert_eq!(reads, half - 1, "every read above it");
    }

    // GRAMMAR.md §7, "Limits": a literal index in brackets to the limit.
    #[test]
    fn a_literal_index_in_brackets_at_the_limit() {
        let deep = MAX_NESTING - 1;
        let index = format!("{}-1{}", "(".repeat(deep - 3), ")".repeat(deep - 3));
        let (errors, _, _) = history_in_plugin_stack(format!("let y = close[{index}]"));
        assert_eq!(errors, negative_index(&index), "through every bracket");
    }

    // GRAMMAR.md §7, "Limits": a literal index under `-` to the limit. An odd number of `-` is
    // negative, an even number isn't, and the message quotes a long index as `x`.
    #[test]
    fn a_literal_index_under_minus_at_the_limit() {
        let odd = (MAX_NESTING - 5) | 1;
        let negative = format!("{}1", "-".repeat(odd));
        let (errors, _, _) = history_in_plugin_stack(format!("let y = close[{negative}]"));
        assert_eq!(errors, negative_index(&negative), "through every `-`");
        let positive = format!("let y = close[{}1]", "-".repeat(odd - 1));
        let (none, _, reads) = history_in_plugin_stack(positive);
        assert_eq!(none, [], "an even number of `-` is positive");
        assert_eq!(reads, 1, "one read");
    }

    // GRAMMAR.md §7, "Limits": blocks nested to the limit, with history on a name declared in the
    // innermost and a `state` read before its first assignment, which is in the innermost too.
    #[test]
    fn history_of_blocks_at_the_limit() {
        let ifs = MAX_NESTING.checked_div(2).unwrap() - 1;
        let code = format!(
            "state s = 0\n{}let y = s\ns = 1\nlet z = y[1]\n{}",
            "if true {\n".repeat(ifs),
            "}\n".repeat(ifs),
        );
        let (errors, _, _) = history_in_plugin_stack(code);
        let texts: Vec<&str> = errors.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(
            texts,
            ["s", "y"],
            "the read of `s` and the history of `y`: {errors:?}"
        );
    }

    // ADR 0001, "Hostile input": 1 MiB of reads of history, each recorded, with no error.
    #[test]
    fn a_mebibyte_of_history_reads() {
        let mut code = String::from("let a = close\n");
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "let b{count} = a[{count}] + close[1]").unwrap();
            count += 1;
        }
        let (errors, more, reads) = within(core::time::Duration::from_secs(30), || {
            history_in_plugin_stack(code)
        });
        assert_eq!(errors, Vec::<(String, String)>::new(), "no errors");
        assert_eq!(more, 0, "none left out");
        assert_eq!(reads, 2 * count, "every read");
    }

    // ADR 0001, "Hostile input": 1 MiB of history errors keeps the first 100 in source order,
    // even the reads of a `state` before its first assignment, which the pass finds at the end,
    // after the errors below them.
    #[test]
    fn a_mebibyte_of_history_errors() {
        let mut code = String::from("state s = 0\nlet a = s\n");
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "let b{count} = close[-1]").unwrap();
            count += 1;
        }
        code.push_str("s = 1\n");
        let (errors, more, _) = history_in_plugin_stack(code);
        assert_eq!(errors.len(), 100, "100 kept");
        assert_eq!(more, count + 1 - 100, "the rest counted");
        assert_eq!(errors[0].0, "s", "the read of `s` first");
        assert_eq!(errors[1].0, "-1", "then the indexes, in order");
    }

    // ADR 0001, "Hostile input": a record of 63 fields, nested ones included, read with history
    // on every line of 1 MiB. The history pass checks its fields once, not on every read.
    #[test]
    fn a_mebibyte_of_reads_of_a_large_record() {
        let inner: Vec<String> = (0..31).map(|n| format!("b{n}: close")).collect();
        let mut outer: Vec<String> = (0..31).map(|n| format!("a{n}: close")).collect();
        outer.push(format!("inner: record({})", inner.join(", ")));
        let mut code = format!("let p = record({})\n", outer.join(", "));
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "let q{count} = p[1]").unwrap();
            count += 1;
        }
        let source = format!("chartscript 1\nindicator \"deep\"\n{code}\n");
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors(), [], "parses");
        let names = resolve_names(&tree);
        let types = check_types(&tree, &names);
        assert_eq!(types.errors(), [], "no type errors");
        // About 1 s in a debug build, where checking the fields on every read took 8 s.
        let history = within(core::time::Duration::from_secs(5), || {
            check_history(&tree, &names, &types)
        });
        assert_eq!(history.errors(), [], "no history errors");
        assert_eq!(history.reads().len(), count, "every read");
    }

    /// The errors `check` gives for `code`, after a version line and a strategy's header, which
    /// must parse, and what the placement pass found.
    fn check_in_plugin_stack(code: String) -> (Vec<(String, String)>, Placement) {
        in_plugin_stack(move || {
            let source = format!("chartscript 1\nstrategy \"deep\"\n{code}\n");
            assert!(source.len() <= MAX_SCRIPT_BYTES, "within the limit");
            let tree = parse(&source).unwrap();
            assert_eq!(tree.errors(), [], "parses");
            let checked = check(&tree);
            let errors = checked
                .errors()
                .iter()
                .map(|error| {
                    let text = error.span().text(&source).to_owned();
                    (text, error.message(&source).to_string())
                })
                .collect();
            (errors, checked.placement().clone())
        })
    }

    /// The message for a stateful call `name` in a block of `keyword`.
    fn in_block(name: &str, keyword: &str) -> String {
        format!(
            "`{name}` has to run on every bar, so it can't be called inside `{keyword}`, which \
             doesn't run on every bar; put it in a `let` above the `{keyword}`"
        )
    }

    // GRAMMAR.md §7, "Limits": blocks nested to the limit, with a stateful call, an output, an
    // effect, a `when` and a `state` in the innermost. Each error names the outermost block.
    #[test]
    fn placement_in_blocks_at_the_limit() {
        let ifs = MAX_NESTING.checked_div(2).unwrap() - 1;
        let code = format!(
            "{}let y = ema(close, 3)\nplot(close, \"Close\")\nalert(\"x\")\nstate s = 0\n\
             when true {{\n}}\n{}",
            "if true {\n".repeat(ifs),
            "}\n".repeat(ifs),
        );
        let (errors, _) = check_in_plugin_stack(code);
        let texts: Vec<&str> = errors.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(
            texts,
            ["ema", "plot", "alert", "state", "when"],
            "{errors:?}"
        );
        assert_eq!(errors[0].1, in_block("ema", "if"), "the outermost `if`");
    }

    // GRAMMAR.md §7, "Limits": `and` nested to the limit, with a stateful call at the bottom,
    // which gets one error.
    #[test]
    fn placement_under_and_at_the_limit() {
        let deep = MAX_NESTING.checked_div(2).unwrap() - 2;
        let code = format!(
            "let y = {}crossover(close, open){}",
            "(true and ".repeat(deep),
            ")".repeat(deep)
        );
        let (errors, placement) = check_in_plugin_stack(code);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].0, "crossover", "at the call");
        assert_eq!(placement.stateful_calls().len(), 1, "one call");
    }

    // GRAMMAR.md §7, "Limits": `if` expressions nested to the limit, with a stateful call at the
    // bottom, which gets one error.
    #[test]
    fn placement_in_if_expressions_at_the_limit() {
        let deep = MAX_NESTING.checked_div(2).unwrap() - 2;
        let code = format!(
            "let y = {}ema(close, 3){}",
            "(if true then ".repeat(deep),
            " else 0)".repeat(deep)
        );
        let (errors, _) = check_in_plugin_stack(code);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].0, "ema", "at the call");
    }

    // GRAMMAR.md §7, "Limits": a loop's bound in brackets and under `-` to the limit is still a
    // constant.
    #[test]
    fn a_loop_bound_at_the_limit() {
        let deep = MAX_NESTING - 3;
        let bound = format!("{}--5{}", "(".repeat(deep - 2), ")".repeat(deep - 2));
        let code = format!("let t = 0\nfor i in 0..{bound} {{\n    t += ema(close, 3)\n}}");
        let (errors, placement) = check_in_plugin_stack(code);
        assert_eq!(errors, [], "a constant through every bracket");
        assert_eq!(placement.unrolled_loops().len(), 1, "unrolled");
    }

    // GRAMMAR.md §7, "Limits": loops nested to the limit, with a stateful call in the innermost,
    // which unrolls every one of them.
    #[test]
    fn loops_at_the_limit() {
        let loops = MAX_NESTING.checked_div(2).unwrap() - 1;
        let mut opened = String::new();
        for n in 0..loops {
            writeln!(opened, "for i{n} in 0..2 {{").unwrap();
        }
        let code = format!(
            "let t = 0\n{opened}t += ema(close, 3)\n{}",
            "}\n".repeat(loops)
        );
        let (errors, placement) = check_in_plugin_stack(code);
        assert_eq!(errors, [], "constant bounds");
        assert_eq!(placement.unrolled_loops().len(), loops, "every loop");
    }

    // ADR 0001, "Hostile input": 1 MiB of stateful calls in `if` blocks keeps the first 100
    // errors and counts the rest, in time linear in the script.
    #[test]
    fn a_mebibyte_of_misplaced_stateful_calls() {
        let mut code = String::new();
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "if true {{\n    let a{count} = ema(close, 3)\n}}").unwrap();
            count += 1;
        }
        let (errors, placement) = within(core::time::Duration::from_secs(30), || {
            check_in_plugin_stack(code)
        });
        assert_eq!(errors.len(), 100, "100 kept");
        assert_eq!(placement.more_errors(), count - 100, "the rest counted");
        assert_eq!(errors[0].1, in_block("ema", "if"), "each in its block");
        assert_eq!(placement.stateful_calls().len(), count, "every call");
    }

    // ADR 0001, "Hostile input", ADR 0006: 1 MiB of functions, each passing its parameter on to
    // the one above, whose loop holds a stateful call. Every parameter needs a constant, so the
    // last call's value gets the error, found in one walk.
    #[test]
    fn a_long_chain_of_loop_bounds() {
        let mut code = String::from(
            "fn f0(n) {\n    let t = 0\n    for i in 0..n {\n        t += ema(close, 3)\n    \
             }\n    return t\n}\n",
        );
        let mut count = 1_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "fn f{count}(n) = f{}(n + 1)", count - 1).unwrap();
            count += 1;
        }
        let last = count - 1;
        writeln!(code, "let a = f{last}(close)").unwrap();
        let (errors, placement) = within(core::time::Duration::from_secs(30), || {
            check_in_plugin_stack(code)
        });
        assert_eq!(
            errors,
            [(
                String::from("close"),
                format!(
                    "`f{last}`'s `n` sets the bounds of a `for` that keeps state, so every call \
                     must pass a constant for it, such as a literal or an input; `close` isn't one"
                )
            )],
            "at the last call"
        );
        assert_eq!(
            placement.stateful_calls().len(),
            count + 1,
            "`ema`, and each function's call of the one before"
        );
    }

    // ADR 0001, "Hostile input", ADR 0006: a loop whose bound reads one parameter 40,000 times,
    // with a stateful call on every line after it. The bound's parameters are listed once, and
    // passed on once per loop, so the check takes time linear in the script.
    #[test]
    fn a_long_bound_and_many_stateful_calls() {
        let mut code = format!(
            "fn f(n) {{\nlet t = 0\nfor i in 0..n{} {{\n",
            "+n".repeat(40_000)
        );
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            code.push_str("t += ema(close, 3)\n");
            count += 1;
        }
        code.push_str("}\nreturn t\n}\nlet a = f(2)\nlet b = f(bar_index)\n");
        let (errors, placement) = within(core::time::Duration::from_secs(30), || {
            check_in_plugin_stack(code)
        });
        assert_eq!(
            errors,
            [(
                String::from("bar_index"),
                String::from(
                    "`f`'s `n` sets the bounds of a `for` that keeps state, so every call must \
                     pass a constant for it, such as a literal or an input; `bar_index` isn't one"
                )
            )],
            "at the call that passes no constant"
        );
        assert_eq!(
            placement.stateful_calls().len(),
            count + 2,
            "each `ema`, and each `f`"
        );
    }

    // ADR 0001, "Hostile input", ADR 0006: a function with 20,000 parameters, all in one loop's
    // bound, with a stateful call on every line after it.
    #[test]
    fn many_parameters_in_a_bound() {
        let params: Vec<String> = (0..20_000).map(|n| format!("a{n}")).collect();
        let mut code = format!(
            "fn f({}) {{\nlet t = 0\nfor i in 0..0+{} {{\n",
            params.join(", "),
            params.join("+")
        );
        let constants = vec!["1"; params.len()].join(",");
        let tail = format!("}}\nreturn t\n}}\nlet a = f({constants})\n");
        let mut count = 0_usize;
        while code.len() + tail.len() < MAX_SCRIPT_BYTES - 1_000 {
            code.push_str("t += ema(close, 3)\n");
            count += 1;
        }
        code.push_str(&tail);
        let (errors, placement) = within(core::time::Duration::from_secs(30), || {
            check_in_plugin_stack(code)
        });
        assert_eq!(errors, Vec::<(String, String)>::new(), "constants for each");
        assert_eq!(
            placement.stateful_calls().len(),
            count + 1,
            "each `ema`, and `f`"
        );
    }

    // ADR 0001, "Hostile input": 1 MiB of `let`s, each the one above plus 1, the last a length.
    // Each holds its value, so folding the last reads one name.
    #[test]
    fn a_long_chain_of_lets() {
        let mut code = String::from("let a0 = 1\n");
        let mut count = 1_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "let a{count} = a{} + 1", count - 1).unwrap();
            count += 1;
        }
        let last = count - 1;
        writeln!(code, "let s = sma(close, a{last})").unwrap();
        let (errors, _) = within(core::time::Duration::from_secs(30), || {
            check_in_plugin_stack(code)
        });
        assert_eq!(
            errors,
            [(
                format!("a{last}"),
                format!(
                    "`sma` needs `length` from 1 to 10,000; this one is {}",
                    shown(count)
                )
            )],
            "the sum is past 10,000"
        );
    }

    /// `count` as a message writes it: `10,000`.
    fn shown(count: usize) -> String {
        let reversed: Vec<char> = count.to_string().chars().rev().collect();
        let groups: Vec<String> = reversed
            .chunks(3)
            .map(|group| group.iter().rev().collect())
            .rev()
            .collect();
        groups.join(",")
    }

    // ADR 0001, "Hostile input", ADR 0006: a `let` that reads 20,000 parameters, passed as a
    // length on every line after it. The `let`'s parameters need constants once, so the check
    // takes time linear in the script.
    #[test]
    fn a_let_of_many_parameters_read_many_times() {
        let params: Vec<String> = (0..20_000).map(|n| format!("a{n}")).collect();
        let mut code = format!(
            "fn f({}) {{\nlet m = 0+{}\nlet t = 0\n",
            params.join(", "),
            params.join("+")
        );
        let constants = vec!["1"; params.len()].join(",");
        let mut others = vec!["1"; params.len()];
        others[19_999] = "close";
        let tail = format!(
            "return t\n}}\nlet a = f({constants})\nlet b = f({})\n",
            others.join(",")
        );
        let mut count = 0_usize;
        while code.len() + tail.len() < MAX_SCRIPT_BYTES - 1_000 {
            code.push_str("t += ema(close, m)\n");
            count += 1;
        }
        code.push_str(&tail);
        let (errors, placement) = within(core::time::Duration::from_secs(30), || {
            check_in_plugin_stack(code)
        });
        assert_eq!(
            errors,
            [(
                String::from("close"),
                String::from(
                    "`f`'s `a19999` sets `ema`'s `length` on line 6, so every call must pass a \
                     constant for it, such as a literal or an input; `close` isn't one"
                )
            )],
            "at the call that passes no constant"
        );
        assert_eq!(
            placement.stateful_calls().len(),
            count + 2,
            "each `ema`, and each `f`"
        );
    }

    // ADR 0001, "Hostile input": a length in brackets nested to the limit folds without a deep
    // native stack.
    #[test]
    fn a_length_nested_to_the_limit() {
        // Each `(` opens a bracket and the `+` inside it an operator chain, two levels each.
        let depth = (MAX_NESTING >> 1).saturating_sub(4);
        let code = format!(
            "let s = sma(close, {}0{})",
            "(1 + ".repeat(depth),
            ")".repeat(depth)
        );
        let (errors, _) = check_in_plugin_stack(code);
        assert_eq!(errors, [], "{depth} is in range");
    }

    // ADR 0001, "Hostile input": one input passed as a length on every line, out of range. It gets
    // one error, and each use's check costs no more than the first.
    #[test]
    fn one_input_passed_as_many_lengths() {
        let mut code = String::from("input n = 14 from 1 to 20_000 \"N\"\n");
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "let a{count} = sma(close, n)").unwrap();
            count += 1;
        }
        let (errors, _) = within(core::time::Duration::from_secs(30), || {
            check_in_plugin_stack(code)
        });
        assert_eq!(
            errors,
            [(
                String::from("n"),
                String::from(
                    "`n` goes to 20,000, but `sma` on line 4 takes at most 10,000; write `to \
                     10_000`"
                )
            )],
            "one error, at the input"
        );
    }

    // ADR 0001, "Hostile input": a mebibyte of reads of `equity` in an indicator. Each is an
    // error; the first 100 are kept and the rest counted, without the work growing with them.
    #[test]
    fn a_mebibyte_of_strategy_values_in_an_indicator() {
        let mut code = String::new();
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "let e{count} = equity").unwrap();
            count += 1;
        }
        let (kept, more) = within(core::time::Duration::from_secs(30), || {
            in_plugin_stack(move || {
                let source = format!("chartscript 1\nindicator \"x\"\n{code}\n");
                let tree = parse(&source).unwrap();
                let checked = check(&tree);
                (checked.errors().len(), checked.more_errors())
            })
        });
        assert_eq!(kept, 100, "the first 100");
        assert_eq!(more, count - 100, "the rest counted");
    }

    // ADR 0001, "Hostile input": one input passed as a share on every line, out of range. It gets
    // one error, checked once.
    #[test]
    fn one_input_passed_as_many_shares() {
        let mut code = String::from("input s = 150% \"S\"\n");
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            code.push_str("plot(1, \"P\", color: mix(down, up, s))\n");
        }
        let (errors, _) = within(core::time::Duration::from_secs(30), || {
            check_in_plugin_stack(code)
        });
        assert_eq!(
            errors,
            [(
                String::from("s"),
                String::from(
                    "`s` defaults to 150%, but `mix` on line 4 takes at most 100%; write `= 100%`"
                )
            )],
            "one error, at the input"
        );
    }

    // GRAMMAR.md §7, "How many errors", and ADR 0001, "Hostile input": a mebibyte of errors of
    // one six-line block, repeated, that gives a syntax error and one error from each pass. The
    // driver keeps the first 100 of them all and counts the rest, without the work growing with
    // their number.
    #[test]
    fn a_mebibyte_of_every_kind_of_error() {
        let mut code = String::new();
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(
                code,
                "let a{count} = 1_\nlet b{count} = zz\nlet c{count} = 1 + \"t\"\n\
                 let d{count} = close[-1]\nalert(\"x\")\nlet e{count} = ema(close, 0)"
            )
            .unwrap();
            count += 1;
        }
        let (more, first) = within(core::time::Duration::from_secs(30), || {
            in_plugin_stack(move || {
                let source = format!("chartscript 1\nindicator \"x\"\n{code}\n");
                let tree = parse(&source).unwrap();
                let checked = check(&tree);
                let errors = checked.errors();
                assert_eq!(errors.len(), 100, "the first 100");
                assert!(errors.is_sorted_by_key(|error| error.span().start));
                let first: Vec<String> = errors
                    .iter()
                    .take(6)
                    .map(|error| error.span().text(&source).to_owned())
                    .collect();
                (checked.more_errors(), first)
            })
        });
        assert_eq!(
            first,
            ["1_", "zz", "1", "-1", "alert", "0"],
            "one of each, in order"
        );
        assert_eq!(more, count * 6 - 100, "every other error counted");
    }

    // ADR 0001, "Hostile input": a mebibyte of calls that each warn. The first 100 warnings are
    // kept and the rest counted.
    #[test]
    fn a_mebibyte_of_warnings() {
        let mut code = String::from("let line = hl2\n");
        let mut count = 0_usize;
        while code.len() < MAX_SCRIPT_BYTES - 1_000 {
            writeln!(code, "plot(line, \"L{count}\", kind: line)").unwrap();
            count += 1;
        }
        let (kept, more) = within(core::time::Duration::from_secs(30), || {
            in_plugin_stack(move || {
                let source = format!("chartscript 1\nindicator \"x\"\n{code}\n");
                let tree = parse(&source).unwrap();
                let checked = check(&tree);
                let warnings = checked.warnings();
                assert!(warnings.is_sorted_by_key(|warning| warning.span.start));
                (warnings.len(), checked.more_warnings())
            })
        });
        assert_eq!(kept, 100, "the first 100");
        assert_eq!(more, count - 100, "the rest counted");
    }

    // GRAMMAR.md §7, "Limits": calls and brackets nested to the limit, with a name used both ways in
    // the innermost one, give one warning.
    #[test]
    fn warnings_in_calls_at_the_limit() {
        // `plot`'s brackets are level 1, each `fade`'s and the brackets in it two more, and the `if`
        // one more.
        let depth = (MAX_NESTING - 2).checked_div(2).unwrap();
        let code = format!(
            "let up = close > open\nplot(close, \"C\", color: {}if up then up else down{})",
            "fade((".repeat(depth),
            "), 50%)".repeat(depth),
        );
        let (warnings, errors) = in_plugin_stack(move || {
            let source = format!("chartscript 1\nindicator \"x\"\n{code}\n");
            let tree = parse(&source).unwrap();
            let checked = check(&tree);
            let warnings: Vec<String> = checked
                .warnings()
                .iter()
                .map(|warning| warning.span.text(&source).to_owned())
                .collect();
            (warnings, checked.errors().len())
        });
        assert_eq!(errors, 0, "no errors");
        assert_eq!(warnings, ["up"], "once, for the whole call");
    }

    /// A construct that adds levels of nesting around a number and gives a number again: what goes
    /// before it, what goes after it, and how many levels it adds (GRAMMAR.md §7, "Limits").
    type Nesting = (&'static str, &'static str, usize);

    /// Every kind of expression that adds a level, in a form that nests in every other: an `if` goes
    /// in brackets beside an operator. A text isn't here, because its `{…}` can't hold another one
    /// (GRAMMAR.md §2).
    const NESTINGS: [Nesting; 12] = [
        ("(", ")", 1),
        ("-(", ")", 2),
        ("(1 + (", "))", 3),
        ("max(", ", 1)", 1),
        ("f(", ")", 1),
        ("xs.at(", ")", 1),
        ("record(a: ", ").a", 1),
        ("close[", "]", 1),
        ("if true then ", " else 1", 1),
        ("if (", ") is na then 1 else 1", 3),
        ("if 1 == (", ") then 1 else 1", 3),
        ("if not (1 > (", ") and true) then 1 else 1", 6),
    ];

    /// The history of a computed value, which can't go in an `if` (LANGUAGE.md §9).
    const COMPUTED_HISTORY: Nesting = ("f(close)[", "]", 1);

    /// A read of history as the value the next one reads, which goes through brackets.
    const READ_IN_BRACKETS: Nesting = ("(", ")[1]", 1);

    /// `count` of `nestings`, one inside the other and over again, around `close`.
    fn nested(nestings: &[Nesting], count: usize) -> String {
        let around = || nestings.iter().cycle().take(count);
        let before: String = around().map(|(open, _, _)| *open).collect();
        let mut after: Vec<&str> = around().map(|(_, close, _)| *close).collect();
        after.reverse();
        format!("{before}close{}", after.concat())
    }

    /// How many of the constructs that add `levels`, over again, fit in `limit` levels.
    fn most_nested(levels: &[usize], limit: usize) -> usize {
        levels
            .iter()
            .cycle()
            .take(limit)
            .scan(0_usize, |sum, added| {
                *sum = sum.saturating_add(*added);
                Some(*sum)
            })
            .take_while(|sum| *sum <= limit)
            .count()
    }

    /// Parses `code` and runs every pass over it, in a stack of the plugin's size. Gives the
    /// messages of its errors.
    fn check_nested(code: String) -> Vec<String> {
        in_plugin_stack(move || {
            let source = format!(
                "chartscript 1\nindicator \"deep\"\nfn f(a) = a\nstate xs = list(capacity: 5)\n\
                 xs.push(close)\n{code}\n"
            );
            let tree = parse(&source).unwrap();
            check(&tree)
                .errors()
                .iter()
                .map(|error| error.message(&source).to_string())
                .collect()
        })
    }

    // ADR 0015, "Limits": every pass handles a script at the nesting limit in the plugin's stack,
    // whatever nests in it: each kind of expression alone, each inside each other one, and all of
    // them in turn. One more is past the limit, which shows these are at it.
    #[test]
    fn every_kind_of_expression_nested_to_the_limit() {
        let mut cases: Vec<Vec<Nesting>> = vec![
            NESTINGS.to_vec(),
            vec![COMPUTED_HISTORY],
            vec![READ_IN_BRACKETS],
        ];
        for outer in NESTINGS {
            for inner in NESTINGS {
                cases.push(vec![outer, inner]);
            }
        }
        for nestings in cases {
            let levels: Vec<usize> = nestings.iter().map(|(_, _, added)| *added).collect();
            let most = most_nested(&levels, MAX_NESTING);
            let kinds: Vec<&str> = nestings.iter().map(|(open, _, _)| *open).collect();
            let at_the_limit = format!("let y = {}", nested(&nestings, most));
            assert_eq!(
                check_nested(at_the_limit),
                Vec::<String>::new(),
                "{most} of {kinds:?}"
            );
            let past_it = format!("let y = {}", nested(&nestings, most + 1));
            let messages = check_nested(past_it);
            assert!(
                messages[0].contains("256"),
                "past the limit with {kinds:?}: {messages:?}"
            );
        }
    }

    // ADR 0015, "Limits": the same in a text, whose `{…}` is the first level.
    #[test]
    fn expressions_in_a_text_nested_to_the_limit() {
        for nesting @ (open, _, added) in NESTINGS {
            let most = most_nested(&[added], MAX_NESTING - 1);
            let code = format!("let t = \"{{{}}}\"", nested(&[nesting], most));
            assert_eq!(check_nested(code), Vec::<String>::new(), "{most} of {open}");
        }
    }

    // ADR 0015, "Limits": the same for calls that are errors, which the checker reads all the same.
    #[test]
    fn calls_with_errors_nested_to_the_limit() {
        for (open, close) in [
            ("nz(", ")"),
            ("na(", ")"),
            ("zz(", ")"),
            ("close(", ")"),
            ("max(1, 2, zz: ", ")"),
            ("record(", ")"),
            ("sma(", ")"),
        ] {
            let code = format!(
                "let y = {}close{}",
                open.repeat(MAX_NESTING),
                close.repeat(MAX_NESTING)
            );
            let messages = check_nested(code);
            assert!(!messages.is_empty(), "{open} is an error");
            assert!(
                messages.iter().all(|message| !message.contains("256")),
                "{open} is at the limit: {messages:?}"
            );
        }
    }

    // ADR 0015, "Limits": the same for each kind of block, alone and in turn, with an expression
    // nested to the rest of the limit at the bottom.
    #[test]
    fn every_kind_of_block_nested_to_the_limit() {
        // What opens the block, and how many levels the statement and its block add.
        let blocks: [(&str, usize); 4] = [
            ("if true {\n", 2),
            ("if false {\n} else if true {\n", 2),
            ("for NAME in 0..1 {\n", 1),
            ("if false {\n} else {\n", 2),
        ];
        let mut cases: Vec<Vec<(&str, usize)>> = vec![blocks.to_vec()];
        cases.extend(blocks.iter().map(|block| vec![*block]));
        for (case, limit) in cases.iter().flat_map(|case| {
            [
                (case, MAX_NESTING),
                (case, MAX_NESTING.checked_div(2).unwrap()),
            ]
        }) {
            let each_adds: Vec<usize> = case.iter().map(|(_, added)| *added).collect();
            let blocks_open = most_nested(&each_adds, limit);
            let levels: usize = each_adds.iter().cycle().take(blocks_open).sum();
            let opened: String = case
                .iter()
                .cycle()
                .take(blocks_open)
                .enumerate()
                .map(|(at, (block, _))| block.replace("NAME", &format!("i{at}")))
                .collect();
            let calls = MAX_NESTING - levels;
            let code = format!(
                "{opened}let y = {}\n{}",
                nested(&[("max(", ", 1)", 1)], calls),
                "}\n".repeat(blocks_open)
            );
            assert_eq!(
                check_nested(code),
                Vec::<String>::new(),
                "{blocks_open} of {case:?}, then {calls} calls"
            );
        }
    }

    /// Checks `line` after `before`, again and again up to `bytes`, with each `N` in it a number of
    /// its own, then `after`. It has to parse, and every pass to finish within 30 seconds. Work that
    /// grows with the square of the script takes minutes at the size each test gives.
    fn check_repeated(before: &str, line: &str, after: &str, bytes: usize) {
        let mut source = format!("chartscript 1\nindicator \"x\"\n{before}");
        for count in 0..bytes {
            if source.len() >= bytes.saturating_sub(1_000) {
                break;
            }
            source.push_str(&line.replace('N', &count.to_string()));
        }
        source.push_str(after);
        within(core::time::Duration::from_secs(30), || {
            in_plugin_stack(move || {
                let tree = parse(&source).unwrap();
                assert_eq!(tree.errors(), [], "the script parses");
                let _checked = check(&tree);
            });
        });
    }

    // ADR 0001, "Hostile input": the name of a field, 500 KB long, isn't copied for each line that
    // reads another field of the record.
    #[test]
    fn a_mebibyte_of_reads_beside_a_long_field_name() {
        let long = "n".repeat(500_000);
        let before = format!("let p = record(b: 1, {long}: 2)\nlet y = 0\n");
        check_repeated(&before, "y = p.b\n", "", MAX_SCRIPT_BYTES);
    }

    // ADR 0001, "Hostile input": a parameter whose type isn't known yet keeps each field it's read
    // for once, so comparing it takes no longer after many reads. Keeping one for every read took
    // about 90 s.
    #[test]
    fn a_mebibyte_of_fields_of_an_unknown_parameter() {
        let end = "return 1\n}\n";
        check_repeated(
            "fn f(p, q) {\n",
            "let bN = q == p.a\n",
            end,
            MAX_SCRIPT_BYTES,
        );
        check_repeated(
            "fn f(p) {\n",
            "let bN = p.a\nlet cN = p is na\n",
            end,
            MAX_SCRIPT_BYTES,
        );
    }

    // ADR 0015, "Limits": an `if` as the condition of an `if`, which nests only in itself, because
    // each gives a bool.
    #[test]
    fn conditions_nested_to_the_limit() {
        let code = format!(
            "let y = {}true{}",
            "if ".repeat(MAX_NESTING),
            " then true else true".repeat(MAX_NESTING)
        );
        assert_eq!(check_nested(code), Vec::<String>::new());
    }

    // ADR 0015, "Limits": merging the types of two parameters read many fields deep, at the bottom
    // of calls nested to the limit, takes a level of stack for each field on top of theirs.
    #[test]
    fn a_deep_type_in_the_deepest_call() {
        let deep = ".a".repeat(60);
        let calls = MAX_NESTING - 3;
        let code = format!(
            "fn g(p, q) {{\nlet x = p{deep}\nlet y = q{deep}\nlet z = {}if p == q then 1 else \
             0{}\nreturn x == 1\n}}",
            "f(".repeat(calls),
            ")".repeat(calls)
        );
        let messages = check_nested(code);
        assert!(
            messages.iter().all(|message| !message.contains("256")),
            "within the limit: {messages:?}"
        );
    }

    /// A record of 64 fields, `a0` to `a63`, each `value`.
    fn record_of_64(value: &str) -> String {
        let fields: Vec<String> = (0..64).map(|at| format!("a{at}: {value}")).collect();
        format!("record({})", fields.join(", "))
    }

    // ADR 0001, "Hostile input": a type is only described for an error that's kept, and never far
    // into it. Records of records of records, which only a list's items can make this large, took a
    // 16 KB script minutes.
    #[test]
    fn many_errors_about_a_large_type() {
        let before = format!(
            "state l1 = list(capacity: 1)\nstate l2 = list(capacity: 1)\nlet r3 = {}\nlet r2 = \
             {}\nlet r1 = {}\nl2.push(r2)\nl1.push(r1)\nlet y = r3",
            record_of_64("l2.at(0)"),
            record_of_64("l1.at(0)"),
            record_of_64("1")
        );
        check_repeated(&before, " and r3", "\n", 128 * 1024);
        check_repeated(&before, "\nlet hN = r3[1]", "\n", 128 * 1024);
        let assigned = before.replace("let y = r3", "let r4 = r1");
        check_repeated(&assigned, "\nr3 = r4", "\n", 128 * 1024);
        // Two of them, with the same fields but no type in common.
        let copy = before
            .replace("l1", "m1")
            .replace("l2", "m2")
            .replace("r1", "s1")
            .replace("r2", "s2")
            .replace("r3", "s3")
            .replace("let y = s3", "");
        let equal = format!("{}\n{copy}", before.replace("let y = r3", ""));
        check_repeated(&equal, "\nr3 = s3", "\n", 256 * 1024);
    }

    // ADR 0001, "Hostile input": two parameters that can't be merged, compared on every line. Each
    // comparison stops once they have more fields in common than a record may have.
    #[test]
    fn many_merges_that_fail() {
        let mut reads = String::from("fn f(p, q) {\n");
        for (at, side) in ["p", "q"].iter().enumerate() {
            for outer in 0..64 {
                for inner in 0..64 {
                    writeln!(
                        reads,
                        "let x{at}_{outer}_{inner} = {side}.a{outer}.b{inner}"
                    )
                    .unwrap();
                }
            }
        }
        reads.push_str("let z = p == q");
        let end = "\nreturn 1\n}\n";
        check_repeated(&reads, " and p == q", end, 512 * 1024);
        // The same, with no name in common inside the first 64.
        let different: String = reads
            .lines()
            .map(|line| {
                if line.contains(" = q.") {
                    format!("{}\n", line.replace(".b", ".c"))
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        check_repeated(different.trim_end(), " and p == q", end, 512 * 1024);
    }

    // ADR 0001, "Hostile input": a record 60 deep that doesn't fit, passed on every line.
    // Whether a type holds itself is only checked for one that fits, and once.
    #[test]
    fn many_deep_arguments_that_don_t_fit() {
        let deep = |inside: &str| format!("{}{inside}{}", "record(a: ".repeat(60), ")".repeat(60));
        let reads = format!(
            "fn f(p) = p{} + 1\nlet r = {}\n",
            ".a".repeat(60),
            deep("\"x\"")
        );
        check_repeated(&reads, "f(r)\n", "", 256 * 1024);
        check_repeated(&reads, "f(record(a: r))\n", "", 256 * 1024);
    }

    // ADR 0001, "Hostile input": a long name in a call isn't copied for each suffix, argument or
    // error after it.
    #[test]
    fn a_mebibyte_of_calls_with_a_long_name() {
        let long = "n".repeat(500_000);
        check_repeated(&format!("let y = {long}"), "()", "\n", MAX_SCRIPT_BYTES);
        check_repeated(
            &format!("let y = max({long}: 1"),
            ", 1",
            ")\n",
            MAX_SCRIPT_BYTES,
        );
        let shorter = "n".repeat(300_000);
        let declared = format!("fn {shorter}() = 1\nlet y = {shorter}(1");
        check_repeated(&declared, ", 1", ")\n", MAX_SCRIPT_BYTES);
    }
}
