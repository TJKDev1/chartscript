//! Every rule for where a statement or a call may go, with scripts that follow it and scripts
//! that break it, and the full text of each error (LANGUAGE.md §8 and §9; GRAMMAR.md §5, "Where
//! things may appear" and "Effects and state"; BUILTINS.md §2, §13 and §14; ADR 0003, ADR 0006
//! and ADR 0021). Then what the pass gives the compiler: each stateful call, each stateful
//! function and each loop it unrolls (ADR 0014, "Compiling").
//!
//! The code of each case goes after a version line and a strategy's header, so effects of every
//! kind may be used, and its first line is line 3.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_check::builtins::BUILTINS;
    use chartscript_check::{CheckErrorKind, DeclarationId, Names, Placement, StatefulKind, check};
    use chartscript_syntax::{NodeId, SyntaxKind, SyntaxTree, parse};

    const LANGUAGE_MD: &str = include_str!("../../../docs/LANGUAGE.md");

    /// What the passes give for a case.
    struct Case {
        /// The case's code after a version line and a header.
        source: String,
        tree: SyntaxTree,
        names: Names,
        placement: Placement,
        /// Every error of every pass, as the text each points at and its message.
        errors: Vec<(String, String)>,
    }

    /// What the passes give for `code`, after a version line and a header. It must parse.
    fn passes(code: &str) -> Case {
        let case = passes_of_script(format!("chartscript 1\nstrategy \"x\"\n{code}\n"));
        assert_eq!(case.tree.errors(), [], "{code} parses");
        case
    }

    /// What the passes give for the whole script `source`.
    fn passes_of_script(source: String) -> Case {
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        let names = checked.names().clone();
        let placement = checked.placement().clone();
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
            placement,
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

    /// The text of the node `id`.
    fn text(tree: &SyntaxTree, id: NodeId) -> &str {
        tree.node(id).unwrap().text()
    }

    const IF_EFFECT: &str = "`alert` can only be used inside `when`, not `if`; write `when` in \
                             place of `if`, and add `on every bar` to run it on every bar where \
                             the condition holds";

    // LANGUAGE.md §8: effects go inside `when`, at any depth.
    #[test]
    fn effects_go_inside_when() {
        checks("when close > open {\n    alert(\"Up\")\n}");
        checks(
            "when close > open {\n    if volume > 0 {\n        enter(long, size: 25%)\n    }\n    \
             for i in 0..3 {\n        label(\"L\")\n    }\n}",
        );
        fails(
            "alert(\"Up\")",
            "alert",
            "`alert` can only be used inside `when`; put it in a `when` block, with the condition \
             it should run on",
        );
        fails(
            "if close > open {\n    alert(\"Up\")\n}",
            "alert",
            IF_EFFECT,
        );
        // Pine's `strategy.entry` in an `if`, and in an `else` block.
        fails(
            "if close > open {\n    let a = 1\n} else {\n    alert(\"Down\")\n}",
            "alert",
            IF_EFFECT,
        );
        fails(
            "for i in 0..3 {\n    cancel()\n}",
            "cancel",
            "`cancel` can only be used inside `when`; put the `for` inside a `when` block",
        );
    }

    // LANGUAGE.md §9: a function can't call outputs or effects.
    #[test]
    fn a_function_calls_no_output_or_effect() {
        fails(
            "fn f(a) {\n    alert(\"x\")\n    return a\n}",
            "alert",
            "`alert` is an effect, which a function can't call; return a value, and call `alert` \
             in a `when` outside the function",
        );
        fails(
            "fn f(a) {\n    plot(a, \"A\")\n    return a\n}",
            "plot",
            "`plot` is an output, which a function can't call; return the value, and call `plot` \
             outside the function",
        );
    }

    // BUILTINS.md §13: outputs go at the top level, outside every block.
    #[test]
    fn outputs_go_at_the_top_level() {
        checks("plot(close, \"Close\")\nmarker(close > open, \"Up\")\nhline(50, \"Mid\")");
        fails(
            "if close > open {\n    plot(close, \"Close\")\n}",
            "plot",
            "`plot` goes outside every block, because it's a fixed entry in the settings window; \
             move it out of the `if`, and give it `na` on the bars it shouldn't draw, as in `if c \
             then x else na`",
        );
        fails(
            "when close > open {\n    marker(true, \"Up\")\n}",
            "marker",
            "`marker` goes outside every block, because it's a fixed entry in the settings window; \
             move it out of the `when`, and pass the condition as its first value",
        );
        fails(
            "for i in 0..3 {\n    paint_candles(up)\n}",
            "paint_candles",
            "`paint_candles` goes outside every block, because it's a fixed entry in the settings \
             window; move it out of the `for`, and give its colour `na` on the bars it shouldn't \
             paint",
        );
        fails(
            "if close > open {\n    hline(50, \"Mid\")\n}",
            "hline",
            "`hline` goes outside every block, because it's a fixed entry in the settings window; \
             move it out of the `if`",
        );
    }

    // GRAMMAR.md §5: `when` goes at the top level of a script.
    #[test]
    fn when_goes_at_the_top_level() {
        fails(
            "if close > open {\n    when volume > 0 {\n    }\n}",
            "when",
            "`when` only goes at the top level of a script, because each one remembers its \
             condition from the bar before; move it out of the `if`, and join the conditions \
             with `and`, as in `when a and b`",
        );
        fails(
            "when close > open {\n    when volume > 0 {\n    }\n}",
            "when",
            "`when` only goes at the top level of a script, because each one remembers its \
             condition from the bar before; move it out of the `when`, and join the conditions \
             with `and`, as in `when a and b`",
        );
        fails(
            "for i in 0..3 {\n    when volume > 0 {\n    }\n}",
            "when",
            "`when` only goes at the top level of a script, because each one remembers its \
             condition from the bar before; move it out of the `for`",
        );
        fails(
            "fn f(a) {\n    when a > 0 {\n    }\n    return a\n}",
            "when",
            "`when` only goes at the top level of a script, because each one remembers its \
             condition from the bar before; return a value, and use it in a `when` outside the \
             function",
        );
    }

    // GRAMMAR.md §5: `state` goes at the top level of a script or of a function.
    #[test]
    fn state_goes_outside_blocks() {
        checks("state s = 0\nfn f(a) {\n    state t = 0\n    t = t[1] + a\n    return t\n}");
        fails(
            "if close > open {\n    state s = 0\n}",
            "state",
            "`state` only goes at the top level of a script or of a function, because a `state` \
             in a block would start on whichever bar the block first runs; declare it above the \
             `if`, and assign it in the block",
        );
        fails(
            "fn f(a) {\n    for i in 0..a {\n        state s = 0\n    }\n    return a\n}",
            "state",
            "`state` only goes at the top level of a script or of a function, because a `state` \
             in a block would start on whichever bar the block first runs; declare it above the \
             `for`, and assign it in the block",
        );
    }

    // LANGUAGE.md §9: a function can't call itself. It can only call the functions above it, so
    // two can't call each other either.
    #[test]
    fn a_function_calls_no_function_of_its_own() {
        checks("fn f(a) = a + 1\nfn g(a) = f(a) * 2");
        fails(
            "fn f(a) = if a > 0 then f(a - 1) else 0",
            "f",
            "`f` can't call itself; loop with `for`, or keep a running value in a `state`",
        );
        fails(
            "fn f(a) = g(a)\nfn g(a) = f(a)",
            "g",
            "`g` is used before its declaration on line 4; move the declaration above this line",
        );
    }

    // LANGUAGE.md §9: a stateful call runs on every bar, so it goes outside `if` and `when`
    // blocks. The condition of a `when`, and of the first `if` in a chain, run on every bar.
    #[test]
    fn stateful_calls_go_outside_blocks() {
        checks(
            "let r = rsi(close, 14)\nif crossover(r, 70) {\n    let a = r[1]\n}\nwhen \
             crossunder(r, 30) {\n    alert(\"Down\")\n}",
        );
        fails(
            "if close > open {\n    let a = ema(close, 10)\n}",
            "ema",
            "`ema` has to run on every bar, so it can't be called inside `if`, which doesn't run \
             on every bar; put it in a `let` above the `if`",
        );
        fails(
            "if close > open {\n    let a = 1\n} else {\n    let b = sma(close, 5)\n}",
            "sma",
            "`sma` has to run on every bar, so it can't be called inside `if`, which doesn't run \
             on every bar; put it in a `let` above the `if`",
        );
        // LANGUAGE.md §11: `atr(14)` sits in a `let` above the `when`.
        fails(
            "when close > open {\n    enter(long, size: 25%, stop: atr(14) * 2)\n}",
            "atr",
            "`atr` has to run on every bar, so it can't be called inside `when`, which doesn't run \
             on every bar; put it in a `let` above the `when`",
        );
        // The outermost block is the one to move above.
        fails(
            "when close > open {\n    if volume > 0 {\n        let a = ema(close, 10)\n    }\n}",
            "ema",
            "`ema` has to run on every bar, so it can't be called inside `when`, which doesn't run \
             on every bar; put it in a `let` above the `when`",
        );
        // An `if` inside a block is in a branch, condition and all.
        fails(
            "if close > open {\n    if crossover(close, open) {\n    }\n}",
            "crossover",
            "`crossover` has to run on every bar, so it can't be called inside `if`, which doesn't \
             run on every bar; put it in a `let` above the `if`",
        );
    }

    // ADR 0021: an `else if` condition runs only when the conditions before it were false.
    #[test]
    fn stateful_calls_go_outside_else_if_conditions() {
        fails(
            "state trend = flat\nif crossover(close, open) {\n    trend = long\n} else if \
             crossunder(close, open) {\n    trend = short\n}",
            "crossunder",
            "`crossunder` has to run on every bar, so it can't be called in an `else if` \
             condition, which only runs when the conditions before it were false; put it in a \
             `let` above the `if`",
        );
    }

    // LANGUAGE.md §9: the branches of an `if` expression and the right side of `and` and `or`.
    #[test]
    fn stateful_calls_go_outside_branches() {
        checks("let a = if crossover(close, open) then 1 else 0");
        fails(
            "let a = if close > open then ema(close, 5) else 0",
            "ema",
            "`ema` has to run on every bar, so it can't be called in a branch of `if … then … \
             else`, which only runs when it's chosen; put it in a `let` above this line",
        );
        fails(
            "let a = if close > open then 1 else if rising(close, 3) then 2 else 0",
            "rising",
            "`rising` has to run on every bar, so it can't be called in a branch of `if … then … \
             else`, which only runs when it's chosen; put it in a `let` above this line",
        );
        fails(
            "let a = close > open and crossover(close, open)",
            "crossover",
            "`crossover` has to run on every bar, so it can't be called on the right of `and`, \
             which only runs when the left side is true; put it in a `let` above this line",
        );
        fails(
            "let a = close > open or crossover(close, open)",
            "crossover",
            "`crossover` has to run on every bar, so it can't be called on the right of `or`, \
             which only runs when the left side is false; put it in a `let` above this line",
        );
        checks("let a = crossover(close, open) and close > open");
    }

    // ADR 0003, GRAMMAR.md §5: history on a computed value is a stateful call, and history on a
    // name, a bar field or a field of `bars(…)` isn't.
    #[test]
    fn computed_history_goes_where_stateful_calls_go() {
        checks(
            "let s = close + open\nlet daily = bars(1d)\nif close > open {\n    let a = s[1] + \
             close[2] + daily.close[1] + bars(1d).close[1] + daily[1].close\n}",
        );
        fails(
            "if close > open {\n    let a = (close + open)[1]\n}",
            "(close + open)[1]",
            "`(close + open)[1]` reads the history of a computed value, which is kept from bar to \
             bar, so it can't be read inside `if`, which doesn't run on every bar; put the value \
             in a `let` above the `if`, and read that name's history",
        );
    }

    // LANGUAGE.md §9: history with `[0]` on a computed value counts too.
    #[test]
    fn computed_history_with_zero_is_stateful() {
        fails(
            "if close > open {\n    let a = (close + open)[0]\n}",
            "(close + open)[0]",
            "`(close + open)[0]` reads the history of a computed value, which is kept from bar to \
             bar, so it can't be read inside `if`, which doesn't run on every bar; put the value \
             in a `let` above the `if`, and read that name's history",
        );
    }

    // LANGUAGE.md §9: history with `[0]` on a parameter makes the function stateful too.
    #[test]
    fn parameter_history_with_zero_makes_a_function_stateful() {
        let checked = passes("fn f(a) = a[0]\nlet b = f(close)");
        assert_eq!(checked.errors, [], "no errors");
        assert!(
            checked
                .placement
                .is_stateful(declaration(&checked.source, &checked.names, "f")),
            "`f` reads its parameter's history"
        );
    }

    // GRAMMAR.md §5: a `when` in a block gets its own error, and the effects in it none.
    #[test]
    fn a_misplaced_when_hides_the_errors_of_its_effects() {
        let found =
            errors("if close > open {\n    when volume > 0 {\n        alert(\"x\")\n    }\n}");
        let texts: Vec<&str> = found.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(texts, ["when"], "{found:?}");
    }

    // LANGUAGE.md §9: one call's error covers the stateful calls in its arguments, which move with
    // it.
    #[test]
    fn one_error_for_nested_stateful_calls() {
        fails(
            "if close > open {\n    let a = ema(rsi(close, 14), 5)[1]\n}",
            "ema",
            "`ema` has to run on every bar, so it can't be called inside `if`, which doesn't run \
             on every bar; put it in a `let` above the `if`",
        );
    }

    // LANGUAGE.md §9: an error in a misplaced stateful call's arguments appears once the call is
    // moved.
    #[test]
    fn errors_in_a_misplaced_calls_arguments_appear_once_it_moves() {
        let inner = "ema(if close > open then rsi(close, 14) else 50, 5)";
        fails(
            &format!("if volume > 0 {{\n    let a = {inner}\n}}"),
            "ema",
            "`ema` has to run on every bar, so it can't be called inside `if`, which doesn't run \
             on every bar; put it in a `let` above the `if`",
        );
        fails(
            &format!("let a = {inner}"),
            "rsi",
            "`rsi` has to run on every bar, so it can't be called in a branch of `if … then … \
             else`, which only runs when it's chosen; put it in a `let` above this line",
        );
    }

    // LANGUAGE.md §9: each misplaced statement gets its own error.
    #[test]
    fn each_misplaced_statement_gets_its_own_error() {
        let found =
            errors("if close > open {\n    let a = ema(close, 5)\n    let b = sma(close, 5)\n}");
        let texts: Vec<&str> = found.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(texts, ["ema", "sma"], "one for each statement: {found:?}");
    }

    // ADR 0006: a function is stateful when it declares `state`, calls something stateful, or
    // reads the history of a parameter, of its own `let` or `state`, or of a computed value.
    #[test]
    fn stateful_functions_go_where_stateful_calls_go() {
        checks("fn mid(a, b) = (a + b) / 2\nif close > open {\n    let m = mid(high, low)\n}");
        let cases = [
            (
                "fn f(a) {\n    state s = 0\n    s = a\n    return s\n}",
                "f",
            ),
            ("fn f(a) = ema(a, 5)", "f"),
            ("fn f(a) = a[1]", "f"),
            ("fn f(a) = (a * 2)[1]", "f"),
            ("fn f(a) {\n    let b = a * 2\n    return b[1]\n}", "f"),
            (
                "fn f(a) {\n    let b = close * 2\n    return b[0] + a\n}",
                "f",
            ),
            ("fn g(a) = ema(a, 5)\nfn f(a) = g(a) + 1", "f"),
        ];
        for (function, name) in cases {
            let code = format!("{function}\nif close > open {{\n    let x = {name}(close)\n}}");
            assert_eq!(
                errors(&code),
                [(
                    name.to_owned(),
                    format!(
                        "`{name}` has to run on every bar, so it can't be called inside `if`, \
                         which doesn't run on every bar; put it in a `let` above the `if`"
                    )
                )],
                "for {code}"
            );
        }
    }

    // LANGUAGE.md §9: inside `for`, a stateful call needs constant bounds, the constants of
    // BUILTINS.md §2.
    #[test]
    fn stateful_calls_in_loops_need_constant_bounds() {
        checks(
            "input n = 5 \"N\"\nlet total = 0\nfor i in 0..n * 2 + 1 {\n    total += ema(close, \
             3)\n}\nfor i in -1..=(3 mod 2) {\n    total += sma(close, 2)\n}",
        );
        // A `let` that holds a constant and that nothing assigns is one.
        checks("let n = 3\nlet total = 0\nfor i in 0..n {\n    total += ema(close, 3)\n}");
        // Without a stateful call, any bounds do.
        checks("let total = 0\nfor i in 0..bar_index {\n    total += close[i]\n}");
        fails(
            "let n = bar_index\nlet total = 0\nfor i in 0..n {\n    total += ema(close, 3)\n}",
            "ema",
            "`ema` has to run on every bar, so it can't be called inside a `for` whose bounds \
             aren't constants, which can't be unrolled; put it in a `let` above the `for`, or make \
             the bounds constants",
        );
        // An input whose default is a series is a column, not a constant.
        fails(
            "input src = close \"Source\"\nlet total = 0\nfor i in 0..src {\n    total += \
             ema(close, 3)\n}",
            "ema",
            "`ema` has to run on every bar, so it can't be called inside a `for` whose bounds \
             aren't constants, which can't be unrolled; put it in a `let` above the `for`, or make \
             the bounds constants",
        );
        fails(
            "state xs = list(capacity: 5)\nlet total = 0\nfor x in xs {\n    total += ema(x, \
             3)\n}",
            "ema",
            "`ema` has to run on every bar, so it can't be called inside a `for` over a list, \
             whose number of items changes from bar to bar; put it in a `let` above the `for`, or \
             loop over a range with constant bounds",
        );
    }

    // BUILTINS.md §3: `all` goes only in `exit(all)`.
    #[test]
    fn all_goes_only_in_exit() {
        checks("when close < open {\n    exit(all)\n}");
        fails(
            "let a = all",
            "all",
            "`all` only goes in `exit(all)`, where it means both sides",
        );
    }

    // BUILTINS.md §3: `live` is the host's colour, so it goes nowhere, even where a call takes a
    // colour.
    #[test]
    fn live_goes_nowhere() {
        fails(
            "paint_candles(live)",
            "live",
            "`live` is the host's colour for live values, which a script can't use; pick another \
             colour, such as `accent`",
        );
        fails(
            "plot(close, \"Close\", color: live)",
            "live",
            "`live` is the host's colour for live values, which a script can't use; pick another \
             colour, such as `accent`",
        );
    }

    // ADR 0014, "Compiling": the stateful calls, the stateful functions and the loops to unroll.
    #[test]
    fn placement_lists_stateful_calls_functions_and_unrolled_loops() {
        let code = "fn plain(a) = a + 1\nfn kept(a) = ema(a, 5)\nlet a = kept(close) + \
                    plain(close) + (close + open)[1] + bars(1d).close[1]\nfor i in 0..3 {\n    \
                    let b = sma(close, 2)\n}\nfor i in 0..3 {\n    let c = close[i]\n}";
        let Case {
            source,
            tree,
            names,
            placement,
            errors: found,
        } = passes(code);
        assert_eq!(found, [], "no errors");
        let calls: Vec<(&str, StatefulKind)> = placement
            .stateful_calls()
            .iter()
            .map(|call| (text(&tree, call.node), call.kind))
            .collect();
        let kept = declaration(&source, &names, "kept");
        let builtin = |name: &str| {
            StatefulKind::Builtin(BUILTINS.iter().find(|entry| entry.name == name).unwrap())
        };
        assert_eq!(
            calls,
            [
                ("(a, 5)", builtin("ema")),
                ("(close)", StatefulKind::Function(kept)),
                ("[1]", StatefulKind::ComputedHistory),
                ("(close, 2)", builtin("sma")),
            ],
            "in node order"
        );
        assert!(placement.is_stateful(kept), "`kept` calls `ema`");
        let plain = declaration(&source, &names, "plain");
        assert!(!placement.is_stateful(plain), "`plain` keeps nothing");
        let loops: Vec<&str> = placement
            .unrolled_loops()
            .iter()
            .map(|node| {
                assert_eq!(tree.node(*node).unwrap().kind(), SyntaxKind::ForStmt);
                text(&tree, *node)
            })
            .collect();
        assert_eq!(
            loops,
            ["for i in 0..3 {\n    let b = sma(close, 2)\n}"],
            "the loop with a stateful call"
        );
    }

    // Each error of this pass is in LANGUAGE.md's tables, with its full text.
    #[test]
    fn every_message_is_in_the_docs() {
        let cases = [
            "alert(\"Up\")",
            "if close > open {\n    alert(\"Up\")\n}",
            "for i in 0..3 {\n    alert(\"Up\")\n}",
            "fn f(a) {\n    alert(\"x\")\n    return a\n}",
            "fn f(a) {\n    plot(a, \"A\")\n    return a\n}",
            "if close > open {\n    plot(close, \"Close\")\n}",
            "if close > open {\n    marker(true, \"Up\")\n}",
            "if close > open {\n    paint_candles(up)\n}",
            "if close > open {\n    hline(50, \"Mid\")\n}",
            "if close > open {\n    when volume > 0 {\n    }\n}",
            "for i in 0..3 {\n    when volume > 0 {\n    }\n}",
            "fn f(a) {\n    when a > 0 {\n    }\n    return a\n}",
            "if close > open {\n    state s = 0\n}",
            "fn f(a) = f(a)",
            "if close > open {\n    let a = ema(close, 10)\n}",
            "when close > open {\n    let a = atr(14)\n}",
            "if crossover(close, open) {\n} else if crossunder(close, open) {\n}",
            "let a = if close > open then ema(close, 5) else 0",
            "let a = close > open and crossover(close, open)",
            "let a = close > open or crossover(close, open)",
            "let n = bar_index\nfor i in 0..n {\n    let a = ema(close, 3)\n}",
            "state xs = list(capacity: 5)\nfor x in xs {\n    let a = ema(x, 3)\n}",
            "if close > open {\n    let a = (close + open)[1]\n}",
            "fn f(x, c) {\n    if c {\n        return 0\n    }\n    return ema(x, 5)\n}",
            "fn f(x, c) {\n    for i in 0..3 {\n        let a = ema(x, 5)\n        if c {\n            \
             return a\n        }\n    }\n    return x\n}",
            "fn f(x, c) {\n    if c {\n        return 0\n    }\n    state s = 0\n    return s\n}",
            "let a = all",
            "plot(close, \"Close\", color: live)",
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

    /// The function `f(x, c)` with `body`, and a call of it.
    fn with_body(body: &str) -> String {
        format!("fn f(x, c) {{\n{body}\n}}\nlet y = f(close, close > open)")
    }

    // LANGUAGE.md §9, ADR 0026: a `return` in a block may end the function early, so nothing after
    // it keeps state, wherever in the function the block is.
    #[test]
    fn no_stateful_calls_after_an_early_return() {
        let after = |a: &str, keyword: &str| {
            format!(
                "`ema` has to run on every bar, so it can't be called after {a} `{keyword}` with a \
                 `return` in it, which ends the function on some bars; put it in a `let` above \
                 that `{keyword}`"
            )
        };
        for body in [
            "if c { return 0 }\nreturn ema(x, 5)",
            "if c { return 0 }\nlet a = ema(x, 5)\nreturn a",
            "if c {\nlet b = 1\n} else { return 0 }\nreturn ema(x, 5)",
            "if c {\nfor i in 0..3 { return 0 }\n}\nreturn ema(x, 5)",
            // After the `return`, a block changes nothing: above the first `if` is what helps.
            "if c { return 0 }\nif x > 1 {\nlet a = ema(x, 5)\n}\nreturn 1",
            "if c { return 0 }\nlet a = if x > 1 then ema(x, 5) else 0\nreturn a",
            // The first of two early `return`s counts.
            "if c { return 0 }\nlet a = ema(x, 5)\nif a > 1 { return 1 }\nreturn a",
        ] {
            fails(&with_body(body), "ema", &after("an", "if"));
        }
        fails(
            &with_body("for i in 0..3 {\nif c { return 0 }\n}\nreturn ema(x, 5)"),
            "ema",
            &after("a", "for"),
        );
        fails(
            &with_body("if c { return 0 }\nreturn (x + 1)[1]"),
            "(x + 1)[1]",
            "`(x + 1)[1]` reads the history of a computed value, which is kept from bar to bar, so \
             it can't be read after an `if` with a `return` in it, which ends the function on some \
             bars; put the value in a `let` above that `if`, and read that name's history",
        );
        fails(
            &format!(
                "fn age() {{\nstate n = 0\nn = n[1] + 1\nreturn n\n}}\n{}",
                with_body("if c { return 0 }\nreturn age()")
            ),
            "age",
            &after("an", "if").replace("`ema`", "`age`"),
        );
    }

    // ADR 0026: another branch of the `if` that returns isn't after it. It only runs on some bars, as
    // any branch does.
    #[test]
    fn stateful_calls_in_the_other_branches() {
        fails(
            &with_body("if c { return 0 } else {\nlet a = ema(x, 5)\n}\nreturn 1"),
            "ema",
            "`ema` has to run on every bar, so it can't be called inside `if`, which doesn't run \
             on every bar; put it in a `let` above the `if`",
        );
        fails(
            &with_body("if c { return 0 } else if ema(x, 5) > 1 { return 1 }\nreturn 2"),
            "ema",
            "`ema` has to run on every bar, so it can't be called in an `else if` condition, which \
             only runs when the conditions before it were false; put it in a `let` above the \
             `if`",
        );
    }

    // ADR 0026: what comes before the `return`, or after one that ends the function on every bar,
    // or in another function, may keep state.
    #[test]
    fn stateful_calls_beside_an_early_return() {
        for body in [
            "let a = ema(x, 5)\nif c { return 0 }\nreturn a",
            "if ema(x, 5) > 1 { return 0 }\nreturn 1",
            "if c {\nlet b = 1\n}\nreturn ema(x, 5)",
            "return ema(x, 5)",
            "for i in 0..3 {\nlet t = ema(close, 5)\n}\nif c { return 0 }\nreturn x",
            "let a = x[1]\nif c { return 0 }\nreturn a + x[2]",
            // A loop's header is read before its first pass, so no `return` in the loop comes first.
            "for i in 0..ema(x, 5) {\nif c { return 0 }\n}\nreturn x",
            "for i in 0..3 {\nif x[i] > 1 { return x[i] }\n}\nreturn 0",
        ] {
            checks(&with_body(body));
        }
        checks(&format!(
            "{}\nfn g(x) = ema(x, 5)\nlet z = g(close) + ema(close, 3)",
            with_body("if c { return 0 }\nreturn 1")
        ));
    }

    // ADR 0026: any pass of a loop with a `return` in it may be the last, so a call above the
    // `return` misses bars too.
    #[test]
    fn no_stateful_calls_in_a_loop_with_a_return() {
        let message = "`ema` has to run on every bar, so it can't be called inside a `for` with a \
                       `return` in it, which ends the loop early on some bars; put it in a `let` \
                       above the `for`, or assign the result to a `let` declared above the `for`, \
                       and `return` it below the loop";
        for body in [
            "for i in 0..3 {\nlet a = ema(x, 5)\nif a > 1 { return a }\n}\nreturn 0",
            "for i in 0..3 {\nif c { return 0 }\nlet a = ema(x, 5)\n}\nreturn 0",
            "for i in 0..3 {\nreturn ema(x, 5)\n}\nreturn 0",
            "for i in 0..3 {\nfor j in 0..3 {\nlet a = ema(x, 5)\n}\nif c { return 0 }\n}\nreturn 0",
            "for i in 0..3 {\nfor j in 0..ema(x, 5) {\nlet a = j\n}\nif c { return 0 }\n}\nreturn 0",
        ] {
            fails(&with_body(body), "ema", message);
        }
        // A `return` in one loop doesn't end the one before it.
        checks(&with_body(
            "for i in 0..3 {\nlet a = ema(x, 5)\n}\nfor i in 0..3 {\nif c { return 0 }\n}\nreturn 0",
        ));
    }

    // ADR 0026: a `state` declared after an early `return` would start late, but one declared above
    // it may be assigned after it.
    #[test]
    fn state_and_an_early_return() {
        let message = "`state` can't be declared after an `if` with a `return` in it, because it \
                       would only start on the first bar that gets past the `return`; declare it \
                       above that `if`";
        fails(
            &with_body("if c { return 0 }\nstate s = 0\ns = s[1] + 1\nreturn s"),
            "state",
            message,
        );
        // Moving it out of its own block would still leave it after the `return`.
        fails(
            &with_body("if c { return 0 }\nif x > 1 {\nstate s = 0\n}\nreturn 1"),
            "state",
            message,
        );
        checks(&with_body(
            "state s = 0\nif c { return 0 }\ns = s[1] + 1\nreturn s",
        ));
        checks(&with_body("return 1\nstate s = 0"));
    }

    // GRAMMAR.md §7, "No knock-on errors": a `return` outside a function is an error of its own, and
    // ends nothing.
    #[test]
    fn a_return_outside_a_function_is_one_error() {
        for code in [
            "for i in 0..3 {\nlet a = ema(close, 3)\nif a > 1 { return a }\n}",
            "if close > open { return 1 }\nlet a = ema(close, 3)\nstate s = 0",
        ] {
            let source = format!("chartscript 1\nindicator \"x\"\n{code}\n");
            let tree = parse(&source).unwrap();
            let checked = check(&tree);
            let texts: Vec<&str> = checked
                .errors()
                .iter()
                .map(|error| error.span().text(&source))
                .collect();
            assert_eq!(texts, ["return"], "{code}");
        }
    }

    // GRAMMAR.md §7, "No knock-on errors": a `return` that couldn't be read ends nothing.
    #[test]
    fn a_skipped_return_is_no_early_return() {
        let source = format!(
            "chartscript 1\nindicator \"x\"\n{}\n",
            with_body("if c { return 1_ }\nreturn ema(x, 5)")
        );
        let tree = parse(&source).unwrap();
        assert_eq!(check(&tree).placement().errors(), [], "only the `1_`");
    }

    /// Every error of the whole script `source`, as the text each points at and its message.
    fn script_errors(source: &str) -> Vec<(String, String)> {
        passes_of_script(source.to_owned()).errors
    }

    /// The message for the strategy-only built-in `name` in an indicator.
    fn strategy_only(name: &str) -> String {
        format!(
            "`{name}` is for strategies only; start the script with `strategy \"…\"` in place of \
             `indicator \"…\"`"
        )
    }

    // BUILTINS.md §14 and §15: `enter`, `exit`, `cancel`, `position` and `equity` are for
    // strategies only.
    #[test]
    fn orders_and_the_position_are_for_strategies_only() {
        let code = "when close > open {\n    enter(long, size: 25%)\n    exit(all)\n    cancel()\n}\n\
                    let p = position.size + equity\n";
        let strategy = format!("chartscript 1\nstrategy \"s\"\n{code}");
        assert_eq!(script_errors(&strategy), [], "a strategy may use them");
        let indicator = format!("chartscript 1\nindicator \"i\"\n{code}");
        let expected: Vec<(String, String)> = ["enter", "exit", "cancel", "position", "equity"]
            .into_iter()
            .map(|name| (name.to_owned(), strategy_only(name)))
            .collect();
        assert_eq!(script_errors(&indicator), expected, "one error for each");
    }

    // An order outside `when` in an indicator gets the error for strategies only, not that one
    // too: moving it into `when` wouldn't help.
    #[test]
    fn an_order_outside_when_in_an_indicator_gets_one_error() {
        let source = "chartscript 1\nindicator \"i\"\nif close > open {\n    exit(long)\n}\n";
        assert_eq!(
            script_errors(source),
            [(String::from("exit"), strategy_only("exit"))]
        );
    }

    // GRAMMAR.md §5: every use of one gets the one error, whatever is done with it.
    #[test]
    fn every_use_of_a_strategy_value_in_an_indicator_is_one_error() {
        for (code, name) in [
            ("let p = equity[1]", "equity"),
            ("plot(position.size[1], \"P\")", "position"),
            ("show(\"E {equity}\", \"\", 1)", "equity"),
            ("fn f(x) {\nenter(long, size: 25%)\nreturn x\n}", "enter"),
            ("fn f(x) = x + equity", "equity"),
            ("let x = 1\nx = equity", "equity"),
        ] {
            let source = format!("chartscript 1\nindicator \"i\"\n{code}\n");
            assert_eq!(
                script_errors(&source),
                [(name.to_owned(), strategy_only(name))],
                "{code}"
            );
        }
    }

    // LANGUAGE.md §4: a built-in name can't be assigned, in a strategy either, so a `strategy`
    // header wouldn't help and that's the only error.
    #[test]
    fn assigning_a_strategy_value_gives_the_same_errors_in_every_script() {
        for code in [
            "equity = 100",
            "position += 1",
            "(equity) = 1",
            "position.size = 5",
        ] {
            let errors_with =
                |header: &str| script_errors(&format!("chartscript 1\n{header}\n{code}\n"));
            let in_a_strategy = errors_with("strategy \"s\"");
            assert!(!in_a_strategy.is_empty(), "{code} is an error");
            assert_eq!(errors_with("indicator \"i\""), in_a_strategy, "{code}");
        }
        let value = "chartscript 1\nindicator \"i\"\nequity = equity\n";
        let messages: Vec<String> = script_errors(value).into_iter().map(|(_, m)| m).collect();
        assert_eq!(messages.len(), 2, "the target and the value: {messages:?}");
        assert_eq!(messages[1], strategy_only("equity"), "the value is a use");
    }

    // LANGUAGE.md §4: a script that declares `position` has the error for that alone, not one for
    // each use.
    #[test]
    fn a_declared_position_is_one_error() {
        let source = "chartscript 1\nindicator \"i\"\nlet position = 1\nplot(position, \"P\")\n";
        let found = script_errors(source);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, "position", "at the declaration");
        assert!(!found[0].1.contains("strategies"), "{found:?}");
    }

    // GRAMMAR.md §3: a script with no header is a syntax error, which is all that's said, since the
    // header it needs may be a strategy's.
    #[test]
    fn a_script_with_no_header_may_use_strategy_values() {
        let found = script_errors("chartscript 1\nlet p = position.size\n");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].1.contains("the header"), "{found:?}");
    }

    // BUILTINS.md §14 and §15: a library's functions serve indicators too, so they can't use what's
    // for strategies only either.
    #[test]
    fn a_library_cant_use_orders_or_the_position() {
        let source = "chartscript 1\nlibrary \"l\" version 1.0\nexport fn f(x) = x + position.size\n\
                      export fn g(x) {\n    cancel()\n    return x\n}\n";
        let others = "chartscript 1\nlibrary \"l\" version 1.0\nexport fn f(x) {\n    \
                      enter(long, size: 25%)\n    return x + equity\n}\n";
        let named: Vec<String> = script_errors(others)
            .into_iter()
            .map(|(at, _)| at)
            .collect();
        assert_eq!(named, ["enter", "equity"], "one error for each");
        assert_eq!(
            script_errors(source),
            [
                (
                    String::from("position"),
                    String::from(
                        "`position` is for strategies only, so a library can't read it; give \
                         the function a parameter, and pass the value in from the strategy"
                    )
                ),
                (
                    String::from("cancel"),
                    String::from(
                        "`cancel` is for strategies only, so a library can't call it; return a \
                         value from the function, and call `cancel` in a `when` in the strategy"
                    )
                ),
            ]
        );
    }

    // LANGUAGE.md §11: the messages for strategies only are in its table.
    #[test]
    fn strategy_only_messages_are_in_the_docs() {
        let cases = [
            "chartscript 1\nindicator \"i\"\nwhen close > open {\n    enter(long, size: 25%)\n}\n",
            "chartscript 1\nlibrary \"l\" version 1.0\nexport fn f(x) = x + position.size\n",
            "chartscript 1\nlibrary \"l\" version 1.0\nexport fn g(x) {\n    cancel()\n    return x\n}\n",
        ];
        for source in cases {
            let found = script_errors(source);
            assert_eq!(found.len(), 1, "{source}: {found:?}");
            let message = &found[0].1;
            assert!(
                LANGUAGE_MD.contains(&format!("| {message} |")),
                "LANGUAGE.md has `{message}`"
            );
        }
    }

    // ADR 0015: a statement with a syntax error is skipped, so it gives one error, the parser's.
    #[test]
    fn statements_with_syntax_errors_are_skipped() {
        let source = "chartscript 1\nstrategy \"x\"\nalert(\"x\") y\nif close > open {\n    \
                      state s = 0 z\n}\n";
        let tree = parse(source).unwrap();
        assert_eq!(tree.errors().len(), 2, "two syntax errors");
        assert_eq!(check(&tree).placement().errors(), [], "nothing more");
    }

    // LANGUAGE.md §9: history on a function's own `let` makes it stateful, because each call keeps
    // its own copy of that history. History on an input or a bar field doesn't.
    #[test]
    fn history_of_a_functions_own_let_makes_it_stateful() {
        let own = "fn h(x) {\n    let y = x * 2\n    return y[1]\n}\n";
        checks(&format!("{own}let a = h(close)"));
        fails(
            &format!("{own}if close > open {{\n    let a = h(close)\n}}"),
            "h",
            "`h` has to run on every bar, so it can't be called inside `if`, which doesn't run on \
             every bar; put it in a `let` above the `if`",
        );
        fails(
            "fn h2() {\n    let y = close * 2\n    return y[1]\n}\nlet a = close > open and h2() > 1",
            "h2",
            "`h2` has to run on every bar, so it can't be called on the right of `and`, which only \
             runs when the left side is true; put it in a `let` above this line",
        );
        checks(
            "input n = 5 \"N\"\nfn f(a) = a + n[1] + close[1]\nif close > open {\n    let c = \
             f(close)\n}",
        );
    }

    // LANGUAGE.md §7: both sides of `??` run on every bar, so a stateful call may go on its right.
    #[test]
    fn stateful_calls_go_on_the_right_of_coalesce() {
        let checked = passes("let a = close[1] ?? ema(close, 10)");
        assert_eq!(checked.errors, [], "no errors");
        assert_eq!(checked.placement.stateful_calls().len(), 1, "`ema`");
    }

    // BUILTINS.md §2: only arithmetic keeps a constant a constant, so `??` and `not` don't.
    #[test]
    fn only_arithmetic_keeps_a_bound_constant() {
        let message = "`ema` has to run on every bar, so it can't be called inside a `for` whose bounds \
                       aren't constants, which can't be unrolled; put it in a `let` above the \
                       `for`, or make the bounds constants";
        fails(
            "input n = 5 \"N\"\nlet t = 0\nfor i in 0..(n ?? 3) {\n    t += ema(close, 3)\n}",
            "ema",
            message,
        );
        let found = errors("let t = 0\nfor i in 0..(not true) {\n    t += ema(close, 3)\n}");
        assert!(
            found.contains(&(String::from("ema"), String::from(message))),
            "{found:?}"
        );
    }

    // Each error points at the placement pass's own kind, so a driver can tell them apart.
    #[test]
    fn placement_errors_have_their_own_kind() {
        let placement = passes("alert(\"Up\")").placement;
        assert!(
            matches!(placement.errors()[0].kind, CheckErrorKind::Placement(_)),
            "{:?}",
            placement.errors()
        );
        assert_eq!(placement.more_errors(), 0, "one error");
    }
}
