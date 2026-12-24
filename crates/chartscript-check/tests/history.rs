//! Every rule for history, `state` reads and `na`, with scripts that follow it and scripts that
//! break it, and the full text of each error (LANGUAGE.md §3, §5 and §6; GRAMMAR.md §5, "History
//! and data"; ADR 0003, ADR 0005 and ADR 0007). Then what the pass gives the compiler: each read
//! of history and how far back it goes (ADR 0014, "Memory").
//!
//! The code of each case goes after a version line and an indicator's header, so its first line is
//! line 3.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_check::{
        CheckErrorKind, DeclarationId, Depth, History, HistoryOf, Names, Types, check_history,
        check_types, resolve_names,
    };
    use chartscript_syntax::ast::{AssignStmt, AstNode};
    use chartscript_syntax::{SyntaxKind, SyntaxTree, parse};

    const LANGUAGE_MD: &str = include_str!("../../../docs/LANGUAGE.md");

    /// What the passes give for a case.
    struct Checked {
        /// The case's code after a version line and a header.
        source: String,
        tree: SyntaxTree,
        names: Names,
        types: Types,
        history: History,
    }

    /// What the passes give for `code`, after a version line and a header. It must parse.
    fn passes(code: &str) -> Checked {
        let source = format!("chartscript 1\nindicator \"x\"\n{code}\n");
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors(), [], "{code} parses");
        let names = resolve_names(&tree);
        let types = check_types(&tree, &names);
        let history = check_history(&tree, &names, &types);
        Checked {
            source,
            tree,
            names,
            types,
            history,
        }
    }

    /// Every error of `code`, of every pass, as the text each points at and its message.
    fn errors(code: &str) -> Vec<(String, String)> {
        let Checked {
            source,
            names,
            types,
            history,
            ..
        } = passes(code);
        names
            .errors()
            .iter()
            .chain(types.errors())
            .chain(history.errors())
            .map(|error| {
                let text = error.span.text(&source).to_owned();
                (text, error.message(&source).to_string())
            })
            .collect()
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

    // LANGUAGE.md §3: a constant index counts bars back from 0, so it's 0 or more.
    #[test]
    fn a_negative_literal_index_is_an_error() {
        checks("let a = close[0] + close[1] + close[(2)] + close[-0] + close[10_000] + close[--1]");
        // A computed index below 0 gives the empty value when the script runs.
        checks("input n = 2 \"N\"\nlet a = close[n] + close[n - 3] + close[bar_index mod 3]");
        fails(
            "let a = close[-1]",
            "-1",
            "`[…]` counts bars back from 0, so `-1` would be a bar that hasn't happened yet; \
             write `1` for the bar before",
        );
        fails(
            "let a = close[(-2)]",
            "(-2)",
            "`[…]` counts bars back from 0, so `(-2)` would be a bar that hasn't happened yet; \
             write `1` for the bar before",
        );
        fails(
            "let a = close[-1.5]",
            "-1.5",
            "`[…]` counts bars back from 0, so `-1.5` would be a bar that hasn't happened yet; \
             write `1` for the bar before",
        );
    }

    // LANGUAGE.md §3: a constant index counts whole bars back.
    #[test]
    fn a_fractional_literal_index_is_an_error() {
        checks("let a = close[2.0] + close[1e2] + close[100e-2]");
        // A computed index is rounded down when the script runs.
        checks("let a = close[bar_index / 2]");
        fails(
            "let a = close[1.5]",
            "1.5",
            "`[…]` counts whole bars back, and `1.5` isn't a whole number; write a whole number, \
             such as `1`",
        );
        fails(
            "let a = close[1e-1]",
            "1e-1",
            "`[…]` counts whole bars back, and `1e-1` isn't a whole number; write a whole number, \
             such as `1`",
        );
    }

    // LANGUAGE.md §5, "Every per-bar value is a series": `x[na]` counts no bars. A literal `na`
    // is a constant that isn't a whole number, so it's an error (GRAMMAR.md §5).
    #[test]
    fn na_is_not_an_index() {
        fails(
            "let a = close[na]",
            "na",
            "`[na]` counts no bars, so it always gives the empty value; write a whole number of \
             bars back, such as `1`",
        );
        fails(
            "let a = close[-(na)]",
            "-(na)",
            "`[na]` counts no bars, so it always gives the empty value; write a whole number of \
             bars back, such as `1`",
        );
        // A computed index that is `na` gives the empty value when the script runs.
        checks("let n = na\nlet a = close[n]");
    }

    // LANGUAGE.md §5: any expression has a history, of the same type.
    #[test]
    fn every_per_bar_value_has_history() {
        checks("let r = rsi(close, 14)[3]\nlet up_before = (close > open)[1]");
        checks("let t = \"a\"\nlet u = t[1]\nlet c = (if close > open then up else down)[1]");
        checks("state s = flat\ns = long\nlet before = s[1]");
        checks("let daily = bars(1d)\nlet a = daily[1].close + daily.close[2]");
        checks("let p = record(price: high, bar: bar_index)\nlet a = p[1].price + p.bar[1]");
        checks("fn f(src) = src[1] + src[2]\nlet a = f(close)");
        checks("let a = close[1][2]");
    }

    // LANGUAGE.md §5, "Lists": a list can't be read with history.
    #[test]
    fn a_list_has_no_history() {
        checks("state xs = list(capacity: 5)\nxs.push(close)\nlet a = xs.at(1)");
        fails(
            "state pivots = list(capacity: 5)\npivots.push(close)\nlet a = pivots[1]",
            "pivots[1]",
            "a list has no history, so `[…]` can't read it; read an item with `pivots.at(1)`, or \
             keep a value in a `state` to read it on later bars",
        );
        // One error for a chain of reads of a list.
        fails(
            "state xs = list(capacity: 5)\nxs.push(close)\nlet a = xs[1][2]",
            "xs[1]",
            "a list has no history, so `[…]` can't read it; read an item with `xs.at(1)`, or \
             keep a value in a `state` to read it on later bars",
        );
        // A method reads the list itself, so it's the same read, and that's the only error.
        for call in ["at(0)", "size()", "push(2)", "set(0, 2)", "clear()"] {
            let before = if call.starts_with("at") || call.starts_with("size") {
                "let a = "
            } else {
                ""
            };
            fails(
                &format!("state xs = list(capacity: 5)\nxs.push(close)\n{before}xs[1].{call}"),
                "xs[1]",
                "a list has no history, so `[…]` can't read it; read an item with `xs.at(1)`, or \
                 keep a value in a `state` to read it on later bars",
            );
        }
        // A built-in that gives a list too.
        fails(
            "let a = intrabars(1m)[0]",
            "intrabars(1m)[0]",
            "a list has no history, so `[…]` can't read it; read an item with \
             `intrabars(1m).at(0)`, or keep a value in a `state` to read it on later bars",
        );
    }

    // LANGUAGE.md §5 and ADR 0005: a list keeps its items and gives an empty value past its end, which a setting
    // doesn't have, so an item can't be one. A `push` in a function says so once a call passes one.
    #[test]
    fn a_setting_is_no_item_of_a_list() {
        for (setting, name) in [
            ("dashed", "a dash"),
            ("steps", "a plot kind"),
            ("square", "a marker shape"),
            ("above", "a place"),
            ("1h", "a timeframe"),
            ("5%", "a fraction"),
            ("if close > 1 then dashed else solid", "a dash"),
        ] {
            for method in ["push", "set"] {
                let place = if method == "set" { "0, " } else { "" };
                fails(
                    &format!("let xs = list(capacity: 2)\nxs.{method}({place}{setting})"),
                    setting,
                    &format!(
                        "{name} is a setting, which has no history; pass `{method}` a number, bool, text, colour or \
                         side"
                    ),
                );
            }
        }
        fails(
            "fn f(v) {\n    let xs = list(capacity: 2)\n    xs.push(v)\n    return 0\n}\nlet n = f(dashed)",
            "v",
            "a dash is a setting, which has no history; pass `push` a number, bool, text, colour or side",
        );
        fails(
            "let xs = list(capacity: 2)\nxs.push(record(price: high, look: record(style: dashed)))",
            "record(price: high, look: record(style: dashed))",
            "this record's `look.style` is a dash, a setting with no history; pass `push` a record without it",
        );
        // An item with an error of its own gets no second one from the list.
        fails(
            "let xs = list(capacity: 2)\nxs.push(value_when(close > open, dashed))",
            "dashed",
            "a dash is a setting, which has no history; pass `value_when` a number, bool, text, colour or side",
        );
        fails(
            "let xs = list(capacity: 2)\nxs.push(dashed[1])",
            "dashed[1]",
            "a dash is a setting, which has no history; remove `[1]`",
        );
        for item in ["1", "true", "\"a\"", "up", "long", "record(a: 1, b: up)"] {
            checks(&format!(
                "let xs = list(capacity: 2)\nxs.push({item})\nxs.set(0, {item})"
            ));
        }
    }

    // ADR 0005: dashes, kinds, shapes, places, timeframes, fractions, risks and symbols are
    // settings, which have no history, even when an `if` expression picks one.
    #[test]
    fn a_setting_has_no_history() {
        fails(
            "input tf = 1h \"Timeframe\"\nlet a = tf[1]",
            "tf[1]",
            "a timeframe is a setting, which has no history; remove `[1]`",
        );
        fails(
            "let share = (if close > open then 10% else 20%)[2]",
            "(if close > open then 10% else 20%)[2]",
            "a fraction is a setting, which has no history; remove `[2]`",
        );
        fails(
            "let style = dashed\nlet a = style[1]",
            "style[1]",
            "a dash is a setting, which has no history; remove `[1]`",
        );
    }

    // ADR 0007: history on a record is per field, so a record with a field that has no history
    // can't be read whole, but its other fields can.
    #[test]
    fn a_record_with_a_setting_has_history_only_in_its_other_fields() {
        checks("let p = record(price: high, style: dashed)\nlet a = p[1].price");
        fails(
            "let p = record(price: high, style: dashed)\nlet a = p[1]",
            "p[1]",
            "this record's `style` is a dash, a setting with no history; read the history of a \
             field that has it, as in `p[1].price`",
        );
        // The fix reads a field inside another record when the record has none of its own.
        fails(
            "let r = record(s: dashed, inner: record(p: close))\nlet a = r[1]",
            "r[1]",
            "this record's `s` is a dash, a setting with no history; read the history of a field \
             that has it, as in `r[1].inner.p`",
        );
        checks("let r = record(s: dashed, inner: record(p: close))\nlet a = r[1].inner.p");
        fails(
            "let p = record(price: high, style: dashed)\nlet a = p[1].style",
            "p[1]",
            "a dash is a setting, which has no history; remove `[1]`",
        );
        fails(
            "let p = record(inner: record(style: dashed))\nlet a = p[1]",
            "p[1]",
            "this record's `inner.style` is a dash, a setting with no history; remove `[1]`",
        );
    }

    // ADR 0005: `value_when` reads the past too, so its `src` can't be a setting either, or a record with
    // one. A call can make it one after the `value_when`.
    #[test]
    fn value_when_keeps_no_setting() {
        checks("let a = value_when(close > open, record(price: close, side: long, tint: up))");
        // The other arguments keep nothing, and other built-ins take a setting.
        checks("plot(close, \"C\", dash: dashed)");
        for (code, at, name) in [
            (
                "let a = value_when(close > open, dashed)",
                "dashed",
                "a dash",
            ),
            ("let a = value_when(close > open, 1h)", "1h", "a timeframe"),
            ("let a = value_when(close > open, 10%)", "10%", "a fraction"),
            (
                "fn keep(v) = value_when(close > open, v)\nlet k = keep(dashed)",
                "v",
                "a dash",
            ),
        ] {
            let message = format!(
                "{name} is a setting, which has no history; pass `value_when` a number, bool, \
                 text, colour or side"
            );
            fails(code, at, &message);
        }
        fails(
            "let p = record(price: high, style: dashed)\nlet a = value_when(close > open, p)",
            "p",
            "this record's `style` is a dash, a setting with no history; pass `value_when` a \
             record without it",
        );
        fails(
            "let a = value_when(close > open, record(inner: record(style: dashed)))",
            "record(inner: record(style: dashed))",
            "this record's `inner.style` is a dash, a setting with no history; pass \
             `value_when` a record without it",
        );
    }

    // GRAMMAR.md §5, "History and data": `x[n]` isn't allowed on a name declared inside an `if`,
    // `when` or `for` block.
    #[test]
    fn a_name_declared_in_a_block_has_no_history() {
        checks("let y = 0\nif close > open {\n    y = 1\n}\nlet z = y[1]");
        checks("fn f(len) {\n    let total = close + len\n    return total[1]\n}\nlet a = f(1)");
        // A statement before the name, and a block closed before the read, change nothing.
        checks("if close > open {\n}\nlet y = 1\nlet z = y[1]");
        fails(
            "if close > open {\n    let x = 1\n    let y = 1\n    let z = y[1]\n}",
            "y",
            "`y` is declared inside `if`, so it has no history; declare it above the `if` with \
             `let`, and assign it in the block",
        );
        fails(
            "if close > open {\n    let y = 1\n    let z = y[1]\n}",
            "y",
            "`y` is declared inside `if`, so it has no history; declare it above the `if` with \
             `let`, and assign it in the block",
        );
        fails(
            "if close > open {\n} else {\n    let y = 1\n    let z = y[1]\n}",
            "y",
            "`y` is declared inside `if`, so it has no history; declare it above the `if` with \
             `let`, and assign it in the block",
        );
        fails(
            "when close > open {\n    let y = record(x: 1)\n    let z = y.x[1]\n}",
            "y",
            "`y` is declared inside `when`, so it has no history; declare it above the `when` \
             with `let`, and assign it in the block",
        );
        fails(
            "for i in 0..3 {\n    let y = close\n    if y > 0 {\n        let z = y[1]\n    }\n}",
            "y",
            "`y` is declared inside `for`, so it has no history; declare it above the `for` with \
             `let`, and assign it in the block",
        );
        // A name in brackets is the name.
        fails(
            "if close > open {\n    let y = close\n    let q = (y)[1]\n}",
            "y",
            "`y` is declared inside `if`, so it has no history; declare it above the `if` with \
             `let`, and assign it in the block",
        );
    }

    // GRAMMAR.md §5, "History and data": `x[n]` isn't allowed on a loop's variable.
    #[test]
    fn a_loop_variable_has_no_history() {
        checks("for i in 0..3 {\n    let a = close[i]\n}");
        fails(
            "for i in 0..3 {\n    let z = i[1]\n}",
            "i",
            "`i` is a loop variable, which has no history; use it as an index instead, as in \
             `close[i]`",
        );
        fails(
            "for i in 0..3 {\n    let q = ((i))[1]\n}",
            "i",
            "`i` is a loop variable, which has no history; use it as an index instead, as in \
             `close[i]`",
        );
    }

    // ADR 0003: a bare read of a `state` before the first statement that assigns it, in source
    // order, is an error that suggests `x[1]`.
    #[test]
    fn a_bare_state_read_before_its_first_assignment_is_an_error() {
        checks("state peak = na\npeak = max(peak[1] ?? high, high)\nplot(peak, \"Peak\")");
        checks("state streak = 0\nstreak = streak[1] + 1\nstreak += 1");
        checks("state c = 0\nif close > open {\n    c = 1\n} else {\n    let y = c\n}");
        // Lists are exempt.
        checks("state xs = list(capacity: 5)\nlet n = xs.size()\nxs.push(close)");
        // A `state` that nothing assigns keeps its initial value, so a bare read is that value.
        checks("state first = time\nplot(first, \"First\")");
        // A name in brackets is the name, so `(c)[1]` is `c[1]`.
        checks("state c = 0\nlet z = (c)[1]\nc = 1");
        fails(
            "state peak = na\nlet a = peak\npeak = high",
            "peak",
            "`peak` is a `state`, and this reads it before line 5 assigns it; write `peak[1]` \
             for its value on the bar before",
        );
        // ADR 0003's own example: the read on the right comes before the assignment is done.
        fails(
            "input loss = 1 \"Loss\"\nstate stop = 0\nstop = if close > stop[1] then max(stop, \
             close - loss) else close + loss",
            "stop",
            "`stop` is a `state`, and this reads it before line 5 assigns it; write `stop[1]` \
             for its value on the bar before",
        );
        // In a condition, a loop or a record's field, too.
        fails(
            "state p = record(a: 1)\nif p.a > 0 {\n    p = record(a: 2)\n}",
            "p",
            "`p` is a `state`, and this reads it before line 5 assigns it; write `p[1]` for its \
             value on the bar before",
        );
        fails(
            "fn f() {\n    state n = 0\n    let a = n\n    n = 1\n    return a\n}\nlet b = f()",
            "n",
            "`n` is a `state`, and this reads it before line 6 assigns it; write `n[1]` for its \
             value on the bar before",
        );
        // A name `=` assigns to another is read.
        fails(
            "state s = 0\nlet x = 0\nx = s\ns = 1",
            "s",
            "`s` is a `state`, and this reads it before line 6 assigns it; write `s[1]` for its \
             value on the bar before",
        );
        // `x[0]` is this bar's value, so it's a bare read too.
        fails(
            "state s = 0\nlet a = (s)[0]\ns = 1",
            "s",
            "`s` is a `state`, and this reads it before line 5 assigns it; write `s[1]` for its \
             value on the bar before",
        );
        fails(
            "state s = 0\nlet a = s[0]\ns = 1",
            "s",
            "`s` is a `state`, and this reads it before line 5 assigns it; write `s[1]` for its \
             value on the bar before",
        );
    }

    // LANGUAGE.md §6: `+=` and the like read the `state` they change, so the first assignment
    // can't be one.
    #[test]
    fn a_compound_assignment_is_not_a_first_assignment() {
        fails(
            "state streak = 0\nstreak += 1",
            "streak",
            "`streak` is a `state`, and `+=` reads it before it's first assigned; write `streak \
             = streak[1] + 1`",
        );
        fails(
            "state total = 1\ntotal *= close - open",
            "total",
            "`total` is a `state`, and `*=` reads it before it's first assigned; write `total = \
             total[1] * (close - open)`",
        );
        fails(
            "state total = 1\nfor i in 0..3 {\n    total -= close[i]\n}",
            "total",
            "`total` is a `state`, and `-=` reads it before it's first assigned; write `total = \
             total[1] - close[i]`",
        );
    }

    // LANGUAGE.md §5, "`na`": `==` and the other comparisons with `na` are `false`, so a
    // comparison with a bare `na` is always false, or always true for `!=`.
    #[test]
    fn a_comparison_with_na_is_an_error() {
        checks("let a = close is na\nlet b = close is not na\nlet c = close ?? 0");
        fails(
            "let a = close == na",
            "na",
            "`==` with `na` is always false, because `na` equals nothing, not even `na`; write \
             `close is na`",
        );
        fails(
            "let a = (na) != close[1]",
            "(na)",
            "`!=` with `na` is always true, because `na` equals nothing, not even `na`; write \
             `close[1] is not na`",
        );
        fails(
            "let a = close >= na",
            "na",
            "`>=` with `na` is always false; to test for `na`, write `close is na`",
        );
        fails(
            "let tint = if close > open then up else na\nlet a = tint == na",
            "na",
            "`==` with `na` is always false, because `na` equals nothing, not even `na`; write \
             `tint is na`",
        );
        fails(
            "let a = sma(close, 20) + atr(14) * 2 - ema(close, 50) * 3 == na",
            "na",
            "`==` with `na` is always false, because `na` equals nothing, not even `na`; write `x \
             is na`",
        );
        // `-na` is `na`, though it's a number where an argument's type is needed.
        checks("fn f(x) = x\nlet a = f(-na)");
        fails(
            "let a = close == -na",
            "-na",
            "`==` with `na` is always false, because `na` equals nothing, not even `na`; write \
             `close is na`",
        );
        // `not na` is no bare `na`: only the type checker's error, never the history one.
        assert!(
            errors("let a = close == (not na)")
                .iter()
                .all(|(_, message)| !message.contains("always false")),
            "`not` isn't `-`"
        );
        // A side that can't be `na` gets the type checker's error alone, on either side.
        assert_eq!(
            errors("let hit = true\nlet a = na == hit").len(),
            1,
            "the type checker's error"
        );
        fails(
            "let hit = true\nlet a = hit == na",
            "hit == na",
            "`==` compares two values of the same type; the sides are a bool and `na`; `na` is a \
             missing number or colour, so write `false` instead",
        );
    }

    // LANGUAGE.md §5, "`na`": with `na` on both sides, a comparison is always false, or always
    // true for `!=`, so the fix is the answer.
    #[test]
    fn na_on_both_sides_of_a_comparison_is_an_error() {
        fails(
            "let a = na == (na)",
            "na == (na)",
            "both sides of `==` are `na`, so it's always `false`; write `false`",
        );
        fails(
            "let a = na != na",
            "na != na",
            "both sides of `!=` are `na`, so it's always `true`; write `true`",
        );
        fails(
            "let a = -na < na",
            "-na < na",
            "both sides of `<` are `na`, so it's always `false`; write `false`",
        );
    }

    // LANGUAGE.md §5, "`na`": Pine's `na(x)` and `nz(x)` are written `x is na` and `x ?? 0`.
    #[test]
    fn pine_na_and_nz_name_the_fix() {
        fails(
            "let a = na(close)",
            "na(close)",
            "`na` isn't a function; to test for it, write `close is na`",
        );
        fails(
            "let a = na(src: close)",
            "na(src: close)",
            "`na` isn't a function; to test for it, write `x is na`",
        );
        fails(
            "let a = na()",
            "na()",
            "`na` isn't a function; to test for it, write `x is na`",
        );
        fails(
            "let a = nz(close)",
            "nz(close)",
            "`nz` isn't built in; to replace `na` with 0, write `close ?? 0`",
        );
        fails(
            "let a = nz(close, open)",
            "nz(close, open)",
            "`nz` isn't built in; to replace `na` with `open`, write `close ?? open`",
        );
        fails(
            "let a = nz(src: close)",
            "nz(src: close)",
            "`nz` isn't built in; to replace `na` with 0, write `x ?? 0`",
        );
        // Its arguments are checked.
        assert_eq!(
            errors("let a = nz(nope)").len(),
            2,
            "the unknown name and the call"
        );
        // A script's own `nz` is no mistake, and `nz` that isn't called is an unknown name.
        checks("fn nz(x) = x ?? 0\nlet a = nz(close)");
        fails(
            "let a = nz",
            "nz",
            "`nz` isn't declared; declare it above this line, as in `let nz = …`",
        );
    }

    // A statement with a syntax error is skipped, so its reads give no error of their own.
    #[test]
    fn a_broken_statement_is_skipped() {
        let source = "chartscript 1\nindicator \"x\"\nlet a = close[-1] +\n";
        let tree = parse(source).unwrap();
        assert_eq!(tree.errors().len(), 1, "one syntax error");
        let names = resolve_names(&tree);
        let types = check_types(&tree, &names);
        let history = check_history(&tree, &names, &types);
        assert_eq!(history.errors(), [], "no history error");
        assert_eq!(history.reads(), [], "no reads");
    }

    // `not` isn't `-`: `close[not 1]` gets the type checker's errors alone.
    #[test]
    fn only_minus_negates_an_index() {
        let history = passes("let a = close[not 1]").history;
        assert_eq!(history.errors(), [], "no history error");
    }

    // An earlier error isn't repeated: an unknown name or type gives one error.
    #[test]
    fn one_mistake_gives_one_error() {
        fails(
            "let a = nope[-1]",
            "nope",
            "`nope` isn't declared; declare it above this line, as in `let nope = …`",
        );
        fails(
            "let a = sma[1]",
            "sma",
            "`sma` is a function; call it, as in `sma(…)`",
        );
        fails(
            "fn f(p) = p[-1]",
            "-1",
            "`[…]` counts bars back from 0, so `-1` would be a bar that hasn't happened yet; \
             write `1` for the bar before",
        );
    }

    /// The depth of each read of history in `code`, in source order, as the text read and its
    /// depth.
    fn reads(code: &str) -> Vec<(String, Depth)> {
        let Checked {
            source,
            tree,
            history,
            ..
        } = passes(code);
        history
            .reads()
            .iter()
            .map(|read| {
                let suffix = tree.node(read.suffix).unwrap();
                assert_eq!(suffix.kind(), SyntaxKind::IndexSuffix, "a `[…]`");
                (suffix.span().text(&source).to_owned(), read.depth)
            })
            .collect()
    }

    // ADR 0014, "Memory": the compiler gives each series read with history a ring as long as the
    // furthest read, from what this pass records.
    #[test]
    fn each_read_records_how_far_back_it_goes() {
        assert_eq!(
            reads("input n = 3 \"N\"\nlet a = close[1] + close[n] + close[0]"),
            [
                ("[1]".to_owned(), Depth::Bars(1)),
                ("[n]".to_owned(), Depth::Computed),
                ("[0]".to_owned(), Depth::Bars(0)),
            ]
        );
        assert_eq!(
            reads("let a = close[1e12]"),
            [("[1e12]".to_owned(), Depth::Bars(u32::MAX))],
            "past `u32::MAX`"
        );
        assert_eq!(
            reads("let a = close[-1] + close[na]"),
            [],
            "errors aren't reads"
        );
    }

    // ADR 0014, "Memory": what each read reads the history of.
    #[test]
    fn what_each_read_reads() {
        let code = "let daily = bars(1d)\nlet a = close[1] + daily.close[2] + (close + 1)[3]\n\
                    let b = sma(close, 3)[1] + a[1][2] + ((a))[4]";
        let Checked {
            source,
            names,
            history,
            ..
        } = passes(code);
        let daily = declaration(&source, &names, "daily");
        let a = declaration(&source, &names, "a");
        let of: Vec<_> = history.reads().iter().map(|read| read.of).collect();
        assert!(
            matches!(of[0], HistoryOf::Builtin(builtin) if builtin.name == "close"),
            "{of:?}"
        );
        assert_eq!(
            of[1],
            HistoryOf::Declaration(daily),
            "a field's history is its record's"
        );
        assert_eq!(of[2], HistoryOf::Computed, "an expression");
        assert_eq!(of[3], HistoryOf::Computed, "a call");
        assert_eq!(of[4], HistoryOf::Declaration(a), "a name");
        assert_eq!(of[5], HistoryOf::Computed, "the history of history");
        assert_eq!(of[6], HistoryOf::Declaration(a), "a name in brackets");
        assert_eq!(of.len(), 7, "{of:?}");
    }

    // ADR 0014, "Memory": how far back each declaration is read at most.
    #[test]
    fn how_far_back_each_declaration_is_read() {
        let code = "input n = 3 \"N\"\nlet a = close\nlet b = a[2] + a[5] + a[1]\n\
                    let c = close\nlet d = c[1] + c[n] + c[2]\nlet e = b\n\
                    let r = record(a: close)\nlet f = (r)[2].a + (r).a[1]";
        let Checked {
            source,
            names,
            history,
            ..
        } = passes(code);
        let depth = |name| history.depth_of(declaration(&source, &names, name));
        assert_eq!(depth("a"), Some(Depth::Bars(5)), "the furthest");
        assert_eq!(depth("c"), Some(Depth::Computed), "a computed index");
        assert_eq!(depth("b"), None, "a bare read keeps no history");
        assert_eq!(depth("n"), None, "an input read as an index");
        assert_eq!(depth("r"), Some(Depth::Bars(2)), "a name in brackets");
    }

    // ADR 0003, "Consequences": the checker records, per `state`, its first assignment.
    #[test]
    fn the_first_assignment_of_each_state() {
        let code = "state a = 0\nstate b = 0\nlet c = 0\nif close > open {\n    a = 1\n}\n\
                    a = 2\nc = 1";
        let Checked {
            source,
            tree,
            names,
            history,
            ..
        } = passes(code);
        let first = history
            .first_assignment(declaration(&source, &names, "a"))
            .unwrap();
        let statement = AssignStmt::cast(tree.node(first).unwrap()).unwrap();
        assert_eq!(
            statement.syntax().text(),
            "a = 1",
            "the first in source order"
        );
        let b = declaration(&source, &names, "b");
        assert_eq!(history.first_assignment(b), None, "nothing assigns `b`");
        let c = declaration(&source, &names, "c");
        assert_eq!(history.first_assignment(c), None, "`c` is a `let`");
    }

    // Each error of this pass is in LANGUAGE.md's tables, with its full text.
    #[test]
    fn every_message_is_in_the_docs() {
        let cases = [
            "let a = close[-1]",
            "let a = close[1.5]",
            "let a = close[na]",
            "state pivots = list(capacity: 5)\npivots.push(close)\nlet a = pivots[1]",
            "input tf = 1h \"Timeframe\"\nlet a = tf[1]",
            "let p = record(price: high, style: dashed)\nlet a = p[1]",
            "if close > open {\n    let y = 1\n    let z = y[1]\n}",
            "fn f(x, c) {\n    if c {\n        return 0\n    }\n    let y = x\n    return y[1]\n}",
            "for i in 0..3 {\n    let z = i[1]\n}",
            "state peak = na\nlet a = peak\npeak = high",
            "state streak = 0\nstreak += 1",
            "let a = close == na",
            "let a = close != na",
            "let a = close < na",
            "let a = na == na",
            "let a = na(close)",
            "let a = nz(close)",
            "let a = nz(close, open)",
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

    // LANGUAGE.md §5, ADR 0026: a `let` after an early `return` has no value on the bars where the
    // function ended, so it has no history. One above it has, and so has a `state`.
    #[test]
    fn a_name_declared_after_an_early_return_has_no_history() {
        let message = |a: &str, keyword: &str| {
            format!(
                "`y` is declared after {a} `{keyword}` with a `return` in it, which ends the \
                 function on some bars, so `y` has no history; declare it above that `{keyword}`"
            )
        };
        fails(
            "fn f(x, c) {\nif c { return 0 }\nlet y = x\nreturn y[1]\n}",
            "y",
            &message("an", "if"),
        );
        fails(
            "fn f(x, c) {\nfor i in 0..3 {\nif c { return 0 }\n}\nlet y = x\nreturn y[1]\n}",
            "y",
            &message("a", "for"),
        );
        checks("fn f(x, c) {\nlet y = x\nif c { return 0 }\nreturn y[1]\n}");
        checks("fn f(x, c) {\nstate y = x\nif c { return 0 }\ny = y[1] + 1\nreturn y\n}");
        checks("fn f(x, c) {\nif c { return 0 }\nreturn x\n}\nlet y = close\nlet z = y[1]");
        // In a block after it, moving `y` out of the block would still leave it after the `return`.
        fails(
            "fn f(x, c) {\nif c { return 0 }\nif x > 1 {\nlet y = x\nlet z = y[1]\n}\nreturn 1\n}",
            "y",
            &message("an", "if"),
        );
        // The `else` of the `if` that returns isn't after it, only in a block.
        fails(
            "fn f(x, c) {\nif c { return 0 } else {\nlet y = x + 1\nlet z = y[1]\n}\nreturn 1\n}",
            "y",
            "`y` is declared inside `if`, so it has no history; declare it above the `if` with \
             `let`, and assign it in the block",
        );
    }

    // Each error points at the history pass's own kind, so a driver can tell them apart.
    #[test]
    fn errors_are_history_errors() {
        let history = passes("let a = close[-1]").history;
        assert!(
            matches!(history.errors()[0].kind, CheckErrorKind::History(_)),
            "{:?}",
            history.errors()
        );
        assert_eq!(history.more_errors(), 0, "one error");
    }
}
