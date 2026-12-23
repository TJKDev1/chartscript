//! The checker's driver: every pass runs, and the script's errors are one list, syntax and check
//! errors together, in source order and at most 100 (GRAMMAR.md §7, "How many errors").

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, even here.
#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use chartscript_check::{Resolution, ScriptError, check};
    use chartscript_syntax::{MAX_ERRORS, parse};

    /// `code` after a version line and a header.
    fn script(code: &str) -> String {
        format!("chartscript 1\nindicator \"x\"\n{code}\n")
    }

    /// The errors of `code`, as the text each points at, its message and whether it's a syntax
    /// error, and how many more there were.
    fn errors(code: &str) -> (Vec<(String, String, &'static str)>, usize) {
        let source = script(code);
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        let errors = checked
            .errors()
            .iter()
            .map(|error| {
                let text = error.span().text(&source).to_owned();
                let what = match error {
                    ScriptError::Syntax(_) => "syntax",
                    ScriptError::Check(_) => "check",
                    _ => panic!("a new kind of error"),
                };
                (text, error.message(&source).to_string(), what)
            })
            .collect();
        (errors, checked.more_errors())
    }

    // GRAMMAR.md §7: a script reports at most 100 errors, syntax and check errors together, in
    // the order they appear, and counts the rest.
    #[test]
    fn syntax_and_check_errors_share_the_100() {
        let mut code = String::new();
        for line in 0..150 {
            writeln!(code, "let a{line} = 1_").unwrap();
            writeln!(code, "plot(zz{line}, \"Z\")").unwrap();
        }
        let source = script(&code);
        let tree = parse(&source).unwrap();
        assert_eq!(tree.more_errors(), 50, "the parser counts 50 more");
        let checked = check(&tree);
        assert_eq!(checked.names().more_errors(), 50, "the names count 50 more");
        let errors = checked.errors();
        assert_eq!(errors.len(), MAX_ERRORS);
        assert!(errors.is_sorted_by_key(|error| error.span().start));
        for (index, pair) in errors.chunks(2).enumerate() {
            assert!(matches!(pair[0], ScriptError::Syntax(_)), "line {index}");
            assert!(matches!(pair[1], ScriptError::Check(_)), "line {index}");
            assert_eq!(pair[1].span().text(&source), format!("zz{index}"));
        }
        assert_eq!(
            checked.more_errors(),
            200,
            "50 of each cut here, and 50 more of each counted before"
        );
    }

    #[test]
    fn under_the_100_every_error_is_kept() {
        let mut code = String::new();
        for line in 0..40 {
            writeln!(code, "let a{line} = 1_").unwrap();
            writeln!(code, "plot(zz{line}, \"Z\")").unwrap();
        }
        let (errors, more) = errors(&code);
        assert_eq!(errors.len(), 80);
        assert_eq!(more, 0);
    }

    // GRAMMAR.md §7, "No knock-on errors": the passes after one that found an error still run,
    // and each statement gives its own error.
    #[test]
    fn every_pass_runs_after_an_error() {
        let (errors, more) = errors(
            "let a = 1_\nlet b = zz\nlet c = 1 + \"t\"\nlet d = close[-1]\nalert(\"x\")\n\
             let e = ema(close, 0)",
        );
        let expected = [
            (
                "1_",
                "a `_` in a number goes between two digits, as in `10_000`",
                "syntax",
            ),
            (
                "zz",
                "`zz` isn't declared; declare it above this line, as in `let zz = …`",
                "check",
            ),
            (
                "1",
                "`+` joins text only to text; to put a value in text, write it in braces, as in \
                 `\"RSI {r}\"`",
                "check",
            ),
            (
                "-1",
                "`[…]` counts bars back from 0, so `-1` would be a bar that hasn't happened yet; \
                 write `1` for the bar before",
                "check",
            ),
            (
                "alert",
                "`alert` can only be used inside `when`; put it in a `when` block, with the \
                 condition it should run on",
                "check",
            ),
            (
                "0",
                "`ema` needs `length` from 1 to 10,000; this one is 0",
                "check",
            ),
        ]
        .map(|(text, message, what)| (String::from(text), String::from(message), what));
        assert_eq!(errors, expected);
        assert_eq!(more, 0);
    }

    /// The messages of `code`'s errors, after the text each points at.
    fn messages(code: &str) -> Vec<(String, String)> {
        let (errors, more) = errors(code);
        assert_eq!(more, 0, "{code:?} has few errors");
        errors
            .into_iter()
            .map(|(text, message, _)| (text, message))
            .collect()
    }

    /// The one error `code` gives is a syntax error, with nothing that follows from it.
    #[track_caller]
    fn only_a_syntax_error(code: &str) {
        let (errors, _) = errors(code);
        let kinds: Vec<&str> = errors.iter().map(|(_, _, what)| *what).collect();
        assert_eq!(kinds, ["syntax"], "{code:?} gives {errors:?}");
    }

    // GRAMMAR.md §7, "No knock-on errors": a function whose `return` was skipped may still give a
    // value, so its calls get no error.
    #[test]
    fn a_skipped_return_gives_its_calls_no_error() {
        let calls = "let x = f(close)\nplot(x + 1, \"X\")";
        for body in [
            "return 1_",
            "give a + 1",
            "@return a",
            "if a > 0 {\n@return a\n}",
            "if a > 0 {\nreturn 1_\n} else {\nlet b = 1\n}",
        ] {
            only_a_syntax_error(&format!("fn f(a) {{\n{body}\n}}\n{calls}"));
        }
        // A skipped line outside the body, right before or after it, changes nothing.
        let returns_nothing = messages("@x\nfn f(a) {\nlet b = a\n}\n@y\nlet x = f(close)");
        let expected = [
            ("@", "`@` can only appear in text and comments"),
            ("@", "`@` can only appear in text and comments"),
            (
                "f(close)",
                "`f` gives no value; call it on its own line, without `let`",
            ),
        ]
        .map(|(text, message)| (String::from(text), String::from(message)));
        assert_eq!(returns_nothing, expected, "a body with no syntax error");
    }

    // GRAMMAR.md §7, "No knock-on errors": a line that couldn't be read may be the `return` a path
    // needs (LANGUAGE.md §5).
    #[test]
    fn a_skipped_line_may_be_the_return_a_path_needs() {
        let calls = "plot(f(close), \"F\")";
        for body in [
            "if a > 0 {\nreturn 1\n}\n@return a",
            "if a > 0 {\nreturn 1\n}\nreturn 1_",
            "if a > 0 {\nreturn 1\n} else {\n@return a\n}",
        ] {
            only_a_syntax_error(&format!("fn f(a) {{\n{body}\n}}\n{calls}"));
        }
        let missing = messages("fn f(a) {\nif a > 0 {\nreturn 1\n}\n}\nplot(f(close), \"F\")");
        assert_eq!(missing.len(), 1, "without a syntax error: {missing:?}");
    }

    // GRAMMAR.md §7, "No knock-on errors", and ADR 0003: a skipped line may be the first one to
    // assign a `state`, so no read of the `state` is reported as coming before it.
    #[test]
    fn a_skipped_assignment_gives_reads_of_the_state_no_error() {
        for skipped in [
            "s = 1_",
            "s += 1_",
            "s := 1",
            "@s = 1",
            "if close > {\ns = 1\n}",
            "if close > open {\ns = 1_\n}",
        ] {
            for assigned in ["s = s + 1", "s += 1"] {
                only_a_syntax_error(&format!(
                    "state s = 0\n{skipped}\nplot(s, \"S\")\n{assigned}"
                ));
            }
        }
        only_a_syntax_error(
            "fn f(x) {\nstate s = 0\ns = 1_\nlet y = s\ns = y + x\nreturn s\n}\nplot(f(1), \"F\")",
        );
    }

    // LANGUAGE.md §6, "Scopes": after a function with a `state` of the same name, a skipped line
    // assigns the script's own.
    #[test]
    fn a_skipped_assignment_after_a_function_assigns_the_script_s_state() {
        only_a_syntax_error(
            "state s = 0\nfn f(x) {\nstate s = 0\ns = x\nreturn s\n}\ns = 1_\n\
             plot(s + f(1), \"S\")\ns = s + 1",
        );
    }

    // ADR 0003: a skipped line that assigns something else hides nothing.
    #[test]
    fn other_skipped_lines_keep_the_early_read_error() {
        let read_early = "plot(s, \"S\")\ns = 1";
        for (case, code) in [
            ("no skipped line", format!("state s = 0\n{read_early}")),
            ("another name", format!("state s = 0\nt = 1_\n{read_early}")),
            ("a read", format!("state s = 0\nplot(s, 1_)\n{read_early}")),
            (
                "a comparison",
                format!("state s = 0\nlet b = s == 1_\n{read_early}"),
            ),
            (
                "the same name in a function",
                format!("state s = 0\nfn f(x) {{\nstate s = 0\ns = 1_\nreturn s\n}}\n{read_early}"),
            ),
        ] {
            let source = script(&code);
            let tree = parse(&source).unwrap();
            let checked = check(&tree);
            let reads = checked.history().errors();
            assert_eq!(reads.len(), 1, "{case}: {reads:?}");
            assert_eq!(reads[0].span.text(&source), "s", "{case}");
        }
    }

    // GRAMMAR.md §7, "How many errors": errors that start together come in the order the passes
    // find them, types before placement.
    #[test]
    fn errors_that_start_together_keep_the_order_of_the_passes() {
        let found = messages("let x = alert(\"a\")");
        let expected = [
            "`alert` gives no value; call it on its own line, without `let`",
            "`alert` can only be used inside `when`; put it in a `when` block, with the condition \
             it should run on",
        ]
        .map(String::from);
        let in_order: Vec<String> = found.into_iter().map(|(_, message)| message).collect();
        assert_eq!(in_order, expected);
    }

    // GRAMMAR.md §7, "How many errors": the same order at the 100th error as below it. The last
    // line finds an error inside `plot(…)` first, then two that start at `plot`.
    #[test]
    fn errors_that_start_together_keep_their_order_at_the_cap() {
        let last_line = "let x = plot(1 + \"t\")";
        let few = messages(last_line);
        assert_eq!(few.len(), 3, "{few:?}");
        let mut code = String::new();
        for line in 0..98 {
            writeln!(code, "let a{line} = 1 + \"t\"").unwrap();
        }
        code.push_str(last_line);
        let (errors, more) = errors(&code);
        assert_eq!(
            (errors.len(), more),
            (MAX_ERRORS, 1),
            "the last is left out"
        );
        let last_two: Vec<(String, String)> = errors[98..]
            .iter()
            .map(|(text, message, _)| (text.clone(), message.clone()))
            .collect();
        assert_eq!(last_two, few[..2], "in the order they have alone");
    }

    // GRAMMAR.md §7, "How many errors": 100 errors are all kept, and the 101st is counted.
    #[test]
    fn exactly_100_and_101_errors() {
        let mut code = String::new();
        for line in 0..50 {
            writeln!(code, "let a{line} = 1_\nplot(zz{line}, \"Z\")").unwrap();
        }
        let (all, more) = errors(&code);
        assert_eq!((all.len(), more), (MAX_ERRORS, 0), "100");
        for one_more in ["let last = 1_", "plot(zz, \"Z\")"] {
            let (kept, left_out) = errors(&format!("{code}{one_more}"));
            assert_eq!(kept, all, "the first 100, before {one_more}");
            assert_eq!(left_out, 1, "101 with {one_more}");
        }
    }

    // ADR 0004: where a place expects a constant, the name means the constant, though the script
    // declares it too.
    #[test]
    fn a_name_means_the_constant_where_one_is_expected() {
        let source = script("let line = hl2\nplot(line, \"L\", kind: line)");
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        assert!(!checked.has_errors(), "{:?}", checked.errors());
        let meanings: Vec<Resolution> = checked
            .names()
            .uses()
            .iter()
            .filter(|(node, _)| tree.node(*node).unwrap().span().text(&source) == "line")
            .map(|(node, _)| checked.meaning(*node).unwrap())
            .collect();
        let declared = checked
            .names()
            .declared_by(checked.names().declarations()[0].node);
        assert_eq!(meanings.len(), 2, "{meanings:?}");
        assert_eq!(
            meanings[0],
            Resolution::Declared(declared.unwrap()),
            "the value"
        );
        let Resolution::Builtin(kind) = meanings[1] else {
            panic!("the plot kind, not {:?}", meanings[1]);
        };
        assert_eq!(kind.name, "line", "the plot kind");
        assert_eq!(checked.meaning(tree.root().id()), None, "not a name");
    }

    // A compiler reads the results of every pass by the nodes of the tree they came from.
    #[test]
    fn a_checked_script_holds_its_tree_and_says_if_it_has_errors() {
        for (code, has_errors) in [
            ("let a = 1", false),
            ("let a = 1_", true),
            ("let a = b", true),
        ] {
            let source = script(code);
            let tree = parse(&source).unwrap();
            let checked = check(&tree);
            assert_eq!(checked.has_errors(), has_errors, "{code}");
            assert!(core::ptr::eq(checked.tree(), &raw const tree), "{code}");
        }
    }
}
