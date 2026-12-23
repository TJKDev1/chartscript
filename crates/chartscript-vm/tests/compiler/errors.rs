//! Every error of the compiler, with its place and its full text.

use core::fmt::Write as _;

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{BarField, CompileErrorKind, InputValue, Missing, Settings, compile};

use crate::scripts::{compile_source, error_of, error_with, script};

// BUILTINS.md §2: a constant that depends on the inputs is checked with their settings.
#[test]
fn settings_that_give_a_wrong_constant_are_refused() {
    let doubled = "input length = 14 from 1 to 10_000 \"L\"\nlet s = sma(close, length * 2)";
    let set = |value| [("length", InputValue::Number(value))];
    assert_eq!(
        error_with(doubled, &set(10_000.0)),
        "Line 4, column 20: `sma` needs `length` from 1 to 10,000; these settings make it 20,000",
        "past the most"
    );
    let halved = "input length = 14 \"L\"\nlet half = length / 2\nlet s = sma(close, half)";
    assert_eq!(
        error_with(halved, &set(15.0)),
        "Line 5, column 20: `sma` needs a whole number for `length`; these settings make it 7.5",
        "not whole, through a `let`"
    );
    // 5,000 doubled is the most, so what's left to say is that `sma` isn't there yet.
    let most = error_with(doubled, &set(5_000.0));
    assert_eq!(
        most, "Line 4, column 9: ChartScript can't run `sma` yet",
        "at the most"
    );
}

// ADR 0014, "Compiling": a value from a function's parameter is worked out in each copy.
#[test]
fn an_argument_that_gives_a_wrong_constant_is_refused() {
    let one_deep = "fn f(n) = ema(close, n * 2)\nlet a = f(6_000)";
    assert_eq!(
        error_of(one_deep),
        "Line 3, column 22 (in f, called on line 4): `ema` needs `length` from 1 to 10,000; this \
         one is 12,000",
        "in the copy of `f`"
    );
    let two_deep = "\
input n = 3 \"N\"
fn inner(a, b) = hma(close, a - b)
fn outer(k) {
    let less = k mod 5
    return inner(less, 1)
}
let a = outer(n)";
    assert_eq!(
        error_with(two_deep, &[("n", InputValue::Number(12.0))]),
        "Line 4, column 29 (in inner, called on line 7, in outer, called on line 9): `hma` needs \
         `length` from 2 to 10,000; these settings make it 1",
        "through two functions and a `let`"
    );
    let negated = "fn f(n) = ema(close, -n)\nlet a = f(5)";
    assert_eq!(
        error_of(negated),
        "Line 3, column 22 (in f, called on line 4): `ema` needs `length` from 1 to 10,000; this \
         one is -5",
        "with a leading `-`"
    );
    let divided = "fn f(n) = ema(close, n / 0)\nlet a = f(5)";
    assert_eq!(
        error_of(divided),
        "Line 3, column 22 (in f, called on line 4): `ema` needs `length` from 1 to 10,000; this \
         one is na",
        "`na`"
    );
}

// BUILTINS.md §2: a setting reads as the script writes it, a fraction with `%` and a multiple of the
// stop with `R`.
#[test]
fn a_refused_setting_reads_as_the_script_writes_it() {
    let code = "\
input share = 7% from 7% to 50% \"S\"
input reward = 3R from 1R to 10R \"R\"
let x = 1";
    for (name, value, expected) in [
        (
            "share",
            0.55,
            "Line 3, column 7: the setting for `share` is 55%, and it goes from 7% to 50%",
        ),
        (
            "reward",
            0.5,
            "Line 4, column 7: the setting for `reward` is 0.5R, and it goes from 1R to 10R",
        ),
    ] {
        let set = [(name, InputValue::Number(value))];
        assert_eq!(error_with(code, &set), expected, "{name}");
    }
}

// BUILTINS.md §2: a setting suits its input.
#[test]
fn settings_that_do_not_suit_their_input_are_refused() {
    let code = "\
input length = 14 from 2 to 200 \"L\"
input pick = 5 from [5, 10] \"P\"
input enabled = true \"O\"
input source = close \"S\"
let x = 1";
    for (name, value, expected) in [
        (
            "length",
            InputValue::Number(201.0),
            "Line 3, column 7: the setting for `length` is 201, and it goes from 2 to 200",
        ),
        (
            "length",
            InputValue::Number(1.5),
            "Line 3, column 7: the setting for `length` is 1.5, and it goes from 2 to 200",
        ),
        (
            "length",
            InputValue::Number(f64::NAN),
            "Line 3, column 7: the setting for `length` is `na`, and an input always has a value",
        ),
        (
            "length",
            InputValue::Bool(true),
            "Line 3, column 7: the setting for `length` has another type than the input's default",
        ),
        (
            "pick",
            InputValue::Number(7.0),
            "Line 4, column 7: the setting for `pick` is 7, which isn't one of its choices",
        ),
        (
            "enabled",
            InputValue::Number(1.0),
            "Line 5, column 7: the setting for `enabled` has another type than the input's default",
        ),
        (
            "source",
            InputValue::Number(1.0),
            "Line 6, column 7: the setting for `source` has another type than the input's default",
        ),
    ] {
        assert_eq!(error_with(code, &[(name, value)]), expected, "{name}");
    }
    for (name, value) in [
        ("length", InputValue::Number(2.0)),
        ("length", InputValue::Number(200.0)),
        ("pick", InputValue::Number(10.0)),
        ("enabled", InputValue::Bool(false)),
        ("source", InputValue::Column(BarField::Hl2)),
    ] {
        let compiled = compile_source(&script(code), &[(name, value)]);
        assert!(compiled.is_ok(), "{name} takes {value:?}");
    }
}

// ADR 0014: what the compiler can't translate yet has one error, and the list is in one place.
#[test]
fn what_is_missing_says_so() {
    for (code, expected) in [
        (
            "let x = ema(close, 5)",
            "Line 3, column 9: ChartScript can't run `ema` yet",
        ),
        (
            "plot(close, \"C\")",
            "Line 3, column 1: ChartScript can't run `plot` yet",
        ),
        (
            "let x = pow(close, 2)",
            "Line 3, column 9: ChartScript can't run `pow` yet",
        ),
        (
            "let x = up",
            "Line 3, column 9: ChartScript can't run colours yet",
        ),
        (
            "let x = #7c5cff",
            "Line 3, column 9: ChartScript can't run colours yet",
        ),
        (
            "let x = list(capacity: 5)\nx.push(1)",
            "Line 3, column 9: ChartScript can't run lists yet",
        ),
        (
            "let x = \"a\"",
            "Line 3, column 9: ChartScript can't run text yet",
        ),
        (
            "let x = 1d",
            "Line 3, column 9: ChartScript can't run timeframes and markets yet",
        ),
        (
            "when close > open { }",
            "Line 3, column 1: ChartScript can't run `when` yet",
        ),
    ] {
        assert_eq!(error_of(code), expected, "{code}");
    }
}

// The error is where a script reads what's missing, in a function too.
#[test]
fn what_is_missing_is_found_where_it_is_read() {
    for (code, expected) in [
        (
            "input tf = 1h \"T\"\nlet x = tf",
            "Line 4, column 9: ChartScript can't run timeframes and markets yet",
        ),
        (
            "input name = \"a\" \"N\"\nlet x = name",
            "Line 4, column 9: ChartScript can't run text yet",
        ),
        (
            "input tint = up \"T\"\nlet x = tint",
            "Line 4, column 9: ChartScript can't run colours yet",
        ),
        (
            "fn f(a) = exp(a)\nlet x = f(close)",
            "Line 3, column 11 (in f, called on line 4): ChartScript can't run `exp` yet",
        ),
    ] {
        assert_eq!(error_of(code), expected, "{code}");
    }
}

// ADR 0014: the same for a whole kind of script.
#[test]
fn a_missing_kind_of_script_says_so() {
    for (header, what) in [
        ("strategy \"s\"", "strategies"),
        ("library \"l\" version 1.0", "libraries"),
    ] {
        let source = format!("chartscript 1\n{header}\n");
        let error = compile_source(&source, &[]).unwrap_err();
        assert_eq!(
            error.located(&source).to_string(),
            format!("Line 2, column 1: ChartScript can't run {what} yet"),
            "{header}"
        );
    }
}

// What isn't called or read doesn't need to compile, so it isn't missing.
#[test]
fn a_function_that_nothing_calls_is_left_out() {
    let source = script("fn f(a) = ema(a, 5)\ninput tf = 1h \"T\"\nlet x = 1");
    assert!(compile_source(&source, &[]).is_ok(), "`f` isn't called");
}

#[test]
fn a_missing_part_is_typed() {
    let source = script("let x = \"a\"");
    let error = compile_source(&source, &[]).unwrap_err();
    assert_eq!(
        error.kind,
        CompileErrorKind::Missing(Missing::Text),
        "a host can tell what's missing"
    );
    assert_eq!(error.span.text(&source), "\"a\"", "and where");
}

#[test]
fn a_script_with_errors_does_not_compile() {
    let source = script("let x = unknown");
    let tree = parse(&source).unwrap();
    let error = compile(&check(&tree), &Settings::new()).unwrap_err();
    assert_eq!(
        error.located(&source).to_string(),
        "Line 3, column 9: this script has errors; fix them before running it",
        "at the first error"
    );
}

/// A script of `count` functions, each calling the one before, whose last is called at the top.
fn chain(count: usize) -> String {
    let mut code = String::from("fn f1() = 1\n");
    for index in 2..=count {
        writeln!(code, "fn f{index}() = f{}()", index.strict_sub(1)).unwrap();
    }
    write!(code, "let x = f{count}()").unwrap();
    code
}

// ADR 0014, "Compiling": functions call each other at most 32 deep.
#[test]
fn calls_go_32_deep() {
    assert!(
        compile_source(&script(&chain(32)), &[]).is_ok(),
        "32 deep is allowed"
    );
    assert_eq!(
        error_of(&chain(33)),
        "Line 4, column 11: functions call each other 33 deep here; the limit is 32",
        "at the call that goes 33 deep"
    );
}
