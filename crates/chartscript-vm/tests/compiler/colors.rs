//! Which colours a script can make, and which of them each output can have (ADR 0027).

use core::fmt::Write as _;

use chartscript_vm::{
    Color, ColorId, InputValue, MAX_COLORS, OutputKind, Paint, Program, Role, WrittenColor,
};

use crate::scripts::{compile_code, compile_source, error_of, error_with, script};

/// A colour as a script writes it, with `*` before the opacity that isn't 100%.
fn written(program: &Program, id: ColorId) -> String {
    let index = usize::try_from(id.index()).unwrap();
    let percent = |fraction: f64| format!("{}%", (fraction * 100.0).round());
    match program.colors()[index] {
        Color::Written(WrittenColor { paint, opacity }) => {
            let name = match paint {
                Paint::Role(role) => format!("{role:?}").to_lowercase(),
                Paint::Rgb([red, green, blue]) => format!("#{red:02x}{green:02x}{blue:02x}"),
                _ => panic!("a paint the tests don't know"),
            };
            if opacity.to_bits() == 1.0_f64.to_bits() {
                name
            } else {
                format!("{name}*{}", percent(opacity))
            }
        }
        Color::Mix {
            a,
            b,
            share,
            opacity,
        } => {
            let faded = opacity.map_or_else(String::new, |found| format!("*{}", percent(found)));
            let (first, second) = (written(program, a), written(program, b));
            format!("mix({first}, {second}, {}){faded}", percent(share))
        }
        _ => panic!("a colour the tests don't know"),
    }
}

fn all_written(program: &Program, ids: impl Iterator<Item = ColorId>) -> String {
    let mut names: Vec<String> = ids.map(|id| written(program, id)).collect();
    names.sort();
    names.join(" ")
}

/// The colours of each output of `code`, sorted by name.
fn colors_of(code: &str) -> Vec<String> {
    let program = compile_code(code);
    let outputs = program.outputs().iter();
    outputs
        .map(|output| all_written(&program, output.colors.iter().copied()))
        .collect()
}

/// Checks that `paint_candles(c)` after `code` can have the colours `expected`, sorted by name.
#[track_caller]
fn check(code: &str, expected: &str) {
    let found = colors_of(&format!("{code}\npaint_candles(c)"));
    assert_eq!(found, [expected], "{code}");
}

/// Checks that the script's own code can make `count` colours in all.
#[track_caller]
fn check_table(code: &str, count: usize) {
    assert_eq!(compile_code(code).colors().len(), count, "{code}");
}

/// Two bools and a number that change from bar to bar.
const CONDITIONS: &str = "let p = close > open\nlet q = high > open\n";

/// The same as [`check`], with [`CONDITIONS`] before `code`.
#[track_caller]
fn check_with_bools(code: &str, expected: &str) {
    check(&format!("{CONDITIONS}{code}"), expected);
}

// ADR 0027, "Which colours count": a colour that's written, set or left out.
#[test]
fn a_written_colour_is_itself() {
    check("let c = up", "up");
    check("let c = #7c5cff", "#7c5cff");
    check("let c = #7C5CFF33", "#7c5cff*20%");
    check("input tint = accent \"T\"\nlet c = tint", "accent");
    check("let c = if close > 1 then up else na", "up");
    assert_eq!(
        colors_of("plot(close, \"C\")\nhline(1, \"H\")\nshow(\"a\", \"b\", 1)"),
        ["accent", "muted", ""],
        "a default counts, and `na` is no colour"
    );
}

// ADR 0027: a colour input has the colour it's set to, and not its default.
#[test]
fn a_setting_is_the_colour_it_is_set_to() {
    let source = script("input tint = accent \"T\"\npaint_candles(tint)");
    let set = WrittenColor {
        paint: Paint::Role(Role::Down),
        opacity: 0.5,
    };
    let program = compile_source(&source, &[("tint", InputValue::Color(set))]).unwrap();
    assert_eq!(program.colors(), [Color::Written(set)]);
}

// ADR 0005: colours built the same way are one.
#[test]
fn equal_colours_are_one() {
    check_table(
        "let a = up\nlet b = #00ff00\nlet c = #00FF00ff\nlet d = fade(up, 100%)",
        2,
    );
    check_table("let a = fade(fade(up, 50%), 40%)\nlet b = fade(up, 40%)", 3);
    check_table(
        "let a = mix(up, down, 50%)\nlet b = mix(up, down, 25% * 2)",
        3,
    );
    check_table("let a = mix(up, down, 50%)\nlet b = mix(down, up, 50%)", 4);
}

// ADR 0027, "Which colours count": two colours are one when they're built the same way. ADR 0005: `==`
// says the same.
#[test]
fn colours_built_the_same_way_are_one() {
    let half = "mix(up, down, 50%)";
    for (a, b, count) in [
        ("up", "fade(up, 100%)", 1),
        ("fade(up, 40%)", "fade(fade(up, 50%), 40%)", 3),
        ("#7c5cff", "#7C5CFFff", 1),
        (half, half, 3),
        // From here on they're two.
        ("#7c5cff80", "fade(#7c5cff, 50%)", 3),
        (half, "fade(mix(up, down, 50%), 100%)", 4),
        (half, "mix(down, up, 50%)", 4),
        (half, "mix(up, down, 25%)", 4),
        ("up", "mix(up, up, 50%)", 2),
        ("up", "mix(up, down, 0%)", 3),
        ("up", "#7c5cff", 2),
    ] {
        check_table(
            &format!("let a = {a}\nlet b = {b}\nlet same = a == b"),
            count,
        );
    }
}

// The settings window lists the colours in the order that the code reads them, whichever is assigned last.
#[test]
fn written_colours_are_in_the_order_of_the_code() {
    let program = compile_code(
        "let c = muted\nif close > open { c = down } else { c = up }\npaint_candles(fade(c, 50%))",
    );
    let count = u32::try_from(program.colors().len()).unwrap();
    assert_eq!(count, 6);
    let known = program.colors().iter().take(3).map(|color| match color {
        Color::Written(WrittenColor { paint, .. }) => format!("{paint:?}"),
        Color::Mix { .. } | _ => panic!("none is mixed"),
    });
    assert_eq!(
        known.collect::<Vec<_>>(),
        ["Role(Muted)", "Role(Down)", "Role(Up)"]
    );
}

// ADR 0027: code that's never expanded, and a value that nothing reads, make none.
#[test]
fn what_is_never_used_makes_no_colours() {
    check_table("fn f(a, c) = a\nlet x = f(1, up)", 0);
    check_table("fn f() = up\nlet x = 1", 0);
    check_table(
        "fn f() {\nreturn up\nlet x = down\nreturn x\n}\nlet c = f()",
        1,
    );
    check_table(
        "fn kept(x) = x[1]\nlet t = 0\nlet c = up\nfor i in 0..0 {\nt = kept(t)\nc = down\n}",
        1,
    );
    check_table(
        "let c = up\nlet t = 0\nfn kept(x) = (x + 0)[1]\nfor i in 0..1 {\nt = kept(t)\nc = down\n}",
        2,
    );
}

// ADR 0027: both sides of a choice.
#[test]
fn a_choice_has_the_colours_of_every_side() {
    check_with_bools(
        "let c = if p then up else if q then down else muted",
        "down muted up",
    );
    check_with_bools("let c = (if p then up else na) ?? down", "down up");
    check_with_bools(
        "let c = fade(if p then up else down, 40%)",
        "down*40% up*40%",
    );
    check_with_bools(
        "let c = mix(if p then up else down, if q then up else muted, 50%)",
        "mix(down, muted, 50%) mix(down, up, 50%) mix(up, muted, 50%) mix(up, up, 50%)",
    );
    check_with_bools(
        "let c = fade(mix(up, down, 25%), 10%)",
        "mix(up, down, 25%)*10%",
    );
    check_with_bools("let c = mix(up, na, 25%)", "");
}

// ADR 0027: a field has only the colours given to that field.
#[test]
fn a_field_has_its_own_colours() {
    let records =
        "let r = record(a: up, b: down, n: 1)\nlet s = record(a: muted, b: paper, n: 2)\n";
    check_with_bools(&format!("{records}let c = r.b"), "down");
    check_with_bools(
        &format!("{records}let c = (if p then r else s).a"),
        "muted up",
    );
    check_with_bools(
        &format!("{records}let t = r\nt = s\nlet c = t.b"),
        "down paper",
    );
    check_with_bools(&format!("{records}fn same(v) = v\nlet c = same(r).a"), "up");
}

// ADR 0027: every `return` of its own copy, and a parameter has its argument's.
#[test]
fn a_call_has_the_colours_of_its_returns() {
    let pick = "fn pick(go, a, b) {\nif go { return a }\nreturn b\n}\n";
    check_with_bools(&format!("{pick}let c = pick(p, up, down)"), "down up");
    assert_eq!(
        colors_of(&format!(
            "{CONDITIONS}{pick}paint_candles(pick(p, up, down))\npaint_background(pick(q, muted, up))"
        )),
        ["down up", "muted up"],
        "each copy has its own"
    );
    check_with_bools(
        "fn f(go, a) {\nif go { return down }\nlet c = fade(a, 50%)\nreturn c\n}\nlet c = f(p, up)",
        "down up*50%",
    );
    check_with_bools(
        "fn f(go) {\nfor i in 0..3 {\nif go { return up }\n}\nreturn down\n}\nlet c = f(p)",
        "down up",
    );
}

// ADR 0027: a name has the colours of everything that's assigned to it, wherever it's read.
#[test]
fn a_name_has_the_colours_of_every_assignment() {
    for code in [
        "let c = up\nc = down",
        "let c = up\nif p { c = down }",
        "let c = up\nif p { c = down } else { c = down }",
        "let c = up\nif p { if q { c = down } }",
        "let c = up\nfor i in 0..3 { c = down }",
        "let d = up\nlet c = d\nd = down",
        "let d = up\nd = down\nlet c = d",
        "let d = up\nlet c = na ?? d\nif p { d = c }\nd = down",
        "fn f(go) {\nlet d = up\nif go { return d }\nd = down\nreturn d\n}\nlet c = f(p)",
        "fn f(go) {\nlet d = up\nlet e = d\nif go { d = down }\nreturn e\n}\nlet c = f(p)",
    ] {
        check_with_bools(code, "down up");
    }
    check_with_bools(
        "let c = up\nif p { c = down } else if q { c = muted } else { c = paper }",
        "down muted paper up",
    );
    // Only its own assignments: not those of a name that takes its value.
    check_with_bools("let c = up\nlet d = c\nd = down", "up");
    // A name that fades itself has the colours from before too.
    check_with_bools("let c = up\nc = fade(c, 50%)", "up up*50%");
    check_with_bools("let d = up\nlet c = fade(d, 50%)", "up*50%");
}

// ADR 0027: each copy of a function has names of its own, and each pass of an unrolled loop those that
// it declares.
#[test]
fn each_copy_has_names_of_its_own() {
    let pick = "fn pick(go, a, b) {\nlet d = a\nif go { d = b }\nreturn d\n}\n";
    assert_eq!(
        colors_of(&format!(
            "{CONDITIONS}{pick}paint_candles(pick(p, up, down))\npaint_background(pick(q, muted, up))"
        )),
        ["down up", "muted up"]
    );
    // `last` is `up` in the first pass and `down` in the second, and `d` is another name in each. So
    // there's no `mix` of `down` with `up`.
    let code = format!(
        "{KEEPS}let first = na ?? up\nfor i in 0..2 {{\nt = kept(t)\nlet d = first\nd = muted\n\
         let e = mix(d, down, 50%)\n}}\nlet c = first"
    );
    check_with_bools(&code, "up");
}

/// A function that keeps state, so a loop that calls it is unrolled.
const KEEPS: &str = "fn kept(x) = (x + 0)[1]\nlet t = 0\n";

// ADR 0027: every pass of an unrolled loop assigns the same name, if it's declared before the loop.
#[test]
fn the_passes_of_an_unrolled_loop_assign_one_name() {
    let two = |body: &str| {
        format!("{KEEPS}let c = up\nlet d = up\nfor i in 0..2 {{\nt = kept(t)\n{body}\n}}")
    };
    check_with_bools(&two("c = down"), "down up");
    check_with_bools(&two("c = d\nd = down"), "down up");
    check_with_bools(&two("c = fade(c, 50%)"), "up up*50%");
    // What an `if` expression gives is another value in each pass.
    check_with_bools(&two("c = if p then up else down"), "down up");
}

// ADR 0027: `x[n]` has the same colours as `x`, for any `n`.
#[test]
fn history_has_the_colours_of_the_value() {
    for back in ["0", "1", "bar_index mod 2"] {
        check_with_bools(
            &format!("let d = up\nlet c = d[{back}]\nd = down"),
            "down up",
        );
        check_with_bools(
            &format!("let c = (if p then up else down)[{back}]"),
            "down up",
        );
        check_with_bools(&format!("let c = up[{back}]"), "up");
        check_with_bools(
            &format!("input tint = up \"T\"\nlet c = tint[{back}]"),
            "up",
        );
    }
    check_with_bools("state s = up\nlet c = s[1]\nif p { s = down }", "down up");
    check_with_bools(
        "let r = record(a: up, b: down)\nlet c = r[1].b\nr = record(a: muted, b: paper)",
        "down paper",
    );
    check_with_bools(
        "fn before(x) = x[1]\nlet d = up\nd = down\nlet c = before(d)",
        "down up",
    );
}

// ADR 0027: the initial value of a `state` is one of its assignments.
#[test]
fn a_state_has_its_initial_value_too() {
    check_with_bools("state c = up", "up");
    check_with_bools("state c = up\nc = down", "down up");
    check_with_bools(
        "state s = if p then up else muted\ns = down\nlet c = s",
        "down muted up",
    );
    check_with_bools(
        "fn f(go, a) {\nstate s = a\nif go { s = down }\nreturn s\n}\nlet c = f(p, up)",
        "down up",
    );
}

// ADR 0027: a `fade` of a colour's own history gives it one more opacity.
#[test]
fn a_colour_can_fade_its_own_history() {
    check_with_bools(
        "let c = up\nc = if p then up else fade(c[1], 40%)",
        "up up*40%",
    );
    check_with_bools("state c = up\nif p { c = fade(c[1], 40%) }", "up up*40%");
    check_with_bools(
        "state c = up\nif p { c = fade(c[1], 40%) } else if q { c = fade(c[1], 20%) }",
        "up up*20% up*40%",
    );
    check_with_bools(
        "let c = up\nfor i in 0..3 { c = fade(c, 40%) }",
        "up up*40%",
    );
    // Every way from `s` back to it fades, so only the initial value isn't faded.
    check_with_bools(
        "state s = up\nlet c = fade(s[1], 20%)\ns = fade(c, 40%)",
        "up*20%",
    );
    check_with_bools(
        "state s = up\nlet c = s[1]\ns = fade(fade(s[1], 20%), 40%)",
        "up up*40%",
    );
    // Two states that take each other's colour, one of them faded.
    let two = "state a = up\nstate b = down\na = fade(b[1], 50%)\nb = a[1]\n";
    check_with_bools(&format!("{two}let c = a"), "down*50% up up*50%");
    check_with_bools(&format!("{two}let c = b"), "down down*50% up up*50%");
    check_with_bools(
        "state c = mix(up, down, 50%)\nif p { c = fade(c[1], 40%) }",
        "mix(up, down, 50%) mix(up, down, 50%)*40%",
    );
}

const FEEDS_BACK: &str = "this `mix` can take a colour it made itself, because its result goes back \
                          into a name or a list it reads; keep the result in a name of its own, as in \
                          `let mixed = mix(…)`, and don't assign that back or put it in that list";

// ADR 0027, "A colour that feeds back": on the same bar, in a loop, or through history.
#[test]
fn a_mix_cannot_take_its_own_colour() {
    for (code, place) in [
        ("let c = up\nc = mix(c, down, 50%)", "Line 4, column 5"),
        ("let c = up\nc = mix(down, c, 50%)", "Line 4, column 5"),
        ("let c = up\nc = mix(c[1], down, 50%)", "Line 4, column 5"),
        ("state c = up\nc = mix(c[1], down, 50%)", "Line 4, column 5"),
        (
            "let c = up\nfor i in 0..3 {\nc = mix(c, down, 50%)\n}",
            "Line 5, column 5",
        ),
        (
            "state c = up\nc = fade(mix(c[1], down, 50%), 20%)",
            "Line 4, column 10",
        ),
        (
            "state c = up\nc = mix(fade(c[1], 20%), down, 50%)",
            "Line 4, column 5",
        ),
        (
            "let c = up\nlet d = mix(up, down, 10%)\nlet e = c[bar_index]\nc = mix(d, e, 50%)",
            "Line 6, column 5",
        ),
        (
            "state a = up\nstate b = up\na = mix(b[1], down, 50%)\nb = mix(a, down, 50%)",
            "Line 5, column 5",
        ),
        // A second name that's assigned back is no fix.
        (
            "state c = up\nlet mixed = mix(c[1], down, 10%)\nc = mixed",
            "Line 4, column 13",
        ),
        // The one that only takes the other's isn't the reason.
        (
            "state a = up\nlet x = mix(a[1], down, 50%)\na = mix(a[1], down, 20%)",
            "Line 5, column 5",
        ),
        (
            "fn blend(x) {\nlet s = x\ns = mix(s, down, 50%)\nreturn s\n}\nlet c = blend(up)",
            "Line 5, column 5 (in blend, called on line 8)",
        ),
        (
            "fn kept(x) = (x + 0)[1]\nlet t = 0\nlet c = up\nfor i in 0..2 {\nt = kept(t)\n\
             c = mix(c, down, 50%)\n}",
            "Line 8, column 5",
        ),
    ] {
        assert_eq!(error_of(code), format!("{place}: {FEEDS_BACK}"), "{code}");
    }
    // It's the error in a script with too many colours too.
    let many = shades(300);
    assert_eq!(
        error_of(&format!("{many}\nstate c = up\nc = mix(c[1], down, 50%)")),
        format!("Line 304, column 5: {FEEDS_BACK}"),
    );
}

// ADR 0027: a second name is always the fix.
#[test]
fn a_mix_with_a_name_of_its_own_is_fine() {
    check_with_bools(
        "let d = up\nlet c = mix(d, down, 50%)",
        "mix(up, down, 50%)",
    );
    check_with_bools(
        "let d = up\nif p { d = muted }\nlet c = if q then mix(d, down, 50%) else d",
        "mix(muted, down, 50%) mix(up, down, 50%) muted up",
    );
    check_with_bools(
        "let c = up\nfor i in 0..3 {\nlet d = mix(up, down, 50%)\nc = d\n}",
        "mix(up, down, 50%) up",
    );
    // The history of what goes in, and not of what comes out.
    check_with_bools(
        "let d = if p then up else down\nlet c = mix(d, d[1], 50%)",
        "mix(down, down, 50%) mix(down, up, 50%) mix(up, down, 50%) mix(up, up, 50%)",
    );
}

/// `count` lines that each make a colour.
fn shades(count: u32) -> String {
    let lines: Vec<String> = (0..count)
        .map(|index| format!("let s{index} = #{index:06x}"))
        .collect();
    lines.join("\n")
}

const TOO_MANY: &str = "this script can make more than 256 colours, the most it can have; it passes \
                        the limit here; a `mix` makes one for each pair of colours it can be given";

// ADR 0027, "The limit".
#[test]
fn a_script_makes_at_most_256_colours() {
    let most = u32::try_from(MAX_COLORS).unwrap();
    check_table(&shades(most), MAX_COLORS);
    for (last, place) in [
        ("let x = up", "Line 259, column 1"),
        ("let x = fade(s0, 50%)", "Line 259, column 9"),
        ("let x = mix(s0, s1, 50%)", "Line 259, column 9"),
        (
            "fn f(a) = fade(a, 50%)\nlet x = f(s0)",
            "Line 259, column 11 (in f, called on line 260)",
        ),
    ] {
        let code = format!("{}\n{last}", shades(most));
        assert_eq!(error_of(&code), format!("{place}: {TOO_MANY}"), "{last}");
    }
    // One it has already takes no place.
    check_table(
        &format!("{}\nlet x = fade(s0, 100%)", shades(most)),
        MAX_COLORS,
    );
}

/// `first`, with an `if` for each of `count` more colours that's one of them.
fn choice_of(name: &str, count: u32, from: u32) -> String {
    let mut code = format!("let {name} = na ?? #{from:06x}\n");
    for index in 1..count {
        writeln!(
            code,
            "if close > {index} {{ {name} = #{:06x} }}",
            from.strict_add(index)
        )
        .unwrap();
    }
    code
}

// ADR 0027: a `mix` has a colour for each pair, so two sides of 15 and 15 fit with their 30 colours, and
// 16 and 16 pass the limit with them.
#[test]
fn a_mix_of_choices_counts_each_pair() {
    let code = |a: u32, b: u32| {
        let (first, second) = (choice_of("a", a, 0), choice_of("b", b, 1_000));
        format!("{first}{second}let c = mix(a, b, 50%)")
    };
    check_table(&code(15, 15), 15 * 15 + 30);
    let lines = 3 + 16 + 16;
    let expected = format!("Line {lines}, column 9: {TOO_MANY}");
    assert_eq!(
        error_of(&code(16, 16)),
        expected,
        "exactly 256 pairs, and 32 more"
    );
    assert_eq!(
        error_of(&code(16, 17)),
        format!("Line 36, column 9: {TOO_MANY}"),
        "more pairs"
    );
    // The same pairs again are the same colours.
    check_table(
        &format!("{}\nlet d = mix(a, b, 50%)", code(15, 15)),
        15 * 15 + 30,
    );
}

// ADR 0027: a setting can pass the limit, and the error is the same.
#[test]
fn a_setting_can_pass_the_limit() {
    let code = format!("input tint = #000000 \"T\"\n{}\nlet c = tint", shades(256));
    let set = |blue| {
        let paint = Paint::Rgb([0, 0, blue]);
        let color = WrittenColor {
            paint,
            opacity: 1.0,
        };
        [("tint", InputValue::Color(color))]
    };
    assert!(
        compile_source(&script(&code), &set(7)).is_ok(),
        "one it has"
    );
    let other = WrittenColor::role(Role::Up);
    assert_eq!(
        error_with(&code, &[("tint", InputValue::Color(other))]),
        format!("Line 260, column 1: {TOO_MANY}"),
    );
}

// ADR 0023, "Colours": at most 4,096 colours over all the outputs.
#[test]
fn the_outputs_have_at_most_4096_colours() {
    let code = |outputs: usize| {
        format!(
            "{}{}",
            choice_of("c", 256, 0),
            "paint_candles(c)\n".repeat(outputs)
        )
    };
    let program = compile_code(&code(16));
    let total: usize = program
        .outputs()
        .iter()
        .map(|found| found.colors.len())
        .sum();
    assert_eq!(total, 4_096, "exactly the limit");
    assert_eq!(
        error_of(&code(17)),
        "Line 275, column 1: the colours of this script's outputs, counted again for each output, can \
         come to more than 4,096, the most they can; they pass the limit here; use fewer outputs, or \
         give them fewer colours"
    );
}

// BUILTINS.md §13: what doesn't change from bar to bar, with its place in the source.
#[test]
fn an_output_says_what_it_is() {
    let code = "\
input shift = 2 \"S\"
plot(close, \"A \\\"b\\\" {{x}}\\u{e9}\", offset: shift * -3)
hline(50 + shift, \"H\")
marker(close > open, \"M\", offset: 4_294_967_295)
fill(open, close)
paint_candles(up)
paint_background(up)
show(\"r\", \"c\", close)";
    let source = script(code);
    let program = compile_source(&source, &[]).unwrap();
    let title = |text: &str| text.to_owned();
    let kinds: Vec<OutputKind> = program
        .outputs()
        .iter()
        .map(|found| found.kind.clone())
        .collect();
    assert_eq!(
        kinds,
        [
            OutputKind::Plot {
                title: title("A \"b\" {x}\u{e9}"),
                offset: -6
            },
            OutputKind::Hline {
                title: title("H"),
                price: 52.0
            },
            OutputKind::Marker {
                title: title("M"),
                offset: 4_294_967_295
            },
            OutputKind::Fill,
            OutputKind::PaintCandles,
            OutputKind::PaintBackground,
            OutputKind::Show,
        ]
    );
    let spans: Vec<&str> = program
        .outputs()
        .iter()
        .map(|found| found.span.text(&source))
        .collect();
    assert_eq!(spans[4], "paint_candles(up)", "the call");
}

// A plot can be moved further than any chart goes.
#[test]
fn an_offset_past_every_bar_is_the_furthest() {
    let program = compile_code("plot(1, \"A\", offset: 1e300)\nplot(1, \"B\", offset: -1e300)");
    let offsets: Vec<i64> = program
        .outputs()
        .iter()
        .filter_map(|found| {
            if let OutputKind::Plot { offset, .. } = found.kind {
                Some(offset)
            } else {
                None
            }
        })
        .collect();
    assert_eq!(offsets, [4_294_967_295, -4_294_967_295]);
}

// ADR 0027, "Which colours count": an item has the colours of everything that `push` and `set` put in the list, wherever that
// stands, and each field its own. `remove` and `clear` take none away.
#[test]
fn an_item_has_the_colours_of_everything_put_in_its_list() {
    let list = "let xs = list(capacity: 3)\n";
    check_with_bools(&format!("{list}xs.push(up)\nlet c = xs.at(0)"), "up");
    check_with_bools(
        &format!("{list}let c = xs.at(5)\nif p {{ xs.push(up) }}\nif q {{ xs.set(1, down) }}"),
        "down up",
    );
    check_with_bools(
        &format!("{list}xs.push(up)\nxs.push(down)\nxs.clear()\nxs.remove(0)\nlet c = xs.at(0)"),
        "down up",
    );
    check_with_bools(
        &format!(
            "{list}xs.push(if p then up else na)\nlet c = up\nfor x in xs {{ c = fade(x, 40%) }}"
        ),
        "up up*40%",
    );
    check_with_bools(
        "state xs = list(capacity: 3)\nxs.push(record(a: up, by: p, b: record(c: down, d: 1)))\n\
         xs.set(0, record(a: muted, by: q, b: record(c: accent, d: 1)))\nlet c = xs.at(0).b.c",
        "accent down",
    );
    check_with_bools(
        "let xs = list(capacity: 3)\nxs.push(record(n: 1, a: up, b: down))\nlet r = xs.at(0)\nlet c = r.b",
        "down",
    );
    // What's never put in one has no colours.
    check_with_bools(&format!("{list}let c = up\nif p {{ c = xs.at(0) }}"), "up");
}

// ADR 0027, "Which colours count": a copy has the colours of the list it copies and its own, and the original none of the
// copy's. A choice and a call have the colours of each list they can give, wherever something is put in it.
#[test]
fn a_copied_or_chosen_list_has_the_colours_of_its_sources() {
    let lists = "\
fn pick(which, a, b) {
    if which { return a }
    return b
}
let xs = list(capacity: 3)
let ys = list(capacity: 3)
xs.push(up)
ys.push(down)
";
    for (code, colors) in [
        (
            "let copy = xs\ncopy.push(muted)\nlet c = copy.at(0)",
            "muted up",
        ),
        ("let copy = xs\ncopy.push(muted)\nlet c = xs.at(0)", "up"),
        (
            "let copy = xs\nlet c = copy.at(0)\nxs.push(muted)",
            "muted up",
        ),
        ("state copy = xs\nlet c = copy.at(0)", "up"),
        ("let c = (if p then xs else ys).at(0)", "down up"),
        (
            "let c = (if p then xs else if q then ys else list(capacity: 1)).at(0)",
            "down up",
        ),
        (
            "let c = pick(p, xs, ys).at(0)\nys.push(muted)",
            "down muted up",
        ),
        ("let c = pick(p, xs, xs).at(0)", "up"),
        ("let c = up\nfor x in pick(p, ys, ys) { c = x }", "down up"),
        (
            "let c = accent\nif p { c = list(capacity: 2).at(0) }",
            "accent",
        ),
    ] {
        check_with_bools(&format!("{lists}{code}"), colors);
    }
    // Each field has its own.
    check_with_bools(
        "let xs = list(capacity: 3)\nxs.push(record(a: up, b: down))\nlet copy = xs\n\
         copy.push(record(a: muted, b: accent))\nlet c = (if p then xs else copy).at(0).b",
        "accent down",
    );
}

// ADR 0027: each copy of the code has lists of its own.
#[test]
fn each_copy_has_lists_of_its_own() {
    let code = "\
fn last(x) {
    state xs = list(capacity: 2)
    xs.push(x)
    return xs.at(1)
}
let a = last(up)
let c = last(down)";
    check(code, "down");
    let passes = "\
let c = na
for i in 0..2 {
    let n = ema(close, 3)
    let xs = list(capacity: 2)
    if i == 0 { xs.push(up) } else { xs.push(down) }
    c = xs.at(0)
}";
    check(passes, "down up");
}

// ADR 0027, "A colour that feeds back": a way back through a list counts like one through a name.
#[test]
fn a_mix_that_goes_through_a_list_feeds_back() {
    let list = "state xs = list(capacity: 3)\nxs.push(up)\n";
    for (code, place) in [
        ("xs.push(mix(xs.at(0), down, 50%))", "Line 5, column 9"),
        (
            "let mixed = mix(xs.at(0), down, 50%)\nxs.push(mixed)",
            "Line 5, column 13",
        ),
        (
            "let ys = list(capacity: 3)\nfor x in xs { ys.push(mix(x, down, 50%)) }\nxs.set(0, ys.at(1))",
            "Line 6, column 23",
        ),
        (
            "let ys = xs\nxs.push(mix(ys.at(0), down, 50%))",
            "Line 6, column 9",
        ),
        (
            "xs.push(mix((if close > 1 then xs else xs).at(0), down, 50%))",
            "Line 5, column 9",
        ),
    ] {
        let found = error_of(&format!("{list}{code}"));
        assert_eq!(found, format!("{place}: {FEEDS_BACK}"), "{code}");
    }
    check(
        &format!("{list}xs.push(fade(xs.at(0), 40%))\nlet c = xs.at(0)"),
        "up up*40%",
    );
    check(
        &format!("{list}let c = mix(xs.at(0), down, 50%)"),
        "mix(up, down, 50%)",
    );
    // A copy doesn't lead back to the original.
    check(
        &format!("{list}let ys = xs\nys.push(mix(xs.at(0), down, 50%))\nlet c = ys.at(0)"),
        "mix(up, down, 50%) up",
    );
}
