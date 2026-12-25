//! Every error of the compiler, with its place and its full text.

use core::fmt::Write as _;
use core::mem::discriminant;

use chartscript_check::builtins::ValueType;
use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{
    BarField, CompileErrorKind, Dash, InputValue, Missing, Paint, Place, PlotKind, Role, Settings,
    Shape, Side, WrittenColor, compile,
};

use crate::scripts::{compile_code, compile_source, error_of, error_with, script};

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
    let most = compile_source(&script(doubled), &set(5_000.0));
    assert!(most.is_ok(), "at the most");
}

// BUILTINS.md §2: `occurrence` is a whole number from 0 to 10,000.
#[test]
fn settings_that_give_a_wrong_occurrence_are_refused() {
    let code = "input n = 1 \"N\"\nlet a = value_when(close > 1, close, n * 2)";
    let most = compile_source(&script(code), &[("n", InputValue::Number(5_000.0))]);
    assert!(most.is_ok(), "at the most");
    assert_eq!(
        error_with(code, &[("n", InputValue::Number(5_001.0))]),
        "Line 4, column 38: `value_when` needs `occurrence` from 0 to 10,000; these settings make it \
         10,002"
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
            "Line 3, column 7: the setting for `length` is a bool, and it takes a number",
        ),
        (
            "pick",
            InputValue::Number(7.0),
            "Line 4, column 7: the setting for `pick` is 7, which isn't one of its choices",
        ),
        (
            "enabled",
            InputValue::Number(1.0),
            "Line 5, column 7: the setting for `enabled` is a number, and it takes `true` or `false`",
        ),
        (
            "source",
            InputValue::Number(1.0),
            "Line 6, column 7: the setting for `source` is a number, and it takes a bar value such as \
             `close`",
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

// BUILTINS.md §2: a setting reads as the script writes it, a fraction with `%`, a multiple of the
// stop with `R`, and a comma between thousands.
#[test]
fn a_refused_setting_reads_as_the_script_writes_it() {
    let code = "\
input share = 1% from 0.5% to 2% \"S\"
input reward = 3R from 1R to 10R \"R\"
input length = 14 from 1 to 10_000 \"L\"
input way = long \"W\"
input source = close \"C\"
let x = 1";
    for (name, value, expected) in [
        (
            "share",
            InputValue::Number(0.03),
            "Line 3, column 7: the setting for `share` is 3%, and it goes from 0.5% to 2%",
        ),
        (
            "share",
            InputValue::Bool(true),
            "Line 3, column 7: the setting for `share` is a bool, and it takes a fraction such as \
             `50%`",
        ),
        (
            "reward",
            InputValue::Number(0.5),
            "Line 4, column 7: the setting for `reward` is 0.5R, and it goes from 1R to 10R",
        ),
        (
            "reward",
            InputValue::Side(Side::Long),
            "Line 4, column 7: the setting for `reward` is a side, and it takes a multiple of the \
             stop such as `3R`",
        ),
        (
            "length",
            InputValue::Number(20_000.0),
            "Line 5, column 7: the setting for `length` is 20,000, and it goes from 1 to 10,000",
        ),
        (
            "way",
            InputValue::Column(BarField::Close),
            "Line 6, column 7: the setting for `way` is the bar's `close`, and it takes `long`, \
             `short` or `flat`",
        ),
        (
            "source",
            InputValue::Column(BarField::IsClosed),
            "Line 7, column 7: the setting for `source` is the bar's `is_closed`, and it takes a \
             bar value such as `close`",
        ),
    ] {
        assert_eq!(error_with(code, &[(name, value)]), expected, "{name}");
    }
}

// LANGUAGE.md §6: an input whose default is a series takes a price of the bar or its volume.
#[test]
fn a_column_is_a_price_or_the_volume() {
    let source = script("input src = close \"S\"\nlet x = src * 2");
    for (field, suits) in [
        (BarField::Open, true),
        (BarField::High, true),
        (BarField::Low, true),
        (BarField::Close, true),
        (BarField::Volume, true),
        (BarField::Hl2, true),
        (BarField::Hlc3, true),
        (BarField::Ohlc4, true),
        (BarField::Time, false),
        (BarField::BarIndex, false),
        (BarField::IsClosed, false),
    ] {
        let compiled = compile_source(&source, &[("src", InputValue::Column(field))]);
        assert_eq!(compiled.is_ok(), suits, "{field:?}");
    }
}

// An app keeps settings by name, so one for an input that an edit removed changes nothing.
#[test]
fn a_setting_for_no_input_is_ignored() {
    let source = script("input n = 5 \"N\"\nlet x = n");
    let with = compile_source(&source, &[("gone", InputValue::Bool(true))]).unwrap();
    let without = compile_source(&source, &[]).unwrap();
    assert_eq!(with.listing().to_string(), without.listing().to_string());
}

// BUILTINS.md §2 and §5: `mix`'s share is worked out from the settings too, and so is an offset, a
// price that can't be `na`, and an opacity (§13).
#[test]
fn every_kind_of_constant_is_checked_with_the_settings() {
    for (code, value, expected) in [
        (
            "input s = 40% \"S\"\nlet c = mix(down, up, s * 2)",
            0.6,
            "Line 4, column 23: `mix` needs `share` from 0% to 100%; these settings make it 120%",
        ),
        (
            "input s = 4 \"S\"\nplot(close, \"C\", offset: s / 2)",
            5.0,
            "Line 4, column 26: `plot` needs a whole number for `offset`; these settings make it 2.5",
        ),
        (
            "input s = 4 \"S\"\nhline(1 / s, \"H\")",
            0.0,
            "Line 4, column 7: `hline`'s `price` can't be `na`; these settings make it na",
        ),
        (
            "input s = 40% \"S\"\nfill(close, open, opacity: s * 2)",
            0.6,
            "Line 4, column 28: `fill` needs `opacity` from 0% to 100%; these settings make it 120%",
        ),
    ] {
        let set = [("s", InputValue::Number(value))];
        assert_eq!(error_with(code, &set), expected, "{code}");
    }
}

// ADR 0014: what the compiler can't translate yet has one error, and the list is in one place.
#[test]
fn what_is_missing_says_so() {
    for (code, expected) in [
        (
            "let x = intrabar_delta(1m)",
            "Line 3, column 9: ChartScript can't run `intrabar_delta` yet",
        ),
        (
            "marker(true, \"m\", text: \"C {close}\")",
            "Line 3, column 25: ChartScript can't run this use of text yet",
        ),
        (
            "let row = \"r\"\nshow(row, \"c\", 1)",
            "Line 4, column 6: ChartScript can't run this use of text yet",
        ),
        (
            "let x = list(capacity: 5)\nx.push(\"a\")",
            "Line 3, column 9: ChartScript can't run this use of text yet",
        ),
        (
            "let x = record(a: \"a\")\nlet y = x[1].a",
            "Line 4, column 9: ChartScript can't run this use of text yet",
        ),
        (
            "let x = value_when(close > 1, \"a\")",
            "Line 3, column 31: ChartScript can't run this use of text yet",
        ),
        (
            "let x = \"a\"\nx += \"b\"",
            "Line 4, column 1: ChartScript can't run this use of text yet",
        ),
        (
            "let x = \"a\" == \"b\"",
            "Line 3, column 9: ChartScript can't run this use of text yet",
        ),
        (
            "let x = \"a\" != \"b\"",
            "Line 3, column 9: ChartScript can't run this use of text yet",
        ),
        (
            "let t = \"a\"\nshow(\"r\", \"c\", t)",
            "Line 4, column 16: ChartScript can't run this use of text yet",
        ),
        (
            "let x = 1d",
            "Line 3, column 9: ChartScript can't run timeframes yet",
        ),
        (
            "when close > open { label(\"a\") }",
            "Line 3, column 21: ChartScript can't run `label` yet",
        ),
        (
            "when close > open { alert(\"C \" + \"D\") }",
            "Line 3, column 27: ChartScript can't run this use of text yet",
        ),
        (
            "when close > open { alert(\"On {1h}\") }",
            "Line 3, column 32: ChartScript can't run timeframes yet",
        ),
    ] {
        assert_eq!(error_of(code), expected, "{code}");
    }
}

// BUILTINS.md §11: `intrabars` gives a list, and a script can't get one from it yet (#23).
#[test]
fn a_list_of_inner_bars_is_missing() {
    for (code, place) in [
        ("let ys = intrabars(1m)", "Line 3, column 10"),
        ("let n = (intrabars(1m)).size()", "Line 3, column 10"),
        ("for y in intrabars(1m) { }", "Line 3, column 10"),
    ] {
        assert_eq!(
            error_of(code),
            format!("{place}: ChartScript can't run `intrabars` yet"),
            "{code}"
        );
    }
}

// BUILTINS.md §2 and §12: a capacity and a constant place are checked with the settings, and in each copy of a
// function. A place that isn't a constant can be anything, also when a function gets it as a parameter.
#[test]
fn the_constants_of_lists_are_checked() {
    let code = "input n = 5 \"N\"\nlet xs = list(capacity: n * 2)\nxs.push(1)\nxs.remove(n - 5)";
    let set = |value| [("n", InputValue::Number(value))];
    assert!(
        compile_source(&script(code), &set(5_000.0)).is_ok(),
        "at the most"
    );
    for (value, expected) in [
        (
            5_001.0,
            "Line 4, column 25: `list` needs `capacity` from 1 to 10,000; these settings make it 10,002",
        ),
        (
            5.5,
            "Line 6, column 11: `remove` needs a whole number for `i`; these settings make it 0.5",
        ),
        (
            4.0,
            "Line 6, column 11: `remove` counts places from the newest item, at 0, so `i` can't be below 0; these \
             settings make it -1",
        ),
    ] {
        assert_eq!(error_with(code, &set(value)), expected);
    }
    let in_function = |place: &str| {
        format!(
            "fn f(i) {{\nlet xs = list(capacity: 2)\nxs.push(1)\nreturn xs.at(i)\n}}\nlet a = f({place})"
        )
    };
    compile_code(&in_function("close"));
    compile_code(&in_function("1"));
    assert_eq!(
        error_of(&in_function("-1")),
        "Line 6, column 14 (in f, called on line 8): `at` counts places from the newest item, at 0, so `i` \
         can't be below 0; this one is -1"
    );
}

// A bare `na` that nothing gives a type is a number (LANGUAGE.md §5), also where a call takes several types.
#[test]
fn a_bare_na_is_a_number_where_a_call_takes_several_types() {
    let listing = compile_source(
        &script("let x = na\nshow(\"r\", \"c\", x)\nshow(\"r\", \"d\", na)"),
        &[],
    )
    .unwrap()
    .listing()
    .to_string();
    assert_eq!(listing.matches(": draw dn").count(), 2, "{listing}");
}

// A text can't be kept yet (#25), wherever it is in what a script keeps.
#[test]
fn a_kept_text_says_so() {
    for (code, place) in [
        ("state x = \"a\"", "Line 3, column 11"),
        ("state x = record(a: 1, b: \"a\")", "Line 3, column 11"),
        (
            "state x = record(a: 1, b: record(c: true, d: \"a\"))",
            "Line 3, column 11",
        ),
        (
            "let x = list(capacity: 5)\nx.push(record(a: 1, b: \"a\"))",
            "Line 3, column 9",
        ),
        (
            "let x = value_when(close > 1, record(a: 1, b: \"a\"))",
            "Line 3, column 31",
        ),
        ("let t = \"a\"\nlet x = t[1]", "Line 4, column 9"),
        (
            "let r = record(a: 1, b: \"a\")\nlet x = r[1]",
            "Line 4, column 9",
        ),
        (
            "fn f(p) = p[1]\nlet x = f(\"a\")",
            "Line 3, column 11 (in f, called on line 4)",
        ),
        // It isn't kept, but `+=` has to join texts first too.
        (
            "fn f(p: text) {\n    let made = p\n    made += \"b\"\n    return made\n}\nlet x = f(\"a\")",
            "Line 5, column 5 (in f, called on line 8)",
        ),
    ] {
        assert_eq!(
            error_of(code),
            format!("{place}: ChartScript can't run this use of text yet"),
            "{code}"
        );
    }
}

// The error is where a script reads what's missing, in a function too.
#[test]
fn what_is_missing_is_found_where_it_is_read() {
    for (code, expected) in [
        (
            "input tf = 1h \"T\"\nlet x = tf",
            "Line 4, column 9: ChartScript can't run timeframes yet",
        ),
        (
            "input name = \"a\" \"N\"\nlet x = name",
            "Line 4, column 9: ChartScript can't run this use of text yet",
        ),
        (
            "fn f(a) = intrabar_delta(1m) + a\nlet x = f(close)",
            "Line 3, column 11 (in f, called on line 4): ChartScript can't run `intrabar_delta` yet",
        ),
    ] {
        assert_eq!(error_of(code), expected, "{code}");
    }
}

// BUILTINS.md §3: a setting for an input that's a colour or a name such as `dashed`.
#[test]
fn a_setting_of_a_named_type_suits_only_its_input() {
    let color = |opacity| {
        InputValue::Color(WrittenColor {
            paint: Paint::Role(Role::Up),
            opacity,
        })
    };
    for (default, suits, takes) in [
        ("up", color(0.0), "a colour such as `up` or `#7c5cff`"),
        (
            "dotted",
            InputValue::Dash(Dash::Solid),
            "a dash such as `dashed`",
        ),
        (
            "area",
            InputValue::PlotKind(PlotKind::Dots),
            "a plot kind such as `line`",
        ),
        (
            "plus",
            InputValue::Shape(Shape::Plus),
            "a marker shape such as `circle`",
        ),
        (
            "below",
            InputValue::Place(Place::Above),
            "`above` or `below`",
        ),
    ] {
        let code = format!("input i = {default} \"I\"\nlet x = i");
        assert!(compile_source(&script(&code), &[]).is_ok(), "{code}");
        assert!(
            compile_source(&script(&code), &[("i", suits)]).is_ok(),
            "{suits:?}"
        );
        for (other, is) in [
            (color(1.0), "a colour"),
            (InputValue::Dash(Dash::Dashed), "a dash"),
            (InputValue::PlotKind(PlotKind::Line), "a plot kind"),
            (InputValue::Shape(Shape::Circle), "a marker shape"),
            (InputValue::Place(Place::Below), "a place"),
            (InputValue::Number(1.0), "a number"),
        ] {
            if discriminant(&other) == discriminant(&suits) {
                continue;
            }
            assert_eq!(
                error_with(&code, &[("i", other)]),
                format!("Line 3, column 7: the setting for `i` is {is}, and it takes {takes}")
            );
        }
    }
}

// ADR 0027: a colour's opacity is a fraction from 0% to 100%.
#[test]
fn a_setting_of_a_colour_has_an_opacity() {
    let color = |opacity| {
        InputValue::Color(WrittenColor {
            paint: Paint::Role(Role::Up),
            opacity,
        })
    };
    let tint = "input i = up \"I\"\nlet x = i";
    for (opacity, expected) in [
        (1.5, "is 150%, and it goes from 0% to 100%"),
        (-0.5, "is -50%, and it goes from 0% to 100%"),
        (f64::NAN, "is `na`, and an input always has a value"),
    ] {
        assert_eq!(
            error_with(tint, &[("i", color(opacity))]),
            format!("Line 3, column 7: the setting for `i` {expected}")
        );
    }
}

// LANGUAGE.md §9 and §10: a library's function, and another market.
#[test]
fn libraries_and_markets_are_missing() {
    let source = "chartscript 1\nindicator \"t\"\nuse \"levels\" 1.x as lv\nlet x = lv.mid(1, 2)\n";
    let error = compile_source(source, &[]).unwrap_err();
    assert_eq!(
        error.located(source).to_string(),
        "Line 4, column 9: ChartScript can't run libraries yet",
        "at the library's name"
    );
    assert_eq!(
        error_of("input m = symbol(\"ETH/USD\") \"M\"\nlet x = m"),
        "Line 4, column 9: ChartScript can't run other markets yet",
        "where the script reads it"
    );
}

// ADR 0014: the same for a whole kind of script.
#[test]
fn a_missing_kind_of_script_says_so() {
    let source = "chartscript 1\nlibrary \"l\" version 1.0\n";
    let error = compile_source(source, &[]).unwrap_err();
    assert_eq!(
        error.located(source).to_string(),
        "Line 2, column 1: ChartScript can't run libraries yet"
    );
}

// What isn't called or read doesn't need to compile, so it isn't missing.
#[test]
fn a_function_that_nothing_calls_is_left_out() {
    let source = script("fn f(a) = intrabar_delta(1m) + a\ninput tf = 1h \"T\"\nlet x = 1");
    assert!(compile_source(&source, &[]).is_ok(), "`f` isn't called");
}

#[test]
fn a_missing_part_is_typed() {
    let source = script("state x = \"a\"");
    let error = compile_source(&source, &[]).unwrap_err();
    assert_eq!(
        error.kind,
        CompileErrorKind::Missing(Missing::Values(ValueType::Text)),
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
