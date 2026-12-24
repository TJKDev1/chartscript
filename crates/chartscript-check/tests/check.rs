//! The checker's driver: every pass runs, and the script's errors are one list, syntax and check
//! errors together, in source order and at most 100 (GRAMMAR.md §7, "How many errors"). Its
//! warnings are a list of their own (LANGUAGE.md §12).

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, even here.
#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use chartscript_check::{CheckWarningKind, MAX_WARNINGS, Resolution, ScriptError, check};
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
            writeln!(code, "plot(zz{line}, \"Z{line}\")").unwrap();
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
            writeln!(code, "plot(zz{line}, \"Z{line}\")").unwrap();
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

    // GRAMMAR.md §7, "No knock-on errors": a statement with a syntax error gives no error for a long text.
    #[test]
    fn a_long_text_in_a_broken_statement_gives_no_error() {
        let long = "a".repeat(1_025);
        only_a_syntax_error(&format!("let t = \"{long}\\q\""));
        only_a_syntax_error(&format!("let t = \"{long}\" + 1_"));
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
            writeln!(code, "let a{line} = 1_\nplot(zz{line}, \"Z{line}\")").unwrap();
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

    /// The warnings of `code`, as the text each points at and its message, and how many more
    /// there were. `code` must have no error.
    fn warnings(code: &str) -> (Vec<(String, String)>, usize) {
        let source = script(code);
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        assert_eq!(checked.errors(), [], "{code} has no error");
        let warnings = checked
            .warnings()
            .iter()
            .map(|warning| {
                let text = warning.span.text(&source).to_owned();
                (text, warning.message(&source).to_string())
            })
            .collect();
        (warnings, checked.more_warnings())
    }

    /// The warning for `name`, the script's own and a built-in `ty` in one call.
    fn both_ways(name: &str, ty: &str) -> (String, String) {
        (
            name.to_owned(),
            format!(
                "`{name}` means two things in this call: here it's the `{name}` this script \
                 declares, and elsewhere the built-in {ty} (BUILTINS.md §3); rename the script's \
                 `{name}`"
            ),
        )
    }

    // ADR 0004, "Consequences": one call that uses a word both for the script's own and for a
    // constant gets a warning, whatever declares the script's.
    #[test]
    fn a_name_used_both_ways_in_one_call_warns() {
        for code in [
            "let line = hl2\nplot(line, \"Line\", kind: line)",
            "let line = hl2\nplot(line * 2, \"Line\", kind: line)",
            "input line = 5 \"L\"\nplot(line, \"Line\", kind: line)",
            "state line = 0\nline = close\nplot(line, \"Line\", kind: line)",
            "fn line(x) = x\nplot(line(close), \"L\", kind: line)",
            // The calls inside a call's arguments are part of it.
            "let line = hl2\nplot(sma(line, 3), \"Line\", kind: line)",
        ] {
            assert_eq!(
                warnings(code),
                (vec![both_ways("line", "plot kind")], 0),
                "{code}"
            );
        }
        let colour = both_ways("up", "colour");
        for code in [
            "let up = close > open\nplot(close, \"C\", color: if up then up else down)",
            "let up = close > open\nplot(close, \"C\", color: fade(if up then up else down, 50%))",
            // What's called is part of the call too: a list, or a function.
            "state up = list(capacity: 5)\nup.push(#ff0000)\nup.push(up)",
            "fn up(c: color) = fade(c, 50%)\nlet c = up(up)",
            "fn tint(up) = fade(if up then up else down, 50%)\nplot(close, \"C\", color: \
             tint(close > open))",
        ] {
            assert_eq!(warnings(code), (vec![colour.clone()], 0), "{code}");
        }
    }

    // ADR 0004: a library's name warns in the same words. Libraries aren't found yet (#41), so the
    // script may have errors.
    #[test]
    fn a_library_s_name_used_both_ways_warns() {
        let source =
            script("use \"levels\" 1.x as line\nplot(line.mid(high, low), \"L\", kind: line)");
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        let found: Vec<(String, String)> = checked
            .warnings()
            .iter()
            .map(|warning| {
                let text = warning.span.text(&source).to_owned();
                (text, warning.message(&source).to_string())
            })
            .collect();
        assert_eq!(found, [both_ways("line", "plot kind")]);
    }

    // A word used one way in a call, or each way in a different call, is clear.
    #[test]
    fn a_name_used_one_way_in_each_call_doesnt_warn() {
        for code in [
            "let line = hl2\nplot(line, \"Line\")",
            "let line = hl2\nplot(hl2, \"Line\", kind: line)",
            "let line = hl2\nplot(line, \"Line\")\nplot(close, \"Close\", kind: line)",
            "plot(close, \"Close\", kind: line)",
            // The loop's variable is in calls of its own, and the colour in another.
            "state hits = 0\nfor up in 0..3 {\nhits = max(up, if up > 1 then 1 else 0)\n}\n\
             plot(hits, \"H\", color: up)",
            // An index isn't a call, though it reads `long` both ways.
            "let long = close\nstate s = flat\nlet x = long[if s == long then 1 else 2]",
            // Outside any call, `up` is the condition and then the colour.
            "let up = close > open\nlet c = if up then up else down",
        ] {
            assert_eq!(warnings(code), (vec![], 0), "{code}");
        }
    }

    // LANGUAGE.md §12: one warning for each word, however often the call uses it, at the first use
    // of the script's own. The warning has the first use of the constant for an editor to show.
    #[test]
    fn one_warning_for_each_name_in_a_call() {
        let code = "let line = hl2\nlet up = close > open\n\
                    plot(line + line, \"Line\", kind: line, color: if up then up else up)";
        let (found, more) = warnings(code);
        assert_eq!(
            found,
            [both_ways("line", "plot kind"), both_ways("up", "colour")]
        );
        assert_eq!(more, 0);
        let source = script(code);
        let tree = parse(&source).unwrap();
        let places: Vec<(usize, usize)> = check(&tree)
            .warnings()
            .iter()
            .map(|warning| {
                let CheckWarningKind::NameIsAlsoConstant { constant, .. } = &warning.kind else {
                    panic!("another warning: {warning:?}");
                };
                let place = |start| usize::try_from(start).unwrap();
                (place(warning.span.start), place(constant.start))
            })
            .collect();
        let line = source.find("line + line").unwrap();
        let kind = source.find("kind: line").unwrap() + "kind: ".len();
        let condition = source.find("if up").unwrap() + "if ".len();
        let colour = source.find("then up").unwrap() + "then ".len();
        assert_eq!(places, [(line, kind), (condition, colour)]);
    }

    /// `count` lines that each give one warning.
    fn lines_that_warn(count: usize) -> String {
        let mut code = String::from("let line = hl2\n");
        for at in 0..count {
            writeln!(code, "plot(line + {at}, \"L{at}\", kind: line)").unwrap();
        }
        code
    }

    // GRAMMAR.md §7: the first 100 warnings in source order, and the rest counted.
    #[test]
    fn at_most_100_warnings() {
        let (all, none_left_out) = warnings(&lines_that_warn(100));
        assert_eq!((all.len(), none_left_out), (MAX_WARNINGS, 0), "100");
        let (kept, more) = warnings(&lines_that_warn(101));
        assert_eq!((kept.len(), more), (MAX_WARNINGS, 1), "101");
    }

    // GRAMMAR.md §7: warnings are counted apart from errors, so neither takes the other's place.
    #[test]
    fn warnings_and_errors_have_a_100_each() {
        let mut code = lines_that_warn(1);
        for line in 0..120 {
            writeln!(code, "plot(zz{line}, \"Z{line}\")").unwrap();
        }
        code.push_str("plot(line, \"Last\", kind: line)");
        let source = script(&code);
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        assert_eq!(checked.errors().len(), MAX_ERRORS);
        assert_eq!(checked.more_errors(), 20);
        assert_eq!(checked.warnings().len(), 2, "before and after the errors");
        assert_eq!(checked.more_warnings(), 0);
    }

    // ADR 0015: a statement with a syntax error is skipped, so it gives no warning.
    #[test]
    fn a_skipped_statement_gives_no_warning() {
        let source = script("let line = hl2\nplot(line, \"L\", kind: line, width: 1_)");
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors().len(), 1, "the `1_`");
        assert_eq!(check(&tree).warnings(), []);
    }

    // LANGUAGE.md §12: the warning is in the table of warnings, with its full text.
    #[test]
    fn the_warning_is_in_the_docs() {
        let language_md = include_str!("../../../docs/LANGUAGE.md");
        let (_, message) = both_ways("line", "plot kind");
        assert!(
            language_md.contains(&format!("| {message} |")),
            "LANGUAGE.md has `{message}`"
        );
    }

    // LANGUAGE.md §2, ADR 0016: a script for a newer version gets that error alone, and no warning,
    // however much in it this version doesn't know or would refuse.
    #[test]
    fn a_script_for_a_newer_version_has_one_error() {
        let mut code = String::from(
            "indicator \"x\" across 3 panes\nselect a where b => c ### @\nlet line = hl2\n\
             plot(line, \"L\", kind: line)\nlet a = zz + 1 + \"t\"\nalert(\"x\")\n",
        );
        for line in 0..150 {
            writeln!(code, "let a{line} = 1_\nplot(zz{line}, \"Z\")").unwrap();
        }
        code.push_str("let b = {\n");
        let newer = format!("chartscript 9\n{code}");
        let tree = parse(&newer).unwrap();
        let checked = check(&tree);
        let messages: Vec<(&str, String)> = checked
            .errors()
            .iter()
            .map(|error| (error.span().text(&newer), error.message(&newer).to_string()))
            .collect();
        assert_eq!(
            messages,
            [(
                "9",
                String::from(
                    "this script is written for ChartScript 9, and this app supports only \
                     ChartScript 1; update the app to run it"
                )
            )]
        );
        assert_eq!(checked.more_errors(), 0, "none counted");
        assert_eq!(checked.warnings(), [], "no warning");
        assert_eq!(checked.more_warnings(), 0, "none counted");
        assert!(checked.has_errors(), "it can't be compiled");
        assert_eq!(tree.to_string(), newer, "its text is kept");

        let supported = format!("chartscript 1\n{code}");
        let same = parse(&supported).unwrap();
        assert_eq!(check(&same).errors().len(), MAX_ERRORS, "in version 1");
    }
}
