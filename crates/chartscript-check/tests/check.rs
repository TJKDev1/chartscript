//! The checker's driver: every pass runs, and the script's errors are one list, syntax and check
//! errors together, in source order and at most 100 (GRAMMAR.md §7, "How many errors").

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, even here.
#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use chartscript_check::{ScriptError, check};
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
}
