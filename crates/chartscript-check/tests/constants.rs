//! Every rule for constants, with scripts that follow it and scripts that break it, and the full
//! text of each error (BUILTINS.md §2, §11 and §12; LANGUAGE.md §3, §9 and §10; GRAMMAR.md §5,
//! "History and data"; ADR 0006). Then what the pass gives the compiler: each constant's value
//! and each input's limits (ADR 0014, "Compiling").
//!
//! The code of each case goes after a version line and a strategy's header, and its first line is
//! line 3.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_check::builtins::builtin;
    use chartscript_check::{
        CheckError, CheckErrorKind, Constants, DeclarationId, Folded, Names, Passed, ValueFrom,
        check, check_argument_value, check_index_value,
    };
    use chartscript_syntax::{LanguageVersion, Span, SyntaxTree, parse};

    const LANGUAGE_MD: &str = include_str!("../../../docs/LANGUAGE.md");

    /// What the passes give for a case.
    struct Case {
        /// The case's code after a version line and a header.
        source: String,
        tree: SyntaxTree,
        names: Names,
        constants: Constants,
        /// Every error of every pass, as the text each points at and its message.
        errors: Vec<(String, String)>,
    }

    /// What the passes give for `code`, after a version line and a header. It must parse.
    fn passes(code: &str) -> Case {
        let source = format!("chartscript 1\nstrategy \"x\"\n{code}\n");
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors(), [], "{code} parses");
        let checked = check(&tree);
        let names = checked.names().clone();
        let constants = checked.constants().clone();
        let errors = checked
            .errors()
            .iter()
            .map(|error| {
                let text = error.span().text(&source).to_owned();
                (text, error.message(&source).to_string())
            })
            .collect();
        Case {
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

    /// The message for a call that passes something other than a constant to `function`'s
    /// `parameter`, which `sets` something.
    fn parameter_not_constant(function: &str, parameter: &str, sets: &str, text: &str) -> String {
        format!(
            "`{function}`'s `{parameter}` {sets}, so every call must pass a constant for it, such \
             as a literal or an input; `{text}` isn't one"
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
    fn a_length_of_the_wrong_type_gets_only_the_type_error() {
        fails(
            "let a = sma(close, \"14\")",
            "\"14\"",
            "`sma`'s `length` takes a number; this is text",
        );
        fails(
            "let a = sma(close, 50%)",
            "50%",
            "`sma`'s `length` takes a number; this is a fraction; write it as the plain number \
             `0.5`",
        );
        fails(
            "let a = sma(close, 1 + \"a\")",
            "1",
            "`+` joins text only to text; to put a value in text, write it in braces, as in \
             `\"RSI {r}\"`",
        );
        fails(
            "input fast = 12 \"Fast\"\nlet a = sma(close, fastt)",
            "fastt",
            "`fastt` isn't declared; did you mean `fast`?",
        );
    }

    // BUILTINS.md §2: a `let` that holds a constant and that nothing assigns again is one, as in a
    // Pine port's `length = 14`.
    #[test]
    fn a_let_of_a_constant_is_one() {
        checks("let length = 14\nlet a = ema(close, length)");
        checks("input base = 7 \"Base\"\nlet length = base * 2\nlet a = ema(close, length)");
        checks("let length = 14\nlet half = length / 2\nlet a = ema(close, half)");
        // The message names the assignment, as the `let` is a constant otherwise.
        fails(
            "let length = 14\nif close > open {\n    length = 20\n}\nlet a = ema(close, length)",
            "length",
            "`ema`'s `length` must be a constant, and `length` is assigned on line 5, so it isn't \
             one; give the new value its own `let`",
        );
        // An assignment below the read counts too, as a loop runs it before the next pass.
        fails(
            "let length = 14\nlet a = ema(close, length)\nlength += 1",
            "length",
            "`ema`'s `length` must be a constant, and `length` is assigned on line 5, so it isn't \
             one; give the new value its own `let`",
        );
        fails(
            "let length = 14\nlength = 20\nlet a = ema(close, length * 2)",
            "length * 2",
            "`ema`'s `length` must be a constant, and `length` is assigned on line 4, so it isn't \
             one; give the new value its own `let`",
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
        checks("let a = linreg(close, 2, 0)\nlet b = value_when(close > open, close, 0)");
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

    // BUILTINS.md §2: values worked out from literals, past either end of the range, and `na`.
    #[test]
    fn lengths_past_either_end() {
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
        // ADR 0013: a result that rounding leaves just off a whole number isn't one, and the
        // message doesn't print its digits.
        fails(
            "let a = sma(close, 0.1 * 3 * 10)",
            "0.1 * 3 * 10",
            "`sma` needs a whole number for `length`; this one isn't a whole number after rounding",
        );
        fails(
            "let a = sma(close, (1 - 0.9) * 30)",
            "(1 - 0.9) * 30",
            "`sma` needs a whole number for `length`; this one isn't a whole number after rounding",
        );
        fails(
            "input tenth = 0.1 \"Tenth\"\nlet a = sma(close, tenth * 3 * 10)",
            "tenth * 3 * 10",
            "`sma` needs a whole number for `length`; with these settings it isn't a whole number \
             after rounding",
        );
    }

    // BUILTINS.md §2: `hma`, `linreg` and `capacity` have ranges of their own.
    #[test]
    fn each_length_has_its_own_range() {
        fails(
            "let a = hma(close, 1)",
            "1",
            "`hma` needs `length` from 2 to 10,000; this one is 1",
        );
        fails(
            "let a = linreg(close, 1)",
            "1",
            "`linreg` needs `length` from 2 to 10,000; this one is 1",
        );
        fails(
            "let a = linreg(close, 10, -1)",
            "-1",
            "`linreg` needs `offset` from 0 to 10,000; this one is -1",
        );
        fails(
            "let a = value_when(close > 1, close, -1)",
            "-1",
            "`value_when` needs `occurrence` from 0 to 10,000; this one is -1",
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
    }

    // BUILTINS.md §2: a message writes a value past 1e16 with an exponent, and one below it in
    // digits grouped in threes.
    #[test]
    fn messages_write_values_past_1e16_with_an_exponent() {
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
    }

    // BUILTINS.md §2: an input passed as it is, with a default out of range and no `from … to`,
    // has its error at the input.
    #[test]
    fn an_input_default_out_of_range_is_an_error_at_the_input() {
        fails(
            "input length = 0 \"Length\"\nlet a = sma(close, length)",
            "length",
            "`length` defaults to 0, but `sma` on line 4 needs at least 1; write `= 1`",
        );
        fails(
            "input length = 20_000 \"Length\"\nlet a = sma(close, length)",
            "length",
            "`length` defaults to 20,000, but `sma` on line 4 takes at most 10,000; write \
             `= 10_000`",
        );
    }

    /// The message for the input `name`, whose default is outside its own range.
    fn outside(name: &str, default: &str, from: &str, to: &str) -> String {
        format!(
            "`{name}` defaults to {default}, but it goes from {from} to {to}; write a default in \
             that range"
        )
    }

    // LANGUAGE.md §6: an input's default is inside its own `from … to`, both ends included.
    #[test]
    fn a_default_is_inside_the_input_s_own_range() {
        for input in [
            "input n = 10 from 10 to 20 \"N\"",
            "input n = 20 from 10 to 20 \"N\"",
            "input n = 5 from 5 to 5 \"N\"",
            "input n = 14 from 2 to 200 step 5 \"N\"",
            "input n = -3 from -5 to -1 \"N\"",
            "input s = 25% from 0% to 25% \"S\"",
            "input r = 3R from 0.5R to 3R step 0.5R \"R\"",
        ] {
            checks(input);
        }
        fails(
            "input n = 5 from 10 to 20 \"N\"",
            "n",
            &outside("n", "5", "10", "20"),
        );
        fails(
            "input n = 20.5 from 10 to 20 \"N\"",
            "n",
            &outside("n", "20.5", "10", "20"),
        );
        fails(
            "input s = 30% from 5% to 25% \"S\"",
            "s",
            &outside("s", "30%", "5%", "25%"),
        );
        fails(
            "input r = 11R from 1R to 10R \"R\"",
            "r",
            &outside("r", "11R", "1R", "10R"),
        );
        fails(
            "group \"G\" {\ninput n = 5 from 10 to 20 \"N\"\n}",
            "n",
            &outside("n", "5", "10", "20"),
        );
    }

    // LANGUAGE.md §6: the error for a default outside the input's own range is the only one, however
    // often the input is passed on, and comes before any about what a built-in takes.
    #[test]
    fn a_default_outside_its_range_is_one_error() {
        fails(
            "input length = 0 from 1 to 100 \"Length\"\nlet a = sma(close, length)\nlet b = \
             ema(close, length)",
            "length",
            &outside("length", "0", "1", "100"),
        );
        // Nor does a value worked out from it get an error of its own.
        fails(
            "input length = 0 from 1 to 100 \"Length\"\nlet l = length\nlet a = sma(close, l * 2)",
            "length",
            &outside("length", "0", "1", "100"),
        );
        fails(
            "input length = 20_000 from 1 to 100 \"Length\"\nlet a = sma(close, length)\nlet b = \
             ema(close, length)",
            "length",
            &outside("length", "20,000", "1", "100"),
        );
        fails(
            "input s = 150% from 0% to 100% \"S\"\nlet c = mix(down, up, s)\nlet d = mix(up, \
             down, s)",
            "s",
            &outside("s", "150%", "0%", "100%"),
        );
        // A bound that doesn't fit the built-in comes before the default.
        fails(
            "input s = 150% from 0% to 200% \"S\"\nlet c = mix(down, up, s)",
            "s",
            "`s` goes to 200%, but `mix` on line 4 takes at most 100%; write `to 100%`",
        );
    }

    // LANGUAGE.md §6: `from` isn't above `to`, and that error comes before the default's.
    #[test]
    fn a_range_isn_t_the_wrong_way_round() {
        fails(
            "input n = 15 from 20_000 to 10 step 0 \"N\"\nlet a = sma(close, n)",
            "n",
            "`n` goes from 20,000 to 10, so no value fits; write `from 10 to 20_000`",
        );
        fails(
            "input s = 5% from 25% to 5% \"S\"",
            "s",
            "`s` goes from 25% to 5%, so no value fits; write `from 5% to 25%`",
        );
    }

    // LANGUAGE.md §6: a `step` is above 0, with or without a range.
    #[test]
    fn a_step_is_above_0() {
        checks("input n = 14 step 0.1 \"N\"");
        let step = |name: &str, size: &str, example: &str| {
            format!(
                "`{name}` has a `step` of {size}, and a step has to be above 0; write one such as \
                 `step {example}`"
            )
        };
        fails("input n = 14 step 0 \"N\"", "n", &step("n", "0", "1"));
        fails(
            "input n = 14 from 2 to 200 step -1 \"N\"",
            "n",
            &step("n", "-1", "1"),
        );
        fails("input s = 5% step 0% \"S\"", "s", &step("s", "0%", "1%"));
        fails(
            "input r = 3R from 1R to 10R step -0.5R \"R\"",
            "r",
            &step("r", "-0.5R", "1R"),
        );
    }

    // LANGUAGE.md §6: an input with choices has one of them as its default.
    #[test]
    fn a_default_is_one_of_the_choices() {
        for input in [
            "input kind = \"EMA\" from [\"SMA\", \"EMA\"] \"Kind\"",
            "input n = 10 from [5, 10.0] \"N\"",
            "input r = 2R from [1R, 2R, 3R] \"R\"",
            // The same text, written in other ways.
            "input kind = \"\\u{41}\\t\\\"{{\" from [\"A\\u{9}\\u{22}\\u{7b}\"] \"Kind\"",
        ] {
            checks(input);
        }
        let missing = |name: &str, default: &str| {
            format!(
                "`{name}` defaults to {default}, which isn't one of its choices; add it to them, or \
                 make one of them the default"
            )
        };
        fails(
            "input kind = \"EMA\" from [\"SMA\", \"WMA\"] \"Kind\"",
            "kind",
            &missing("kind", "\"EMA\""),
        );
        fails(
            "input kind = \"a\\n\" from [\"a\\\\n\", \"an\", \"a}}\"] \"Kind\"",
            "kind",
            &missing("kind", "\"a\\n\""),
        );
        fails(
            "input kind = \"\\u{41}\" from [\"\\u{42}\", \"u41\"] \"Kind\"",
            "kind",
            &missing("kind", "\"\\u{41}\""),
        );
        fails(
            "input n = 7_000 from [5, 10] \"N\"",
            "n",
            &missing("n", "7_000"),
        );
        fails("input r = 4R from [1R, 2R] \"R\"", "r", &missing("r", "4R"));
    }

    // GRAMMAR.md §7, "No knock-on errors": a part of another type has the type checker's error
    // alone.
    #[test]
    fn a_part_of_the_wrong_type_is_one_error() {
        for input in [
            "input n = 14 from 10% to 20 \"N\"",
            "input n = 14 from 1 to 20 step 0% \"N\"",
            "input n = 14 from [\"a\", 3] \"N\"",
            "input kind = \"EMA\" from [1, \"SMA\"] \"Kind\"",
        ] {
            let found = errors(input);
            assert_eq!(found.len(), 1, "{input}: {found:?}");
        }
    }

    // GRAMMAR.md §7, "No knock-on errors": a value of the wrong type for a function's parameter
    // has the type checker's error alone, whatever the built-in it's passed on to takes.
    #[test]
    fn a_value_of_the_wrong_type_through_a_function_is_one_error() {
        let not_a_fraction = "`blend`'s `p` takes a fraction; this is a number; write a fraction \
                              with `%`, such as `10%`";
        fails(
            "fn blend(p) = mix(down, up, p)\nlet c = blend(50)",
            "50",
            not_a_fraction,
        );
        fails(
            "fn blend(p) = mix(down, up, p)\ninput s = 50 \"S\"\nlet c = blend(s)",
            "s",
            not_a_fraction,
        );
        fails(
            "fn blend(p) = mix(down, up, p)\nlet c = blend(bar_index)",
            "bar_index",
            not_a_fraction,
        );
        fails(
            "fn f(n) = ema(close, n)\nlet c = f(50%)",
            "50%",
            "`f`'s `n` takes a number; this is a fraction; write it as the plain number `0.5`",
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
            "input length = 14 from 1 to 100 \"Length\"\nlet a = sma(close, length)\nlet b = \
             hma(close, length)",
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
             let c = close[back]\nplot(close, \"C\", offset: shift)\ninput mixed = 5 \"M\"\n\
             let d = close[mixed] + sma(close, mixed)\ninput share = 50% \"S\"\nlet e = mix(up, \
             down, share)",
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
        assert_eq!(limits("mixed"), Some((Some(1), Some(10_000))), "both");
        assert_eq!(limits("share"), None, "a share isn't a whole number");
        assert_eq!(limits("back"), Some((Some(0), None)), "an index");
        assert_eq!(limits("shift"), Some((None, None)), "an offset");
        assert_eq!(limits("other"), None, "used nowhere");
    }

    // BUILTINS.md §2: an input passed through a `let` that holds it is checked as if passed as
    // it is.
    #[test]
    fn an_input_through_a_let_is_checked_at_the_input() {
        let code = "input length = 50 from 1 to 20_000 \"L\"\nlet l = length\nlet m = (l)\nlet a = \
                    sma(close, m)";
        fails(
            code,
            "length",
            "`length` goes to 20,000, but `sma` on line 6 takes at most 10,000; write `to 10_000`",
        );
        let checked = passes(&code.replace("20_000", "100"));
        assert_eq!(checked.errors, [], "no errors");
        let id = declaration(&checked.source, &checked.names, "length");
        let limits = checked.constants.input_limits(id);
        assert_eq!(
            limits.map(|found| (found.from, found.to)),
            Some((Some(1), Some(10_000))),
            "the length's range"
        );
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

    // BUILTINS.md §2: `hline`'s price, `fade`'s opacity and `mix`'s share are constants, and
    // none is `na`.
    #[test]
    fn hline_fade_and_mix_take_constants() {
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
        fails(
            "hline(na, \"H\")",
            "na",
            "`hline`'s `price` can't be `na`; this one is na",
        );
        // ADR 0013: a result that isn't finite is `na`.
        fails(
            "hline(1e300 * 1e300, \"H\")",
            "1e300 * 1e300",
            "`hline`'s `price` can't be `na`; this one is na",
        );
        fails(
            "let c = fade(up, 0% / 0)",
            "0% / 0",
            "`fade`'s `opacity` can't be `na`; this one is na",
        );
        // Through a function's parameter, as a length's range goes (ADR 0006).
        fails(
            "fn faded(p) = fade(up, p)\nlet c = faded(0% / 0)",
            "0% / 0",
            "`faded`'s `p` sets `fade`'s `opacity` on line 3, which can't be `na`; this one is na",
        );
        fails(
            "input big = 1e300 \"Big\"\nhline(big * big, \"H\")",
            "big * big",
            "`hline`'s `price` can't be `na`; these settings make it na",
        );
    }

    // BUILTINS.md §2: the width of the bands is a constant too, of any size.
    #[test]
    fn the_width_of_bands_is_a_constant() {
        checks("input m = 2.5 \"M\"\nlet b = bbands(close, mult: m * 2)");
        checks("let k = keltner(close, mult: -1)\nlet s = supertrend(factor: 0)");
        let yourself = |builtin, changing, upper| {
            format!(
                "{}; for a width that changes from bar to bar, work out the bands yourself: the upper \
                 one is `{upper}`, and the lower one has `-` in place of `+`",
                not_constant(builtin, "mult", changing)
            )
        };
        for (call, changing, message) in [
            (
                "bbands(close, mult: close / 100)",
                "close / 100",
                yourself(
                    "bbands",
                    "close / 100",
                    "sma(src, length) + mult * stdev(src, length)",
                ),
            ),
            (
                "keltner(close, mult: volume)",
                "volume",
                yourself(
                    "keltner",
                    "volume",
                    "ema(src, length) + mult * atr(atr_length)",
                ),
            ),
            (
                "supertrend(factor: volume)",
                "volume",
                not_constant("supertrend", "factor", "volume"),
            ),
            (
                "supertrend(factor: na)",
                "na",
                "`supertrend`'s `factor` can't be `na`; this one is na".to_owned(),
            ),
        ] {
            fails(&format!("let b = {call}"), changing, &message);
        }
        // One that's assigned again has its own fix, so it doesn't get that for the bands too.
        fails(
            "let m = 2\nm = 3\nlet b = bbands(close, mult: m)",
            "m",
            "`bbands`'s `mult` must be a constant, and `m` is assigned on line 4, so it isn't one; give \
             the new value its own `let`",
        );
        // The way that works, and a `length` of the same call.
        checks("let upper = sma(close, 20) + volume * stdev(close, 20)");
        fails(
            "let b = bbands(close, length: bar_index)",
            "bar_index",
            &not_constant("bbands", "length", "bar_index"),
        );
    }

    const MIX_RANGE: &str = "`mix` needs `share` from 0% to 100%";

    // BUILTINS.md §2 and §5: `mix`'s share is a constant from 0% to 100%.
    #[test]
    fn mix_takes_a_share_from_0_to_100_percent() {
        checks("let a = mix(down, up, 0%)\nlet b = mix(down, up, 100%)");
        checks("let a = mix(down, up, 12.5%)\nlet b = mix(down, up, 7%)");
        fails(
            "let c = mix(down, up, 150%)",
            "150%",
            &format!("{MIX_RANGE}; this one is 150%"),
        );
        fails(
            "let c = mix(down, up, -10%)",
            "-10%",
            &format!("{MIX_RANGE}; this one is -10%"),
        );
        // Just past either end. The ends themselves pass, above.
        fails(
            "let c = mix(down, up, 100.5%)",
            "100.5%",
            &format!("{MIX_RANGE}; this one is 100.5%"),
        );
        fails(
            "let c = mix(down, up, -0.5%)",
            "-0.5%",
            &format!("{MIX_RANGE}; this one is -0.5%"),
        );
        fails(
            "let c = mix(down, up, 107%)",
            "107%",
            &format!("{MIX_RANGE}; this one is 107%"),
        );
        fails(
            "input s = 60% \"S\"\nlet c = mix(down, up, s * 2)",
            "s * 2",
            &format!("{MIX_RANGE}; these settings make it 120%"),
        );
        fails(
            "let c = mix(down, up, 0% / 0)",
            "0% / 0",
            "`mix`'s `share` can't be `na`; this one is na",
        );
        // Through a function's parameter, as a length's range goes (ADR 0006).
        fails(
            "fn blend(p) = mix(down, up, p)\nlet c = blend(150%)",
            "150%",
            "`blend`'s `p` sets `mix`'s `share` on line 3, which goes from 0% to 100%; this one is \
             150%",
        );
        checks("fn blend(p) = mix(down, up, p)\nlet c = blend(50%)");
        // A parameter that's both `fade`'s opacity and a share takes what both accept.
        fails(
            "fn both(p) = mix(fade(down, p), up, p)\nlet c = both(200%)",
            "200%",
            "`both`'s `p` sets `mix`'s `share` on line 3, which goes from 0% to 100%; this one is \
             200%",
        );
    }

    // BUILTINS.md §2 and §5: `fade`'s opacity has the range `mix`'s share has.
    #[test]
    fn fade_takes_an_opacity_from_0_to_100_percent() {
        checks("let a = fade(up, 0%)\nlet b = fade(up, 100%)");
        checks("input o = 50% from 0% to 100% \"O\"\nlet c = fade(up, o)");
        for (opacity, shown) in [("150%", "150%"), ("-0.5%", "-0.5%"), ("50% * 2.5", "125%")] {
            fails(
                &format!("let c = fade(up, {opacity})"),
                opacity,
                &format!("`fade` needs `opacity` from 0% to 100%; this one is {shown}"),
            );
        }
        fails(
            "input o = 150% \"O\"\nlet c = fade(up, o)",
            "o",
            "`o` defaults to 150%, but `fade` on line 4 takes at most 100%; write `= 100%`",
        );
    }

    // BUILTINS.md §13: the opacity of an area may change from bar to bar, and be `na`, but a
    // constant one goes from 0% to 100%.
    #[test]
    fn a_constant_opacity_is_from_0_to_100_percent() {
        for (name, call) in [
            ("fill", "fill(high, low, opacity: OPACITY)"),
            ("paint_background", "paint_background(up, opacity: OPACITY)"),
            ("paint_background", "paint_background(up, OPACITY)"),
            (
                "box",
                "when close > open {\nbox(bar_index, high, bar_index, low, opacity: OPACITY)\n}",
            ),
        ] {
            let with = |opacity: &str| call.replace("OPACITY", opacity);
            for allowed in ["0%", "100%", "0% / 0"] {
                checks(&with(allowed));
            }
            for varies in [
                "state o = 40%\no = 300%\n",
                "let o = if close > open then 10% else 200%\n",
            ] {
                checks(&format!("{varies}{}", with("o")));
            }
            for (opacity, shown) in [("150%", "150%"), ("-10%", "-10%")] {
                fails(
                    &with(opacity),
                    opacity,
                    &format!("`{name}` needs `opacity` from 0% to 100%; this one is {shown}"),
                );
            }
        }
        fails(
            "input o = 50% from 0% to 150% \"O\"\nfill(high, low, opacity: o)",
            "o",
            "`o` goes to 150%, but `fill` on line 4 takes at most 100%; write `to 100%`",
        );
    }

    /// The message for `builtin`'s title that isn't written out.
    fn title_not_written(builtin: &str) -> String {
        format!(
            "`{builtin}`'s `title` names its entry in the settings window, so it can't change; \
             write a text without a `{{…}}`, such as `\"Average\"`"
        )
    }

    // BUILTINS.md §13: a title is a text written out, without a `{…}`. The `row` and `column` of
    // `show`, and a marker's `text:`, may vary.
    #[test]
    fn titles_are_written_out() {
        checks("plot(close, \"A {{b}} \\\"c\\\"\")\nhline(70, (\"B\"))\nmarker(true, \"C\")");
        checks("let t = \"T\"\nshow(t, \"at {close}\", 1)\nmarker(true, \"M\", text: t)");
        for (name, call) in [
            ("plot", "plot(close, TITLE)"),
            ("hline", "hline(70, TITLE)"),
            ("marker", "marker(true, TITLE)"),
        ] {
            for title in [
                "\"Close at {close}\"",
                "t",
                "(t)",
                "if close > open then \"A\" else \"B\"",
            ] {
                fails(
                    &format!("let t = \"T\"\n{}", call.replace("TITLE", title)),
                    title,
                    &title_not_written(name),
                );
            }
        }
        // An output in a function has the placement rules' error alone.
        for code in [
            "fn f(x, t) {\n    plot(x, t)\n    return x\n}",
            "fn f(x) {\n    plot(x, \"A\")\n    return x\n}\nplot(close, \"A\")",
        ] {
            let found = errors(code);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(
                found[0]
                    .1
                    .starts_with("`plot` is an output, which a function can't call")
            );
        }
        // A title of another type has the type checker's error alone.
        assert_eq!(errors("plot(close, 5)").len(), 1);
    }

    // BUILTINS.md §13: no two titles match, whichever outputs they're on, and however they're
    // written. The error is at the second, and names the line of the first.
    #[test]
    fn no_two_titles_match() {
        checks("plot(close, \"A\")\nplot(open, \"a\")\nhline(1, \"A \")\nmarker(true, \"\")");
        let taken = |first: &str, line: u32| {
            format!(
                "the `{first}` on line {line} already has this title, and each title names one \
                 entry in the settings window; give this one a title of its own"
            )
        };
        fails(
            "plot(close, \"A\")\nplot(open, \"A\")",
            "\"A\"",
            &taken("plot", 3),
        );
        fails(
            "let a = 1\nhline(70, \"A{{\")\nmarker(true, \"\\u{41}{{\")",
            "\"\\u{41}{{\"",
            &taken("hline", 4),
        );
        let three = errors("plot(close, \"A\")\nmarker(true, \"A\")\nplot(open, \"A\")");
        let expected = ["\"A\"", "\"A\""].map(|text| (text.to_owned(), taken("plot", 3)));
        assert_eq!(three, expected, "each names the first");
    }

    // BUILTINS.md §2: a share that rounding leaves just outside 0% to 100% is refused, and the
    // message says so in place of its digits.
    #[test]
    fn a_share_just_outside_its_range_after_rounding() {
        let rounded = format!("{MIX_RANGE}; this one falls just outside after rounding");
        for share in ["100% - 90% - 10%", "5% + 55% + 30% + 10%"] {
            fails(&format!("let c = mix(down, up, {share})"), share, &rounded);
        }
        fails(
            "input a = 90% \"A\"\ninput b = 10% \"B\"\nlet c = mix(down, up, 100% - a - b)",
            "100% - a - b",
            &format!("{MIX_RANGE}; with these settings it falls just outside after rounding"),
        );
        fails(
            "fn blend(p) = mix(down, up, p)\nlet c = blend(100% - 90% - 10%)",
            "100% - 90% - 10%",
            "`blend`'s `p` sets `mix`'s `share` on line 3, which goes from 0% to 100%; this one \
             falls just outside after rounding",
        );
        // Further out, the digits say more.
        fails(
            "let c = mix(down, up, 400% / 3)",
            "400% / 3",
            &format!("{MIX_RANGE}; this one is 133.33333333333334%"),
        );
    }

    /// The message `check_argument_value` gives for `value`, passed to `builtin`'s `param` as the
    /// `n` in `sma(close, n)`, through the parameter of an `f(n)` or not.
    fn message_for(
        name: &str,
        param: &str,
        value: f64,
        from: ValueFrom,
        through: Option<Passed>,
    ) -> Option<String> {
        let found = builtin(name, LanguageVersion::V1).unwrap();
        let params = found.signature.unwrap().params;
        let taken = params.iter().find(|one| one.name == param).unwrap();
        check_argument_value(found, taken, value, from, through).map(|error| {
            CheckError::new(Span::new(16, 17), CheckErrorKind::Constant(error))
                .message("f(n)\nsma(close, n)")
                .to_string()
        })
    }

    // ADR 0014, "Compiling": the compiler checks a value it works out from the settings or a
    // parameter with the same function, so it refuses it in the same words.
    #[test]
    fn the_compiler_s_check_of_a_length_gives_the_pass_s_messages() {
        let sma = |value| message_for("sma", "length", value, ValueFrom::Literals, None);
        assert_eq!(sma(1.0), None, "the least");
        assert_eq!(sma(10_000.0), None, "the most");
        assert_eq!(
            sma(0.0),
            Some(format!("{SMA_RANGE}; this one is 0")),
            "below its range"
        );
        assert_eq!(
            sma(f64::NAN),
            Some(format!("{SMA_RANGE}; this one is na")),
            "`na`"
        );
        let through = Passed::new(Span::new(0, 1), Span::new(2, 3), Span::new(5, 8));
        assert_eq!(
            message_for(
                "sma",
                "length",
                10_001.0,
                ValueFrom::Settings,
                Some(through)
            ),
            Some(String::from(
                "`f`'s `n` sets `sma`'s `length` on line 2, which goes from 1 to 10,000; these \
                 settings make it 10,001"
            )),
            "through a parameter, from the settings"
        );
    }

    // BUILTINS.md §2 and §12: what each other kind of constant argument takes.
    #[test]
    fn the_compiler_s_check_of_the_other_arguments() {
        let check_value =
            |name, param, value| message_for(name, param, value, ValueFrom::Literals, None);
        let share = |value| check_value("mix", "share", value);
        assert_eq!((share(0.0), share(1.0)), (None, None), "the ends");
        assert_eq!(
            share(-1e-9),
            Some(format!("{MIX_RANGE}; this one is -1e-7%")),
            "too far out for rounding"
        );
        assert_eq!(
            share(-9e-10),
            Some(format!(
                "{MIX_RANGE}; this one falls just outside after rounding"
            )),
            "within rounding"
        );
        assert_eq!(check_value("plot", "offset", -5.0), None, "an offset");
        assert_eq!(check_value("at", "i", f64::NAN), None, "`na` as a place");
        assert!(check_value("at", "i", -1.0).is_some(), "a place below 0");
        assert!(
            check_value("hline", "price", f64::NAN).is_some(),
            "`na` as a price"
        );
        assert_eq!(check_value("hline", "price", -1.5), None, "any price");
        for value in [f64::NAN, -1.5] {
            assert_eq!(check_value("sma", "src", value), None, "a series");
        }
    }

    // BUILTINS.md §12: a place through a function's parameter says what it can't be.
    #[test]
    fn the_compiler_s_check_of_a_place_through_a_parameter() {
        let through = Passed::new(Span::new(0, 1), Span::new(2, 3), Span::new(5, 8));
        assert_eq!(
            message_for("at", "i", -1.0, ValueFrom::Literals, Some(through)),
            Some(String::from(
                "`f`'s `n` sets `at`'s `i` on line 2, which can't be below 0; this one is -1"
            ))
        );
    }

    // ADR 0013: a result that isn't finite is `na`, whatever takes it.
    #[test]
    fn the_compiler_s_checks_take_infinity_as_na() {
        for (name, param, accepts_na) in [
            ("sma", "length", false),
            ("plot", "offset", false),
            ("hline", "price", false),
            ("fade", "opacity", false),
            ("mix", "share", false),
            ("at", "i", true),
        ] {
            let message = |value| message_for(name, param, value, ValueFrom::Literals, None);
            let na = message(f64::NAN);
            assert_eq!(na.is_none(), accepts_na, "`na` as {name}'s {param}: {na:?}");
            assert!(
                na.as_ref()
                    .is_none_or(|text| text.ends_with("; this one is na")),
                "{na:?}"
            );
            for value in [f64::INFINITY, f64::NEG_INFINITY] {
                assert_eq!(message(value), na, "{value} as {name}'s {param}");
            }
        }
        for value in [f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                check_index_value(value),
                check_index_value(f64::NAN),
                "{value} as an index"
            );
        }
    }

    // LANGUAGE.md §3: a constant index is a whole number, 0 or more, and not `na`.
    #[test]
    fn the_compiler_s_check_of_an_index_gives_the_pass_s_errors() {
        assert_eq!(check_index_value(0.0), None, "this bar");
        assert_eq!(check_index_value(5.0), None, "a whole number");
        for (value, index) in [(-1.0, "0 - 1"), (1.5, "3 / 2"), (f64::NAN, "0 / 0")] {
            let checked = passes(&format!("let a = close[{index}]"));
            let error = check_index_value(value).unwrap();
            assert_eq!(
                checked.constants.errors()[0].kind,
                CheckErrorKind::History(error),
                "{index}"
            );
        }
    }

    // BUILTINS.md §2: an input passed as a share has its default, `from` and `to` from 0% to
    // 100%, with the error at the input.
    #[test]
    fn inputs_passed_as_shares() {
        checks("input s = 50% from 0% to 100% \"S\"\nlet c = mix(down, up, s)");
        checks("input s = 50% \"S\"\nlet c = mix(down, up, s)");
        fails(
            "input s = 150% \"S\"\nlet c = mix(down, up, s)",
            "s",
            "`s` defaults to 150%, but `mix` on line 4 takes at most 100%; write `= 100%`",
        );
        fails(
            "input s = -10% \"S\"\nlet c = mix(down, up, s)",
            "s",
            "`s` defaults to -10%, but `mix` on line 4 needs at least 0%; write `= 0%`",
        );
        fails(
            "input s = 50% from 0% to 150% \"S\"\nlet c = mix(down, up, s)",
            "s",
            "`s` goes to 150%, but `mix` on line 4 takes at most 100%; write `to 100%`",
        );
        fails(
            "input s = 50% from -10% to 100% \"S\"\nlet c = mix(down, up, s)",
            "s",
            "`s` starts at -10%, but `mix` on line 4 needs at least 0%; write `from 0%`",
        );
        // A `let` that holds the input counts as the input.
        fails(
            "input s = 150% \"S\"\nlet t = s\nlet c = mix(down, up, t)",
            "s",
            "`s` defaults to 150%, but `mix` on line 5 takes at most 100%; write `= 100%`",
        );
        // One error for the input, however often it's passed.
        assert_eq!(
            errors("input s = 150% \"S\"\nlet c = mix(down, up, s)\nlet d = mix(up, down, s)")
                .len(),
            1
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
            "`bars`'s `tf` must be a literal or an input, because the chart loads it before the \
             first bar; `tf` isn't one",
        );
        fails(
            "fn daily(t) = bars(t).close\nlet d = daily(1d)",
            "t",
            "`bars`'s `tf` must be a literal or an input, because the chart loads it before the \
             first bar; `t` isn't one",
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
            "`n` defaults to -2, but `remove` on line 6 needs at least 0; write `= 0`",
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
    fn constant_indexes_are_whole_numbers_from_0() {
        checks("input n = 3 \"N\"\nlet a = close[n]\nlet b = close[n * 2 - 1]");
        checks("let a = close[bar_index mod 2]");
        // 0 is this bar.
        checks("input n = 0 \"N\"\nlet a = close[n]");
        fails(
            "input n = -1 \"N\"\nlet a = close[n]",
            "n",
            "`n` defaults to -1, but `[…]` on line 4 needs at least 0; write `= 0`",
        );
        fails(
            "input n = 1 \"N\"\nlet a = close[n - 2]",
            "n - 2",
            "`[…]` counts bars back from 0, so `n - 2` would be a bar that hasn't happened yet; \
             write `1` for the bar before",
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

    /// What `ema`'s length on line `line` sets.
    fn sets_ema_length(line: u32) -> String {
        format!("sets `ema`'s `length` on line {line}")
    }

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
            &parameter_not_constant("f", "n", &sets_ema_length(3), "bar_index"),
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
            &format!("{EMA_OF}input len = 9 \"Len\"\nlet a = f(len - 9)"),
            "len - 9",
            "`f`'s `n` sets `ema`'s `length` on line 3, which goes from 1 to 10,000; these \
             settings make it 0",
        );
        // A plain input has its error at the input.
        fails(
            &format!("{EMA_OF}input len = 0 \"Len\"\nlet a = f(len)"),
            "len",
            "`len` defaults to 0, but `ema` on line 3 needs at least 1; write `= 1`",
        );
        fails(
            &format!("{EMA_OF}input len = 9 from 1 to 20_000 \"Len\"\nlet a = f(len)"),
            "len",
            "`len` goes to 20,000, but `ema` on line 3 takes at most 10,000; write `to 10_000`",
        );
    }

    /// A function whose parameter `n` is two lengths, on line 3: `sma`'s, from 1, and `hma`'s,
    /// from 2.
    const SMA_AND_HMA: &str = "fn f(n) = sma(close, n) + hma(close, n)\n";

    // ADR 0006, BUILTINS.md §2: a parameter used as several lengths takes what they all accept,
    // whatever their order, and an input passed for it gets that range.
    #[test]
    fn a_parameter_used_as_several_lengths_takes_what_they_all_accept() {
        checks(&format!("{SMA_AND_HMA}let a = f(2)"));
        fails(
            "fn f(n) = linreg(close, 5, n) + sma(close, n)\nlet a = f(0)",
            "0",
            "`f`'s `n` sets `sma`'s `length` on line 3, which goes from 1 to 10,000; this one \
             is 0",
        );
        fails(
            "fn f(n) = sma(close, n) + linreg(close, 5, n)\nlet a = f(0)",
            "0",
            "`f`'s `n` sets `sma`'s `length` on line 3, which goes from 1 to 10,000; this one \
             is 0",
        );
        fails(
            &format!("{SMA_AND_HMA}let a = f(1)"),
            "1",
            "`f`'s `n` sets `hma`'s `length` on line 3, which goes from 2 to 10,000; this one \
             is 1",
        );
        fails(
            &format!("{SMA_AND_HMA}input c = 5 from 1 to 10 \"L\"\nlet a = f(c)"),
            "c",
            "`c` starts at 1, but `hma` on line 3 needs at least 2; write `from 2`",
        );
        // Two functions down, each with one length.
        fails(
            "fn h(n) = hma(close, n)\nfn f(n) = sma(close, n)\nfn g(m) = f(m) + h(m)\nlet a = \
             g(1)",
            "1",
            "`g`'s `m` sets `hma`'s `length` on line 3, which goes from 2 to 10,000; this one \
             is 1",
        );
        let checked = passes(&format!("{SMA_AND_HMA}input c = 5 \"L\"\nlet a = f(c)"));
        assert_eq!(checked.errors, [], "no errors");
        let id = declaration(&checked.source, &checked.names, "c");
        let limits = checked.constants.input_limits(id);
        assert_eq!(
            limits.map(|found| (found.from, found.to)),
            Some((Some(2), Some(10_000))),
            "both lengths' range"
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
            &parameter_not_constant("g", "m", &sets_ema_length(3), "close"),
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
            &parameter_not_constant("g", "m", &sets_ema_length(3), "close"),
        );
        let through_let = "fn h(n) {\n    let m = n * 2\n    return ema(close, m)\n}\n";
        checks(&format!("{through_let}let a = h(3)"));
        fails(
            &format!("{through_let}let a = h(bar_index)"),
            "bar_index",
            &parameter_not_constant("h", "n", &sets_ema_length(5), "bar_index"),
        );
    }

    // ADR 0006: a `let` that holds a parameter as it is passes the parameter's range on, as the
    // parameter itself would.
    #[test]
    fn a_let_that_holds_a_parameter_passes_its_range_on() {
        let aliased = "fn k(n) {\n    let m = n\n    let o = (m)\n    return ema(close, o)\n}\n";
        checks(&format!("{aliased}let a = k(1)"));
        fails(
            &format!("{aliased}let a = k(0)"),
            "0",
            "`k`'s `n` sets `ema`'s `length` on line 6, which goes from 1 to 10,000; this one \
             is 0",
        );
        fails(
            &format!("{aliased}fn g(p) {{\n    let q = p\n    return k(q)\n}}\nlet a = g(0)"),
            "0",
            "`g`'s `p` sets `ema`'s `length` on line 6, which goes from 1 to 10,000; this one \
             is 0",
        );
        fails(
            &format!("{aliased}input len = 0 \"Len\"\nlet a = k(len)"),
            "len",
            "`len` defaults to 0, but `ema` on line 6 needs at least 1; write `= 1`",
        );
    }

    /// A function whose parameter `length` bounds a loop that keeps state, on line 3.
    const RATE: &str = "fn rate(src, length) {\n    let total = 0\n    for i in 0..length \
                        {\n        total += ema(src, 3)\n    }\n    return total\n}\n";

    // ADR 0006: a parameter that bounds a `for` holding a stateful call needs a constant from
    // every call, and a `let` that holds one is one (LANGUAGE.md §9).
    #[test]
    fn a_parameter_bound_needs_constants_from_every_call() {
        checks(&format!(
            "{RATE}input n = 9 \"N\"\nlet ten = 10\nlet a = rate(close, ten)\nlet b = rate(close, \
             n + 1)"
        ));
        let bound = |text: &str| {
            parameter_not_constant(
                "rate",
                "length",
                "sets the bounds of a `for` that keeps state",
                text,
            )
        };
        fails(
            &format!("{RATE}let a = rate(close, bar_index)"),
            "bar_index",
            &bound("bar_index"),
        );
        fails(
            &format!("{RATE}let n = 10\nn += 1\nlet a = rate(close, n)"),
            "n",
            &bound("n"),
        );
        // Through another function, the error is at the call that passes the value in.
        let outer = format!("{RATE}fn outer(m) = rate(close, m * 2)\n");
        checks(&format!("{outer}let a = outer(5)"));
        fails(
            &format!("{outer}let a = outer(close)"),
            "close",
            &parameter_not_constant(
                "outer",
                "m",
                "sets the bounds of a `for` that keeps state",
                "close",
            ),
        );
        // A `let` that holds the parameter passes the need on.
        fails(
            "fn r(n) {\n    let m = n\n    let t = 0\n    for i in 0..m {\n        t += ema(close, \
             3)\n    }\n    return t\n}\nlet a = r(bar_index)",
            "bar_index",
            &parameter_not_constant(
                "r",
                "n",
                "sets the bounds of a `for` that keeps state",
                "bar_index",
            ),
        );
        // A loop's variable isn't a constant, even in a loop that's unrolled.
        fails(
            &format!("{RATE}let t = 0\nfor i in 1..4 {{\n    t += rate(close, i)\n}}"),
            "i",
            &bound("i"),
        );
    }

    // ADR 0006: a parameter that's both a bound and a length is named for the first it's found
    // as, and takes the length's range.
    #[test]
    fn a_parameter_both_bound_and_length() {
        let both = "fn w(n) {\n    let t = 0\n    for i in 0..n {\n        t += ema(close, n)\n    \
                    }\n    return t\n}\n";
        checks(&format!("{both}let k = 3\nlet a = w(k)"));
        fails(
            &format!("{both}let a = w(volume)"),
            "volume",
            &parameter_not_constant(
                "w",
                "n",
                "sets the bounds of a `for` that keeps state",
                "volume",
            ),
        );
        fails(
            &format!("{both}let a = w(0)"),
            "0",
            "`w`'s `n` sets `ema`'s `length` on line 6, which goes from 1 to 10,000; this one \
             is 0",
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
        assert_eq!(check(&tree).constants().errors(), [], "nothing else");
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
            "input length = 0 \"Length\"\nlet a = sma(close, length)",
            "input length = 20_000 \"Length\"\nlet a = sma(close, length)",
            "let length = 14\nlength = 20\nlet a = ema(close, length)",
            "let a = sma(close, 0.1 * 3 * 10)",
            "hline(1e300 * 1e300, \"H\")",
            "input n = 5 from 10 to 20 \"N\"",
            "input n = 15 from 20 to 10 \"N\"",
            "input n = 14 step 0 \"N\"",
            "input kind = \"EMA\" from [\"SMA\", \"WMA\"] \"Kind\"",
            "let c = mix(down, up, 150%)",
            "let c = mix(down, up, 100% - 90% - 10%)",
            "input s = 60% \"S\"\nlet c = mix(down, up, s * 2)",
            "input s = 150% \"S\"\nlet c = mix(down, up, s)",
            "input s = 50% from 0% to 150% \"S\"\nlet c = mix(down, up, s)",
            "input s = 50% from -10% to 100% \"S\"\nlet c = mix(down, up, s)",
            "fn blend(p) = mix(down, up, p)\nlet c = blend(150%)",
            "fn f(n) = ema(close, n)\nlet a = f(bar_index)",
            "fn f(n) = ema(close, n)\nlet a = f(2.5)",
            "fn f(n) = ema(close, n)\nlet a = f(0)",
            &format!("{RATE}let a = rate(close, bar_index)"),
            "let c = fade(up, 150%)",
            "fill(high, low, opacity: 150%)",
            "plot(close, \"Close at {close}\")",
            "plot(low, \"Price\")\nplot(high, \"Price\")",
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
