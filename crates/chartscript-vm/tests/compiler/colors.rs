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
fn check_ways(code: &str, expected: &str) {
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
    check_ways(
        "let c = if p then up else if q then down else muted",
        "down muted up",
    );
    check_ways("let c = (if p then up else na) ?? down", "down up");
    check_ways(
        "let c = fade(if p then up else down, 40%)",
        "down*40% up*40%",
    );
    check_ways(
        "let c = mix(if p then up else down, if q then up else muted, 50%)",
        "mix(down, muted, 50%) mix(down, up, 50%) mix(up, muted, 50%) mix(up, up, 50%)",
    );
    check_ways(
        "let c = fade(mix(up, down, 25%), 10%)",
        "mix(up, down, 25%)*10%",
    );
    check_ways("let c = mix(up, na, 25%)", "");
}

// ADR 0027: a field has only the colours given to that field.
#[test]
fn a_field_has_its_own_colours() {
    let records =
        "let r = record(a: up, b: down, n: 1)\nlet s = record(a: muted, b: paper, n: 2)\n";
    check_ways(&format!("{records}let c = r.b"), "down");
    check_ways(
        &format!("{records}let c = (if p then r else s).a"),
        "muted up",
    );
    check_ways(
        &format!("{records}let t = r\nif p {{ t = s }}\nlet c = t.b"),
        "down paper",
    );
    check_ways(&format!("{records}fn same(v) = v\nlet c = same(r).a"), "up");
}

// ADR 0027: every `return` of its own copy, and a parameter has its argument's.
#[test]
fn a_call_has_the_colours_of_its_returns() {
    let pick = "fn pick(go, a, b) {\nif go { return a }\nreturn b\n}\n";
    check_ways(&format!("{pick}let c = pick(p, up, down)"), "down up");
    assert_eq!(
        colors_of(&format!(
            "{CONDITIONS}{pick}paint_candles(pick(p, up, down))\npaint_background(pick(q, muted, up))"
        )),
        ["down up", "muted up"],
        "each copy has its own"
    );
    check_ways(
        "fn f(go, a) {\nlet c = a\nif go {\nc = down\nreturn c\n}\nc = fade(c, 50%)\nreturn c\n}\n\
         let c = f(p, up)",
        "down up*50%",
    );
    check_ways(
        "fn f(go) {\nfor i in 0..3 {\nif go { return up }\n}\nreturn down\n}\nlet c = f(p)",
        "down up",
    );
}

// ADR 0027: an assignment reaches a read if a way leads there without another between them.
#[test]
fn a_name_has_the_assignments_that_reach_it() {
    check_ways("let c = up\nc = down", "down");
    check_ways("let c = up\nif p { c = down }", "down up");
    check_ways(
        "let c = up\nif p { c = down } else { c = muted }",
        "down muted",
    );
    check_ways(
        "let c = up\nif p { c = down } else if q { c = muted }",
        "down muted up",
    );
    check_ways(
        "let c = up\nif p { if q { c = down } else { c = muted } }",
        "down muted up",
    );
    check_ways(
        "let c = up\nif p { if q { c = down } else { c = muted } } else { c = paper }",
        "down muted paper",
    );
    check_ways("let c = up\nif p {\nc = down\nc = muted\n}", "muted up");
    check_ways("let c = up\nif p { let d = c\nc = down\nc = d }", "up");
    check_ways(
        "let c = up\nif p { c = down }\nif q { c = muted }",
        "down muted up",
    );
    check_ways(
        "let c = up\nc = fade(c, 50%)\nc = mix(c, down, 50%)",
        "mix(up*50%, down, 50%)",
    );
}

// ADR 0027: a value read before a name changes keeps the colours the name had.
#[test]
fn a_copy_keeps_what_the_name_had() {
    check_ways("let d = up\nlet c = d\nd = down", "up");
    check_ways(
        "let d = up\nlet c = up\nif p {\nc = d\nd = down\n} else {\nd = muted\nc = d\n}",
        "muted up",
    );
}

// ADR 0027: a way ends at a `return`, and one goes past an `if` whose branches all return.
#[test]
fn a_way_ends_at_a_return() {
    let f =
        |body: &str| format!("fn f(p, q) {{\nlet c = up\n{body}\nreturn c\n}}\nlet c = f(p, q)");
    check_ways(&f("if p {\nc = down\nreturn muted\n}"), "muted up");
    check_ways(
        &f("if p {\nc = down\nreturn muted\n} else { c = paper }"),
        "muted paper",
    );
    check_ways(
        &f("if p {\nc = down\nreturn muted\n} else {\nc = paper\nreturn warning\n}"),
        "muted up warning",
    );
    check_ways(
        &f("if p {\nc = down\nif q { return c } else { return muted }\n}"),
        "down muted up",
    );
}

// ADR 0027: any number of passes, none included.
#[test]
fn a_way_makes_any_number_of_passes() {
    check_ways("let c = up\nfor i in 0..3 { c = down }", "down up");
    check_ways(
        "let c = up\nlet d = up\nfor i in 0..3 {\nc = d\nd = down\n}",
        "down up",
    );
    check_ways(
        "let c = up\nlet d = up\nfor i in 0..3 {\nd = down\nc = d\n}",
        "down up",
    );
    check_ways(
        "let c = up\nlet d = up\nfor i in 0..3 {\nd = muted\nd = down\nc = d\n}",
        "down up",
    );
    check_ways(
        "let c = up\nlet d = up\nlet e = up\nfor i in 0..3 {\nc = d\nd = e\ne = down\n}",
        "down up",
    );
    check_ways(
        "let c = up\nfor i in 0..3 {\nfor j in 0..3 {\nif p { c = down }\n}\nfor j in 0..3 {\n\
         if q { c = muted }\n}\n}",
        "down muted up",
    );
    // The first loop starts each pass with what the second left.
    check_ways(
        "let c = up\nlet d = up\nfor i in 0..3 {\nfor j in 0..3 {\nc = d\nd = down\n}\n\
         for j in 0..3 { d = muted }\nd = paper\n}",
        "down paper up",
    );
    check_ways(
        "let c = up\nfor i in 0..3 {\nlet d = down\nd = muted\nc = d\n}",
        "muted up",
    );
    check_ways(
        "fn f(p) {\nlet c = up\nfor i in 0..3 {\nc = down\nreturn muted\n}\nreturn c\n}\nlet c = f(p)",
        "muted up",
    );
}

/// A function that keeps state, so a loop that calls it is unrolled.
const KEEPS: &str = "fn kept(x) = (x + 0)[1]\nlet t = 0\n";

// ADR 0027: the copies of an unrolled loop's body follow each other.
#[test]
fn the_passes_of_an_unrolled_loop_follow_each_other() {
    let two = |body: &str| {
        format!("{KEEPS}let c = up\nlet d = up\nfor i in 0..2 {{\nt = kept(t)\n{body}\n}}")
    };
    check_ways(&two("c = down"), "down");
    check_ways(&two("c = d\nd = down"), "down");
    check_ways(&two("if p { c = down }"), "down up");
    check_ways(
        &two("c = mix(c, down, 50%)"),
        "mix(mix(up, down, 50%), down, 50%)",
    );
    check_ways(
        &format!(
            "{KEEPS}let c = up\nfor i in 0..2 {{\nt = kept(t)\nfor j in 0..3 {{ c = down }}\nc = fade(c, 50%)\n}}"
        ),
        "down*50% up*50%",
    );
}

// ADR 0027: `x[n]` has what `x` can have at the end of a run.
#[test]
fn history_has_the_colours_of_the_end_of_a_run() {
    check_ways("let d = if p then up else down\nlet c = d[1]", "down up");
    check_ways("let d = up\nlet c = d[1]\nd = down", "down");
    check_ways("let d = up\nlet c = d[0]\nd = down", "up");
    check_ways(
        "let d = up\nlet c = d[bar_index mod 2]\nd = down",
        "down up",
    );
    check_ways(
        "let d = up\nlet c = d[1]\nd = muted\nif p { d = down }",
        "down muted",
    );
    check_ways("let c = (if p then up else down)[1]", "down up");
    check_ways("let c = up[1]", "up");
    check_ways("input tint = up \"T\"\nlet c = tint[1]", "up");
    check_ways(
        "let r = record(a: up, b: down)\nlet c = r[1].b\nr = record(a: muted, b: paper)",
        "paper",
    );
    check_ways(
        "fn before(x) = x[1]\nlet d = up\nd = down\nlet c = before(d)",
        "down",
    );
    check_ways(
        "fn f(go) {\nlet d = up\nlet c = d[1]\nif go {\nd = down\nreturn c\n}\nd = muted\nreturn c\n}\n\
         let c = f(p)",
        "down muted",
    );
}

// ADR 0027: a `state` starts with its initial value or what it had at the end of a run.
#[test]
fn a_state_starts_with_what_it_ended_with() {
    check_ways("state c = up", "up");
    check_ways("state s = up\nlet c = s[1]\nif p { s = down }", "down up");
    check_ways(
        "state s = up\nlet c = s[1]\ns = down\ns = muted",
        "muted up",
    );
    check_ways("state c = up\nc = down", "down");
    check_ways("state s = up\nlet c = s[1]\ns = down", "down up");
    check_ways("state s = up\ns = down\nlet c = s[0]", "down");
    check_ways(
        "fn f(go, a) {\nstate s = a\nif go { s = down }\nreturn s\n}\nlet c = f(p, up)",
        "down up",
    );
}

// ADR 0027: a `fade` of a colour's own history gives it one more opacity.
#[test]
fn a_colour_can_fade_its_own_history() {
    check_ways(
        "let c = up\nc = if p then up else fade(c[1], 40%)",
        "up up*40%",
    );
    check_ways("state c = up\nif p { c = fade(c[1], 40%) }", "up up*40%");
    check_ways(
        "state c = up\nif p { c = fade(c[1], 40%) } else if q { c = fade(c[1], 20%) }",
        "up up*20% up*40%",
    );
    check_ways(
        "let c = up\nfor i in 0..3 { c = fade(c, 40%) }",
        "up up*40%",
    );
    // Every way from `s` back to it fades, so only the initial value isn't faded.
    check_ways(
        "state s = up\nlet c = fade(s[1], 20%)\ns = fade(c, 40%)",
        "up*20%",
    );
    check_ways(
        "state s = up\nlet c = s[1]\ns = fade(fade(s[1], 20%), 40%)",
        "up up*40%",
    );
    // Two states that take each other's colour, one of them faded.
    check_ways(
        "state a = up\nstate b = down\na = fade(b[1], 50%)\nb = a[1]\nlet c = a",
        "down*50% up*50%",
    );
    check_ways(
        "state a = up\nstate b = down\na = fade(b[1], 50%)\nb = a[1]\nlet c = b",
        "down*50% up up*50%",
    );
    check_ways(
        "state c = mix(up, down, 50%)\nif p { c = fade(c[1], 40%) }",
        "mix(up, down, 50%) mix(up, down, 50%)*40%",
    );
}

const FROM_HISTORY: &str = "this `mix` takes a colour made from its own history, so it would make a \
                            new colour on every bar; mix colours that don't depend on it";

// ADR 0027, "A colour that feeds back".
#[test]
fn a_mix_cannot_take_its_own_history() {
    for (code, place) in [
        ("let c = up\nc = mix(c[1], down, 50%)", "Line 4, column 5"),
        ("state c = up\nc = mix(down, c[1], 50%)", "Line 4, column 5"),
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
        // The one that only takes the other's isn't the reason.
        (
            "state a = up\nlet x = mix(a[1], down, 50%)\na = mix(a[1], down, 20%)",
            "Line 5, column 5",
        ),
        (
            "fn blend(x) {\nstate s = x\ns = mix(s[1], down, 50%)\nreturn s\n}\nlet c = blend(up)",
            "Line 5, column 5 (in blend, called on line 8)",
        ),
        // A loop leads back too, but the history does by itself.
        (
            "state c = up\nc = c[1]\nfor i in 0..3 { c = mix(c, down, 50%) }",
            "Line 5, column 21",
        ),
    ] {
        assert_eq!(error_of(code), format!("{place}: {FROM_HISTORY}"), "{code}");
    }
    // The history of what goes in, and not of what comes out.
    check_ways(
        "let c = up\nc = mix(up[1], down, 50%)",
        "mix(up, down, 50%)",
    );
    check_ways(
        "let d = if p then up else down\nlet c = mix(d, d[1], 50%)",
        "mix(down, down, 50%) mix(down, up, 50%) mix(up, down, 50%) mix(up, up, 50%)",
    );
}

/// The error of a `mix` that the loop on line `line` feeds back to.
fn from_loop(place: &str, line: u32) -> String {
    format!(
        "{place}: this `mix` takes a colour that an earlier pass of the loop on line {line} made with \
         it, so every pass would make a new colour; work out the mix before the loop, or take the \
         colour from a name the loop doesn't assign"
    )
}

#[test]
fn a_mix_cannot_take_a_colour_of_an_earlier_pass() {
    for (code, place, line) in [
        (
            "let c = up\nfor i in 0..3 {\nc = mix(c, down, 50%)\n}",
            "Line 5, column 5",
            4,
        ),
        (
            "let c = up\nfor i in 0..3 {\nlet d = fade(c, 20%)\nc = mix(d, down, 50%)\n}",
            "Line 6, column 5",
            4,
        ),
        // The outer loop is the one to mix before.
        (
            "let c = up\nfor i in 0..3 {\nfor j in 0..3 {\nc = mix(c, down, 50%)\n}\n}",
            "Line 6, column 5",
            4,
        ),
        (
            "let c = up\nfor i in 0..3 {\nc = up\nfor j in 0..3 {\nc = mix(c, down, 50%)\n}\n}",
            "Line 7, column 5",
            6,
        ),
    ] {
        assert_eq!(error_of(code), from_loop(place, line), "{code}");
    }
    // Each pass starts anew.
    check_ways(
        "let c = up\nfor i in 0..3 {\nc = up\nc = mix(c, down, 50%)\n}",
        "mix(up, down, 50%) up",
    );
    // A `mix` that feeds back is the error, also in a script with too many colours.
    let many = shades(300);
    assert_eq!(
        error_of(&format!("{many}\nstate c = up\nc = mix(c[1], down, 50%)")),
        format!("Line 304, column 5: {FROM_HISTORY}"),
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
                        the limit here";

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
        "Line 275, column 1: the outputs of this script can have more than 4,096 colours in all; they \
         pass the limit here"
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
    assert_eq!(offsets, [i64::MAX, -i64::MAX]);
}
