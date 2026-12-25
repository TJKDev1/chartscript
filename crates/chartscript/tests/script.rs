//! The API an embedder uses: compiling and running a script, and every kind of error (ADR 0011).

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, even here.
#[cfg(test)]
mod tests {
    use chartscript::{
        Account, Bars, CompileErrorKind, Drawn, Error, InputValue, Missing, Pass, RunErrorKind,
        Script, Settings,
    };

    fn script(code: &str) -> String {
        format!("chartscript 1\nindicator \"x\"\n{code}\n")
    }

    /// The error of compiling `source`, as a user sees it.
    fn refused(source: &str, settings: &Settings) -> String {
        let error = Script::compile(source, settings).unwrap_err();
        error.located(source).to_string()
    }

    /// The value of the only plot in the last run.
    fn plotted(script: &Script) -> Option<f64> {
        let mut drawn = script.machine().drawn();
        match drawn.next() {
            Some(Drawn::Plot { value, .. }) => Some(value),
            _ => None,
        }
    }

    /// `settings` with a number for the input `name`.
    fn with(name: &str, value: f64) -> Settings {
        let mut settings = Settings::new();
        settings.set(name, InputValue::Number(value));
        settings
    }

    // ADR 0011: a script runs bar by bar, with ticks, and starts again after a restart.
    #[test]
    fn a_script_runs_on_bars() {
        let source = script("state total = 0\ntotal = total[1] + close\nplot(total, \"T\")");
        let mut compiled = Script::compile(&source, &Settings::new()).unwrap();
        assert_eq!(plotted(&compiled), None, "nothing has run");
        let bars = Bars {
            close: &[2.0, 5.0],
            ..Bars::default()
        };
        for (pass, expected) in [(Pass::Close, 2.0), (Pass::Tick, 7.0), (Pass::Close, 7.0)] {
            compiled.run(&bars, pass).unwrap();
            assert_eq!(plotted(&compiled), Some(expected), "after a {pass:?}");
        }
        assert_eq!(compiled.machine().closed_bars(), 2, "both closed");
        compiled.restart();
        assert_eq!(compiled.machine().closed_bars(), 0, "from the start");
        compiled.run(&bars, Pass::Close).unwrap();
        assert_eq!(plotted(&compiled), Some(2.0), "the total starts again");
    }

    // LANGUAGE.md §3 and §11: a host says which bars are live, and gives a strategy its account.
    #[test]
    fn a_host_sets_the_live_bars_and_the_account() {
        let source = "chartscript 1\nstrategy \"x\", capital: 100\nplot(equity, \"E\")\n\
                      when true on every bar { alert(\"a\") }\n";
        let mut compiled = Script::compile(source, &Settings::new()).unwrap();
        let bars = Bars {
            close: &[1.0, 2.0, 3.0],
            ..Bars::default()
        };
        let seen = |next: &mut Script| {
            next.run(&bars, Pass::Close).unwrap();
            let live: Vec<bool> = next.machine().fired().map(|fired| fired.is_live).collect();
            (plotted(next), live)
        };
        assert_eq!(seen(&mut compiled), (Some(100.0), vec![false]), "history");
        compiled.set_live_from(1);
        compiled.set_account(Account::flat(150.0));
        assert_eq!(seen(&mut compiled), (Some(150.0), vec![true]), "live");
        compiled.restart();
        assert_eq!(seen(&mut compiled), (Some(100.0), vec![false]), "again");
    }

    // LANGUAGE.md §6: a setting takes the place of an input's default.
    #[test]
    fn settings_reach_the_script() {
        let source = script("input n = 3 from 1 to 9 \"N\"\nplot(close * n, \"T\")");
        let bars = Bars {
            close: &[2.0],
            ..Bars::default()
        };
        for (settings, expected) in [(Settings::new(), 6.0), (with("n", 5.0), 10.0)] {
            let mut compiled = Script::compile(&source, &settings).unwrap();
            compiled.run(&bars, Pass::Close).unwrap();
            assert_eq!(plotted(&compiled), Some(expected));
        }
        assert_eq!(
            refused(&source, &with("n", 12.0)),
            "Line 3, column 7: the setting for `n` is 12, and it goes from 1 to 9"
        );
    }

    // GRAMMAR.md §7, "How many errors": each error has a line, and a last line counts those past 100.
    #[test]
    fn every_error_has_a_line() {
        let two = script("let a = zz\nlet b = 1_");
        assert_eq!(
            refused(&two, &Settings::new()),
            "Line 3, column 9: `zz` isn't declared; declare it above this line, as in `let zz = …`\n\
             Line 4, column 9: a `_` in a number goes between two digits, as in `10_000`"
        );
        for (count, last) in [
            (100, None),
            (101, Some("and 1 more error")),
            (137, Some("and 37 more errors")),
        ] {
            let lines: Vec<String> = (0..count).map(|i| format!("let a{i} = zz")).collect();
            let text = refused(&script(&lines.join("\n")), &Settings::new());
            let shown: Vec<&str> = text.lines().skip(100).collect();
            assert_eq!(
                shown,
                last.into_iter().collect::<Vec<_>>(),
                "{count} errors"
            );
        }
    }

    // GRAMMAR.md §7, "Limits": a script over 1 MiB isn't read, so that's its only error.
    #[test]
    fn a_script_that_is_too_large() {
        let source = script(&"// long\n".repeat(131_072));
        assert_eq!(
            refused(&source, &Settings::new()),
            "Line 1, column 1: this script is 1048605 bytes, and a script can be at most 1048576 (1 MiB)"
        );
    }

    // ADR 0014: a run that fails says where, and one without a bar has no place in the script.
    #[test]
    fn a_run_can_fail() {
        let source = script(
            "state t = 0\nt = t[1]\nfor i in 0..10000 {\n    \
             for j in 0..100 {\n        t = t + i * j\n    }\n}\nplot(t, \"T\")",
        );
        let mut compiled = Script::compile(&source, &Settings::new()).unwrap();
        let no_bar = compiled.run(&Bars::default(), Pass::Close).unwrap_err();
        assert!(
            matches!(&no_bar, Error::Run(error) if error.kind == RunErrorKind::NoBar),
            "{no_bar:?}"
        );
        assert_eq!(
            no_bar.located(&source).to_string(),
            "the script can't run on bar 0, because the bars given end before it"
        );
        let bars = Bars {
            close: &[2.0],
            ..Bars::default()
        };
        let fuel = compiled.run(&bars, Pass::Close).unwrap_err();
        assert_eq!(
            fuel.located(&source).to_string(),
            "Line 7, column 9: the script ran out of fuel on bar 0; each run of a bar gets 1,000,000 \
             units"
        );
    }

    // LANGUAGE.md §2: a script for a newer version has that error alone. ADR 0014: a part of the language
    // that doesn't run yet is named.
    #[test]
    fn what_this_version_cannot_run() {
        let refused_kind = |source: &str| match Script::compile(source, &Settings::new()) {
            Err(Error::Compile(error)) => Some(error.kind),
            Ok(_) | Err(_) => None,
        };
        let newer = "chartscript 2\nindicator \"x\"\nlet a = zz\n";
        assert_eq!(
            refused(newer, &Settings::new()),
            "Line 1, column 13: this script is written for ChartScript 2, and this app supports only \
             ChartScript 1; update the app to run it"
        );
        let list = script("let l = list(capacity: 2)\nl.push(close)\nlet copy = l");
        assert_eq!(
            refused_kind(&list),
            Some(CompileErrorKind::Missing(Missing::Lists))
        );
        assert_eq!(
            refused(&list, &Settings::new()),
            "Line 5, column 12: ChartScript can't run this use of a list yet"
        );
    }

    // LANGUAGE.md §12: a script with warnings runs, and keeps them.
    #[test]
    fn warnings_are_kept() {
        let source = script("let line = close\nplot(line, \"L\", kind: line)");
        let compiled = Script::compile(&source, &Settings::new()).unwrap();
        let found: Vec<&str> = compiled
            .warnings()
            .iter()
            .map(|warning| warning.span.text(&source))
            .collect();
        assert_eq!(found, ["line"]);
        assert_eq!(compiled.more_warnings(), 0, "no more");
        let text = compiled.located_warnings(&source).to_string();
        assert_eq!(
            text,
            "Line 4, column 6: `line` means two things in this call: here it's the `line` this script \
             declares, and elsewhere the built-in plot kind (BUILTINS.md §3); rename the script's `line`"
        );
        let kinds: Vec<String> = (0..102)
            .map(|i| format!("plot(line, \"L{i}\", kind: line)"))
            .collect();
        let many = script(&format!("let line = close\n{}", kinds.join("\n")));
        let shown = Script::compile(&many, &Settings::new()).unwrap();
        assert_eq!((shown.warnings().len(), shown.more_warnings()), (100, 2));
        let lines = shown.located_warnings(&many).to_string();
        assert_eq!(
            lines.lines().count(),
            101,
            "one for each, and how many more"
        );
        assert_eq!(lines.lines().last(), Some("and 2 more warnings"));
        let none = Script::compile(&script("let a = 1"), &Settings::new()).unwrap();
        assert_eq!(none.located_warnings("").to_string(), "", "no warnings");
    }
}
