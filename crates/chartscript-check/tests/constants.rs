//! Every rule for constants, with scripts that follow it and scripts that break it, and the full
//! text of each error (BUILTINS.md §2, §11 and §12; LANGUAGE.md §3, §9 and §10; GRAMMAR.md §5,
//! "History and data"; ADR 0006). Then what the pass gives the compiler: each constant's value and
//! each input's limits (ADR 0014, "Compiling").
//!
//! The code of each case goes after a version line and a strategy's header, and its first line is
//! line 3.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_check::{
        CheckErrorKind, Constants, DeclarationId, Folded, Names, check_constants, check_history,
        check_placement, check_types, resolve_names,
    };
    use chartscript_syntax::{SyntaxTree, parse};

    const LANGUAGE_MD: &str = include_str!("../../../docs/LANGUAGE.md");

    /// What the passes give for a case.
    struct Checked {
        /// The case's code after a version line and a header.
        source: String,
        tree: SyntaxTree,
        names: Names,
        constants: Constants,
        /// Every error of every pass, as the text each points at and its message.
        errors: Vec<(String, String)>,
    }

    /// What the passes give for `code`, after a version line and a header. It must parse.
    fn passes(code: &str) -> Checked {
        let source = format!("chartscript 1\nstrategy \"x\"\n{code}\n");
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors(), [], "{code} parses");
        let names = resolve_names(&tree);
        let types = check_types(&tree, &names);
        let history = check_history(&tree, &names, &types);
        let placement = check_placement(&tree, &names, &history);
        let constants = check_constants(&tree, &names, &types, &history, &placement);
        let errors = names
            .errors()
            .iter()
            .chain(types.errors())
            .chain(history.errors())
            .chain(placement.errors())
            .chain(constants.errors())
            .map(|error| {
                let text = error.span.text(&source).to_owned();
                (text, error.message(&source).to_string())
            })
            .collect();
        Checked {
            source,
            tree,
            names,
            constants,
            errors,
        }
    }

    /// Every error of `code`, of every pass, as the text each points at and its message.
    fn errors(code: &str) -> Vec<(String, String)> {
        passes(code).errors
    }

    /// Checks `code` has no error.
    fn checks(code: &str) {
        assert_eq!(errors(code), [], "{code} checks");
    }

    /// Checks `code` has exactly the one error `(text, message)`.
    fn fails(code: &str, text: &str, message: &str) {
        assert_eq!(
            errors(code),
            [(text.to_owned(), message.to_owned())],
            "for {code}"
        );
    }

    /// The declaration named `name` in `names`.
    fn declaration(source: &str, names: &Names, name: &str) -> DeclarationId {
        let index = names
            .declarations()
            .iter()
            .position(|declaration| declaration.name.text(source) == name)
            .unwrap();
        names.declared_by(names.declarations()[index].node).unwrap()
    }

    /// The message for a value that must be a constant and isn't.
    fn not_constant(builtin: &str, param: &str, text: &str) -> String {
        format!(
            "`{builtin}`'s `{param}` must be a constant: a literal, an input, or a `let` or \
             arithmetic on them; `{text}` isn't one"
        )
    }

    const SMA_RANGE: &str = "`sma` needs `length` from 1 to 10,000";

    // BUILTINS.md §2: a length is a literal, an input, or arithmetic on them.
    #[test]
    fn lengths_are_constants() {
        checks("let a = sma(close, 14)");
        checks("input length = 14 \"Length\"\nlet a = sma(close, length)");
        checks("input length = 14 \"Length\"\nlet a = sma(close, (length + 1) * 2 - length mod 3)");
        checks("let a = macd(close, fast: 8, slow: 21, signal: 5)");
        fails(
            "let a = sma(close, bar_index)",
            "bar_index",
            &not_constant("sma", "length", "bar_index"),
        );
        // A call isn't a constant yet (LANGUAGE.md §9).
        fails(
            "let a = sma(close, floor(14 / 2))",
            "floor(14 / 2)",
            &not_constant("sma", "length", "floor(14 / 2)"),
        );
        // An input whose default is a series is a column, not a constant (BUILTINS.md §11).
        fails(
            "input source = close \"Source\"\nlet a = sma(close, source)",
            "source",
            &not_constant("sma", "length", "source"),
        );
        fails(
            "state n = 14\nlet a = stoch(length: n)",
            "n",
            &not_constant("stoch", "length", "n"),
        );
        // Every length, `capacity` among them.
        fails(
            "state xs = list(capacity: bar_index)",
            "bar_index",
            &not_constant("list", "capacity", "bar_index"),
        );
        fails(
            "let a = ichimoku(shift: volume)",
            "volume",
            &not_constant("ichimoku", "shift", "volume"),
        );
    }

    // ADR 0015: a value of the wrong type has the type checker's error and no other.
    #[test]
    fn no_knock_on_errors() {
        fails(
            "let a = sma(close, \"14\")",
            "\"14\"",
            "`sma`'s `length` takes a number; this is text",
        );
        fails(
            "let a = sma(close, 50%)",
            "50%",
            "`sma`'s `length` takes a number; this is a fraction; write it as the plain number `0.5`",
        );
        fails(
            "let a = sma(close, 1 + \"a\")",
            "1",
            "`+` joins text only to text; to put a value in text, write it in braces, as in \
             `\"RSI {r}\"`",
        );
        fails(
            "input length = 14 \"Length\"\nlet a = sma(close, lenght)",
            "lenght",
            "`lenght` isn't declared; did you mean `length`?",
        );
    }

    // BUILTINS.md §2: a `let` that holds a constant and that nothing assigns again is one, as in a
    // Pine port's `length = 14`.
    #[test]
    fn a_let_of_a_constant_is_one() {
        checks("let length = 14\nlet a = ema(close, length)");
        checks("input base = 7 \"Base\"\nlet length = base * 2\nlet a = ema(close, length)");
        checks("let length = 14\nlet half = length / 2\nlet a = ema(close, half)");
        fails(
            "let length = 14\nif close > open {\n    length = 20\n}\nlet a = ema(close, length)",
            "length",
            &not_constant("ema", "length", "length"),
        );
        // An assignment below the read counts too, as a loop runs it before the next pass.
        fails(
            "let length = 14\nlet a = ema(close, length)\nlength += 1",
            "length",
            &not_constant("ema", "length", "length"),
        );
        fails(
            "let length = bar_index\nlet a = ema(close, length)",
            "length",
            &not_constant("ema", "length", "length"),
        );
        // The value it holds is checked as the length.
        fails(
            "let length = 0\nlet a = sma(close, length)",
            "length",
            &format!("{SMA_RANGE}; this one is 0"),
        );
    }

    // BUILTINS.md §2: each length is a whole number in its range.
    #[test]
    fn lengths_are_whole_numbers_in_range() {
        checks("let a = sma(close, 1)\nlet b = sma(close, 10_000)\nlet c = hma(close, 2)");
        checks("let a = linreg(close, 10, 0)\nlet b = value_when(close > open, close, 0)");
        fails(
            "let a = sma(close, 0)",
            "0",
            &format!("{SMA_RANGE}; this one is 0"),
        );
        fails(
            "let a = sma(close, 2.5)",
            "2.5",
            "`sma` needs a whole number for `length`; this one is 2.5",
        );
        fails(
            "let a = sma(close, 20_000)",
            "20_000",
            &format!("{SMA_RANGE}; this one is 20,000"),
        );
    }

    // BUILTINS.md §2: each length's own range, values worked out from literals, and how a
    // message writes a value far past the range.
    #[test]
    fn lengths_out_of_range() {
        fails(
            "let a = sma(close, 100_000)",
            "100_000",
            &format!("{SMA_RANGE}; this one is 100,000"),
        );
        fails(
            "let a = sma(close, -3)",
            "-3",
            &format!("{SMA_RANGE}; this one is -3"),
        );
        fails(
            "let a = sma(close, 1 / 0)",
            "1 / 0",
            &format!("{SMA_RANGE}; this one is na"),
        );
        fails(
            "let a = hma(close, 1)",
            "1",
            "`hma` needs `length` from 2 to 10,000; this one is 1",
        );
        fails(
            "let a = linreg(close, 10, -1)",
            "-1",
            "`linreg` needs `offset` from 0 to 10,000; this one is -1",
        );
        fails(
            "state xs = list(capacity: 10_001)",
            "10_001",
            "`list` needs `capacity` from 1 to 10,000; this one is 10,001",
        );
        // `mod` is the remainder, with the sign of the left side (LANGUAGE.md §7).
        fails(
            "let a = sma(close, 5 mod 3 - 2)",
            "5 mod 3 - 2",
            &format!("{SMA_RANGE}; this one is 0"),
        );
        fails(
            "let a = sma(close, 1e16)",
            "1e16",
            &format!("{SMA_RANGE}; this one is 1e16"),
        );
        fails(
            "let a = sma(close, 9e15)",
            "9e15",
            &format!("{SMA_RANGE}; this one is 9,000,000,000,000,000"),
        );
        fails(
            "let a = sma(close, 1e30)",
            "1e30",
            &format!("{SMA_RANGE}; this one is 1e30"),
        );
    }

    // BUILTINS.md §2: arithmetic on inputs is checked with the settings, the defaults here.
    #[test]
    fn arithmetic_on_inputs_is_checked_with_the_defaults() {
        fails(
            "input length = 10_000 \"Length\"\nlet a = sma(close, length * 2)",
            "length * 2",
            &format!("{SMA_RANGE}; these settings make it 20,000"),
        );
        fails(
            "input length = 15 \"Length\"\nlet a = sma(close, length / 2)",
            "length / 2",
            "`sma` needs a whole number for `length`; these settings make it 7.5",
        );
        // An input passed as it is, with a default out of range.
        fails(
            "input length = 0 \"Length\"\nlet a = sma(close, length)",
            "length",
            &format!("{SMA_RANGE}; these settings make it 0"),
        );
    }

    // BUILTINS.md §2: an input passed as a length gets its range, and its default and `step` are
    // whole numbers.
    #[test]
    fn inputs_passed_as_lengths() {
        checks("input length = 14 from 2 to 200 step 1 \"Length\"\nlet a = hma(close, length)");
        checks("input length = 14 from 1 to 10_000 \"Length\"\nlet a = sma(close, length)");
        fails(
            "input length = 14 from 1 to 20_000 \"Length\"\nlet a = sma(close, length)",
            "length",
            "`length` goes to 20,000, but `sma` on line 4 takes at most 10,000; write `to 10_000`",
        );
        fails(
            "input length = 14 from 1 to 100 \"Length\"\nlet a = sma(close, length)\nlet b = hma(close, \
             length)",
            "length",
            "`length` starts at 1, but `hma` on line 5 needs at least 2; write `from 2`",
        );
        fails(
            "input length = 14.5 \"Length\"\nlet a = sma(close, length)",
            "length",
            "`length` is a length for `sma` on line 4, so its default must be a whole number; \
             this one is 14.5",
        );
        fails(
            "input length = 14 step 0.5 \"Length\"\nlet a = sma(close, length)",
            "length",
            "`length` is a length for `sma` on line 4, so its `step` must be a whole number; this \
             one is 0.5",
        );
        fails(
            "input length = 14 from 1.5 to 100 \"Length\"\nlet a = sma(close, length)",
            "length",
            "`length` is a length for `sma` on line 4, so its `from` must be a whole number; this \
             one is 1.5",
        );
        fails(
            "input length = 14 from 1 to 99.5 \"Length\"\nlet a = sma(close, length)",
            "length",
            "`length` is a length for `sma` on line 4, so its `to` must be a whole number; this \
             one is 99.5",
        );
        // Each input gets one error, at its first use that it breaks.
        fails(
            "input length = 14.5 \"Length\"\nlet a = sma(close, length)\nlet b = ema(close, \
             length)",
            "length",
            "`length` is a length for `sma` on line 4, so its default must be a whole number; \
             this one is 14.5",
        );
    }

    // BUILTINS.md §2: an input passed as several lengths gets the range they all accept.
    #[test]
    fn input_limits_for_the_settings_window() {
        let checked = passes(
            "input length = 14 \"Length\"\ninput back = 2 \"Back\"\ninput shift = 3 \"Shift\"\n\
             input other = 5 \"Other\"\nlet a = sma(close, length)\nlet b = hma(close, length)\n\
             let c = close[back]\nplot(close, \"C\", offset: shift)",
        );
        assert_eq!(checked.errors, [], "no errors");
        let limits = |name| {
            let id = declaration(&checked.source, &checked.names, name);
            checked
                .constants
                .input_limits(id)
                .map(|limits| (limits.from, limits.to))
        };
        assert_eq!(limits("length"), Some((Some(2), Some(10_000))), "both");
        assert_eq!(limits("back"), Some((Some(0), None)), "an index");
        assert_eq!(limits("shift"), Some((None, None)), "an offset");
        assert_eq!(limits("other"), None, "used nowhere");
    }

    // BUILTINS.md §13: an offset is a constant whole number.
    #[test]
    fn offsets_are_constant_whole_numbers() {
        checks("plot(close, \"C\", offset: -25)");
        checks("input right = 5 \"Right\"\nmarker(true, \"M\", offset: -right)");
        fails(
            "plot(close, \"C\", offset: bar_index)",
            "bar_index",
            &not_constant("plot", "offset", "bar_index"),
        );
        fails(
            "plot(close, \"C\", offset: 2.5)",
            "2.5",
            "`plot` needs a whole number for `offset`; this one is 2.5",
        );
        fails(
            "when close > open {\n    label(\"L\", offset: na)\n}",
            "na",
            "`label` needs a whole number for `offset`; this one is na",
        );
        fails(
            "input shift = 2.5 \"Shift\"\nplot(close, \"C\", offset: shift)",
            "shift",
            "`shift` is an offset for `plot` on line 4, so its default must be a whole number; \
             this one is 2.5",
        );
    }

    // GRAMMAR.md §5: `hline`'s price, `fade`'s opacity and `mix`'s share are constants.
    #[test]
    fn other_constant_arguments() {
        checks("input level = 70 \"Level\"\nhline(level, \"Level\")");
        checks("let c = fade(up, 40%)\nlet d = mix(down, up, 50% / 2)");
        fails(
            "hline(close, \"Close\")",
            "close",
            &not_constant("hline", "price", "close"),
        );
        fails(
            "state o = 40%\nlet c = fade(up, o)",
            "o",
            &not_constant("fade", "opacity", "o"),
        );
        fails(
            "state s = 50%\nlet c = mix(down, up, s)",
            "s",
            &not_constant("mix", "share", "s"),
        );
    }

    // BUILTINS.md §11: `tf` and `symbol:` are literals or inputs.
    #[test]
    fn timeframes_and_symbols_are_literals_or_inputs() {
        checks("let d = bars(1d)\nlet n = new_bar((4h))\nlet i = intrabar_delta(1m)");
        checks(
            "input tf = 1d \"Timeframe\"\ninput other = symbol(\"ETH/USD\") \"Other\"\nlet d = \
             bars(tf, symbol: other)",
        );
        fails(
            "let tf = 1d\nlet d = bars(tf)",
            "tf",
            "`bars`'s `tf` must be a literal or an input, because it becomes an edge in the \
             engine's graph; `tf` isn't one",
        );
        fails(
            "fn daily(t) = bars(t).close\nlet d = daily(1d)",
            "t",
            "`bars`'s `tf` must be a literal or an input, because it becomes an edge in the \
             engine's graph; `t` isn't one",
        );
    }

    // BUILTINS.md §12: a constant place is a whole number, 0 or more. A computed one is rounded
    // down when the script runs.
    #[test]
    fn constant_places_are_whole_numbers() {
        let list = "state xs = list(capacity: 5)\nxs.push(close)\n";
        checks(&format!(
            "{list}let a = xs.at(0)\nlet b = xs.at(xs.size() / 2)"
        ));
        checks(&format!("{list}let a = xs.at(na)"));
        // A parameter as a place needs no constant from the calls.
        checks(
            "fn nth(n) {\n    state ys = list(capacity: 5)\n    ys.push(close)\n    return \
                ys.at(n)\n}\nlet a = nth(bar_index)",
        );
        fails(
            &format!("{list}let a = xs.at(-1)"),
            "-1",
            "`at` counts places from the newest item, at 0, so `i` can't be below 0; this one is \
             -1",
        );
        fails(
            &format!("{list}xs.set(1.5, open)"),
            "1.5",
            "`set` needs a whole number for `i`; this one is 1.5",
        );
        fails(
            &format!("input n = -2 \"N\"\n{list}xs.remove(n)"),
            "n",
            "`remove` counts places from the newest item, at 0, so `i` can't be below 0; these \
             settings make it -2",
        );
        fails(
            &format!("input n = 0 from -2 to 5 \"N\"\n{list}xs.remove(n)"),
            "n",
            "`n` starts at -2, but `remove` on line 6 needs at least 0; write `from 0`",
        );
    }

    // LANGUAGE.md §3, GRAMMAR.md §5: a constant index is a whole number, 0 or more, and not `na`,
    // when it's an input, a `let` or arithmetic too.
    #[test]
    fn constant_indexes() {
        checks("input n = 3 \"N\"\nlet a = close[n]\nlet b = close[n * 2 - 1]");
        checks("let a = close[bar_index mod 2]");
        // 0 is this bar.
        checks("input n = 0 \"N\"\nlet a = close[n]");
        fails(
            "input n = -1 \"N\"\nlet a = close[n]",
            "n",
            "`[…]` counts bars back from 0, so `n` would be a bar that hasn't happened yet; write \
             `1` for the bar before",
        );
        // A number written out is the history pass's, and gets one error.
        fails(
            "let a = close[-1]",
            "-1",
            "`[…]` counts bars back from 0, so `-1` would be a bar that hasn't happened yet; write \
             `1` for the bar before",
        );
        fails(
            "let a = close[2 - 3]",
            "2 - 3",
            "`[…]` counts bars back from 0, so `2 - 3` would be a bar that hasn't happened yet; \
             write `1` for the bar before",
        );
        fails(
            "let back = 1.5\nlet a = close[back]",
            "back",
            "`[…]` counts whole bars back, and `back` isn't a whole number; write a whole \
             number, such as `1`",
        );
        fails(
            "let a = close[0 / 0]",
            "0 / 0",
            "`[na]` counts no bars, so it always gives the empty value; write a whole number of \
             bars back, such as `1`",
        );
        fails(
            "input n = 1 from -1 to 5 \"N\"\nlet a = close[n]",
            "n",
            "`n` starts at -1, but `[…]` on line 4 needs at least 0; write `from 0`",
        );
        fails(
            "input n = 1.5 \"N\"\nlet a = close[n]",
            "n",
            "`n` is an index for `[…]` on line 4, so its default must be a whole number; this \
             one is 1.5",
        );
    }

    /// A function whose parameter `n` is `ema`'s length, on line 3.
    const EMA_OF: &str = "fn f(n) = ema(close, n)\n";

    // ADR 0006: a parameter passed as a length needs a constant from every call, and the error is
    // at the call that passes something else.
    #[test]
    fn a_parameter_length_needs_constants_from_every_call() {
        checks(&format!(
            "{EMA_OF}input len = 9 \"Len\"\nlet length = 20\nlet a = f(14)\nlet b = f(len)\nlet c \
             = f(length)"
        ));
        fails(
            &format!("{EMA_OF}let a = f(bar_index)"),
            "bar_index",
            "`f`'s `n` sets `ema`'s `length` on line 3, so every call passes a constant for it; \
             `bar_index` isn't one",
        );
        fails(
            &format!("{EMA_OF}let a = f(0)"),
            "0",
            "`f`'s `n` sets `ema`'s `length` on line 3, which goes from 1 to 10,000; this one \
             is 0",
        );
        fails(
            &format!("{EMA_OF}let a = f(2.5)"),
            "2.5",
            "`f`'s `n` sets `ema`'s `length` on line 3, which must be a whole number; this one \
             is 2.5",
        );
        fails(
            &format!("{EMA_OF}input len = 0 \"Len\"\nlet a = f(len)"),
            "len",
            "`f`'s `n` sets `ema`'s `length` on line 3, which goes from 1 to 10,000; these \
             settings make it 0",
        );
        fails(
            &format!("{EMA_OF}input len = 9 from 1 to 20_000 \"Len\"\nlet a = f(len)"),
            "len",
            "`len` goes to 20,000, but `ema` on line 3 takes at most 10,000; write `to 10_000`",
        );
    }

    // ADR 0006: through other functions, and through a `let` in the body.
    #[test]
    fn a_parameter_length_passed_on() {
        // Passed on unchanged, the range goes with it.
        let plain = format!("{EMA_OF}fn g(m) = f(m)\n");
        checks(&format!("{plain}let a = g(5)"));
        fails(
            &format!("{plain}let a = g(close)"),
            "close",
            "`g`'s `m` sets `ema`'s `length` on line 3, so every call passes a constant for it; \
             `close` isn't one",
        );
        fails(
            &format!("{plain}let a = g(0)"),
            "0",
            "`g`'s `m` sets `ema`'s `length` on line 3, which goes from 1 to 10,000; this one \
             is 0",
        );
        // Through arithmetic, only being a constant is checked here; the compiler checks the
        // value in each copy (ADR 0014).
        let doubled = format!("{EMA_OF}fn g(m) = f(m * 2)\n");
        checks(&format!("{doubled}let a = g(0)"));
        fails(
            &format!("{doubled}let a = g(close)"),
            "close",
            "`g`'s `m` sets `ema`'s `length` on line 3, so every call passes a constant for it; \
             `close` isn't one",
        );
        let through_let = "fn h(n) {\n    let m = n * 2\n    return ema(close, m)\n}\n";
        checks(&format!("{through_let}let a = h(3)"));
        // A `let` that holds the parameter as it is passes the need on, but not the range.
        checks("fn k(n) {\n    let m = n\n    return ema(close, m)\n}\nlet a = k(0)");
        fails(
            &format!("{through_let}let a = h(bar_index)"),
            "bar_index",
            "`h`'s `n` sets `ema`'s `length` on line 5, so every call passes a constant for it; \
             `bar_index` isn't one",
        );
    }

    /// A function whose parameter `length` bounds a loop that keeps state, on line 3.
    const RATE: &str = "fn rate(src, length) {\n    let total = 0\n    for i in 0..length {\n        \
                        total += ema(src, 3)\n    }\n    return total\n}\n";

    // ADR 0006: a parameter that bounds a `for` holding a stateful call needs a constant from
    // every call, and a `let` isn't one there (LANGUAGE.md §9).
    #[test]
    fn a_parameter_bound_needs_constants_from_every_call() {
        checks(&format!(
            "{RATE}input n = 9 \"N\"\nlet a = rate(close, 10)\nlet b = rate(close, n + 1)"
        ));
        let bound = |text: &str| {
            format!(
                "`rate`'s `length` sets the bounds of a `for` that keeps state, so every call \
                 passes a constant for it; `{text}` isn't one"
            )
        };
        fails(
            &format!("{RATE}let a = rate(close, bar_index)"),
            "bar_index",
            &bound("bar_index"),
        );
        fails(
            &format!("{RATE}let n = 10\nlet a = rate(close, n)"),
            "n",
            &bound("n"),
        );
        // Through another function, the error is at the call that passes the value in.
        let outer = format!("{RATE}fn outer(m) = rate(close, m * 2)\n");
        checks(&format!("{outer}let a = outer(5)"));
        fails(
            &format!("{outer}let a = outer(close)"),
            "close",
            "`outer`'s `m` sets the bounds of a `for` that keeps state, so every call passes a \
             constant for it; `close` isn't one",
        );
        // A loop's variable isn't a constant, even in a loop that's unrolled.
        fails(
            &format!("{RATE}let t = 0\nfor i in 1..4 {{\n    t += rate(close, i)\n}}"),
            "i",
            &bound("i"),
        );
        // A parameter that's both a bound and a length takes the bound's rule.
        let both = "fn w(n) {\n    let t = 0\n    for i in 0..n {\n        t += ema(close, n)\n    \
                    }\n    return t\n}\n";
        fails(
            &format!("{both}let k = 3\nlet a = w(k)"),
            "k",
            "`w`'s `n` sets the bounds of a `for` that keeps state, so every call passes a \
             constant for it; `k` isn't one",
        );
    }

    // ADR 0014: the compiler gets each constant's value, or where to work it out.
    #[test]
    fn values_for_the_compiler() {
        let checked = passes(
            "input len = 14 \"Len\"\nlet a = sma(close, 2 * 7)\nlet b = sma(close, len)\nlet c \
             = bars(1d)\nlet d = close[len - 1]\nfn f(n) = ema(close, n)\nlet e = f(5)",
        );
        assert_eq!(checked.errors, [], "no errors");
        let values: Vec<(&str, Folded)> = checked
            .constants
            .values()
            .iter()
            .map(|value| (checked.tree.node(value.node).unwrap().text(), value.value))
            .collect();
        assert_eq!(
            values,
            [
                ("2 * 7", Folded::Number(14.0)),
                ("len", Folded::Settings),
                ("1d", Folded::Written),
                ("len - 1", Folded::Settings),
                ("n", Folded::Parameters),
                ("5", Folded::Number(5.0)),
            ],
            "in node order"
        );
        let first = checked.constants.values()[0].node;
        assert_eq!(
            checked.constants.value_of(first),
            Some(Folded::Number(14.0)),
            "found by its node"
        );
        let na = passes("plot(close, \"C\", offset: na)");
        assert_eq!(na.constants.values()[0].value, Folded::Na, "`na`");
    }

    // ADR 0015: a statement with a syntax error is skipped, so it gives one error, the parser's.
    #[test]
    fn statements_with_syntax_errors_are_skipped() {
        let source = "chartscript 1\nstrategy \"x\"\nlet a = sma(close, bar_index) )\n";
        let tree = parse(source).unwrap();
        assert_eq!(tree.errors().len(), 1, "one syntax error");
        let names = resolve_names(&tree);
        let types = check_types(&tree, &names);
        let history = check_history(&tree, &names, &types);
        let placement = check_placement(&tree, &names, &history);
        let constants = check_constants(&tree, &names, &types, &history, &placement);
        assert_eq!(constants.errors(), [], "nothing else");
    }

    // Each error of this pass is in LANGUAGE.md's tables, with its full text.
    #[test]
    fn every_message_is_in_the_docs() {
        let cases = [
            "let a = sma(close, bar_index)",
            "let a = sma(close, 0)",
            "let a = sma(close, 2.5)",
            "input length = 10_000 \"L\"\nlet a = sma(close, length * 2)",
            "let tf = 1d\nlet d = bars(tf)",
            "state xs = list(capacity: 5)\nlet a = xs.at(-1)",
            "plot(close, \"C\", offset: 2.5)",
            "input length = 14 from 1 to 20_000 \"Length\"\nlet a = sma(close, length)",
            "input length = 14 from 1 to 100 \"Length\"\nlet a = hma(close, length)",
            "input length = 14.5 \"Length\"\nlet a = sma(close, length)",
            "input n = 1 from -1 to 5 \"N\"\nlet a = close[n]",
            "input n = -1 \"N\"\nlet a = close[n]",
            "fn f(n) = ema(close, n)\nlet a = f(bar_index)",
            "fn f(n) = ema(close, n)\nlet a = f(0)",
            &format!("{RATE}let a = rate(close, bar_index)"),
        ];
        for code in cases {
            let found = errors(code);
            assert_eq!(found.len(), 1, "{code}: {found:?}");
            let message = &found[0].1;
            assert!(
                LANGUAGE_MD.contains(&format!("| {message} |")),
                "LANGUAGE.md has `{message}`"
            );
        }
    }

    // GRAMMAR.md §7: the pass keeps the first 100 errors and counts the rest.
    #[test]
    fn at_most_100_errors() {
        let code: Vec<String> = (0..105)
            .map(|n| format!("let a{n} = sma(close, 0)"))
            .collect();
        let checked = passes(&code.join("\n"));
        assert_eq!(checked.constants.errors().len(), 100, "the first 100");
        assert_eq!(checked.constants.more_errors(), 5, "the rest counted");
    }

    // Each error points at the constants pass's own kind, so a driver can tell them apart.
    #[test]
    fn errors_are_constant_errors() {
        let checked = passes("let a = sma(close, bar_index)");
        assert!(
            matches!(
                checked.constants.errors()[0].kind,
                CheckErrorKind::Constant(_)
            ),
            "{:?}",
            checked.constants.errors()
        );
        assert_eq!(checked.constants.more_errors(), 0, "one error");
    }
}
