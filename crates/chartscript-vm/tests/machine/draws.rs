//! What scripts draw on each bar, worked out by hand (LANGUAGE.md §8 and §12, BUILTINS.md §13).

use chartscript_vm::{
    Bars, Color, ColorId, Dash, Drawn, InputValue, Machine, OutputKind, Paint, Pass, Place,
    PlotKind, Program, Role, Settings, Shape, Shown, Value, WrittenColor,
};

use crate::runs::{program_with, script};

fn machine_of(code: &str) -> Machine {
    Machine::new(program_with(&script(code), &Settings::new()))
}

fn run(machine: &mut Machine, open: &[f64], close: &[f64], pass: Pass) {
    let bars = Bars {
        open,
        close,
        ..Bars::default()
    };
    machine.run(&bars, pass).unwrap();
}

/// `color` as a script writes it.
fn written(program: &Program, color: Option<ColorId>) -> String {
    let Some(id) = color else {
        return String::from("na");
    };
    let index = usize::try_from(id.index()).unwrap();
    match program.colors()[index] {
        Color::Written(WrittenColor {
            paint: Paint::Role(role),
            opacity,
        }) => format!("{role:?} {}%", (opacity * 100.0).round()).to_lowercase(),
        Color::Mix { a, b, share, .. } => format!(
            "({}, {}, {share})",
            written(program, Some(a)),
            written(program, Some(b))
        ),
        Color::Written(_) | _ => panic!("a colour the tests don't write"),
    }
}

/// What the only output of `code` draws on each bar that opens at 2 and closes at `closes`.
fn drawn_on<T>(code: &str, closes: &[f64], read: impl Fn(&Program, Drawn<'_>) -> T) -> Vec<T> {
    let mut machine = machine_of(code);
    let open = vec![2.0; closes.len()];
    let mut found = Vec::new();
    for _ in closes {
        run(&mut machine, &open, closes, Pass::Close);
        let drawn: Vec<Drawn<'_>> = machine.drawn().collect();
        assert_eq!(drawn.len(), 1, "one output");
        found.push(read(machine.program(), drawn[0]));
    }
    found
}

// BUILTINS.md §13: a plot's value, colour, width, kind and dash, and their defaults.
#[test]
fn a_plot_draws_a_point() {
    let read = |program: &Program, drawn: Drawn<'_>| {
        let Drawn::Plot {
            value,
            color,
            width,
            kind,
            dash,
        } = drawn
        else {
            panic!("a plot: {drawn:?}");
        };
        let tint = written(program, color);
        format!("{value} {tint} {width} {kind:?} {dash:?}")
    };
    assert_eq!(
        drawn_on("plot(close * 2, \"C\")", &[1.0, f64::NAN], read),
        ["2 accent 100% 1 Line Solid", "NaN accent 100% 1 Line Solid"],
        "the defaults, and `na`"
    );
    let code = "\
plot(close, \"C\", color: if close > open then up else if close < open then down else na, \
width: close + 1, kind: if close > open then histogram else steps, \
dash: if close > open then dashed else dotted, offset: 5)";
    assert_eq!(
        drawn_on(code, &[3.0, 1.0, 2.0], read),
        [
            "3 up 100% 4 Histogram Dashed",
            "1 down 100% 2 Steps Dotted",
            "2 na 3 Steps Dotted",
        ],
        "each can change, and the offset doesn't move the value"
    );
}

// BUILTINS.md §3: each name is the one the host gets.
#[test]
fn every_name_reaches_the_host() {
    for (name, expected) in [
        ("line", PlotKind::Line),
        ("histogram", PlotKind::Histogram),
        ("area", PlotKind::Area),
        ("dots", PlotKind::Dots),
        ("steps", PlotKind::Steps),
    ] {
        let code = format!("plot(close, \"C\", kind: {name})");
        let kinds = drawn_on(&code, &[1.0], |_, drawn| {
            let Drawn::Plot { kind, .. } = drawn else {
                panic!("a plot");
            };
            kind
        });
        assert_eq!(kinds, [expected], "{name}");
    }
    for (name, expected) in [
        ("solid", Dash::Solid),
        ("dashed", Dash::Dashed),
        ("dotted", Dash::Dotted),
    ] {
        let code = format!("hline(1, \"H\", dash: {name})");
        let dashes = drawn_on(&code, &[1.0], |_, drawn| {
            let Drawn::Hline { dash, .. } = drawn else {
                panic!("a line");
            };
            dash
        });
        assert_eq!(dashes, [expected], "{name}");
    }
    for (name, expected) in [
        ("circle", Shape::Circle),
        ("square", Shape::Square),
        ("diamond", Shape::Diamond),
        ("plus", Shape::Plus),
        ("triangle_up", Shape::TriangleUp),
        ("triangle_down", Shape::TriangleDown),
        ("arrow_up", Shape::ArrowUp),
        ("arrow_down", Shape::ArrowDown),
    ] {
        for (side, sits) in [("above", Place::Above), ("below", Place::Below)] {
            let code = format!("marker(true, \"M\", shape: {name}, place: {side})");
            let found = drawn_on(&code, &[1.0], |_, drawn| {
                let Drawn::Marker { shape, place, .. } = drawn else {
                    panic!("a marker");
                };
                (shape, place)
            });
            assert_eq!(found, [(expected, sits)], "{name} {side}");
        }
    }
}

// BUILTINS.md §13: a marker, with its text and where it sits.
#[test]
fn a_marker_shows_where_its_condition_holds() {
    let read = |program: &Program, drawn: Drawn<'_>| {
        let Drawn::Marker {
            shown,
            at,
            color,
            shape,
            place,
            text,
        } = drawn
        else {
            panic!("a marker: {drawn:?}");
        };
        let tint = written(program, color);
        format!("{shown} {at} {tint} {shape:?} {place:?} `{text}`")
    };
    assert_eq!(
        drawn_on("marker(close > open, \"M\")", &[1.0, 3.0], read),
        [
            "false NaN accent 100% Circle Above ``",
            "true NaN accent 100% Circle Above ``",
        ]
    );
    let code = "marker(close > open, \"M\", shape: plus, place: below, at: close + 1, \
                color: fade(up, 50%), text: \"B\\\"{{\", offset: -1)";
    assert_eq!(
        drawn_on(code, &[3.0], read),
        ["true 4 up 50% Plus Below `B\"{`"]
    );
}

// BUILTINS.md §13: lines, areas and layers.
#[test]
fn the_other_outputs_draw_their_values() {
    let code = "\
hline(50, \"H\")
fill(open, close)
fill(close, open, color: if close > open then up else na, opacity: 30%)
paint_candles(mix(up, down, 25%))
paint_background(up)
paint_background(down, opacity: 50%)";
    let mut machine = machine_of(code);
    run(&mut machine, &[2.0], &[1.0], Pass::Close);
    let program = machine.program();
    let found: Vec<String> = machine
        .drawn()
        .map(|drawn| match drawn {
            Drawn::Hline { color, dash } => format!("line {} {dash:?}", written(program, color)),
            Drawn::Fill {
                a,
                b,
                color,
                opacity,
            } => format!("fill {a} {b} {} {opacity}", written(program, color)),
            Drawn::PaintCandles { color } => format!("candles {}", written(program, color)),
            Drawn::PaintBackground { color, opacity } => {
                format!("background {} {opacity}", written(program, color))
            }
            Drawn::Plot { .. } | Drawn::Marker { .. } | Drawn::Show { .. } | _ => {
                panic!("{drawn:?}")
            }
        })
        .collect();
    assert_eq!(
        found,
        [
            "line muted 100% Dashed",
            "fill 2 1 accent 100% 0.1",
            "fill 1 2 na 0.3",
            "candles (up 100%, down 100%, 0.25)",
            "background up 100% 0.08",
            "background down 100% 0.5",
        ]
    );
}

// BUILTINS.md §13: an opacity below 0% draws as 0%, one above 100% as 100%, and `na` as 0%.
#[test]
fn an_opacity_is_from_0_to_1() {
    // A division by 0 gives `na` (LANGUAGE.md §5).
    let changing = "if close == 1 then -50% else if close == 2 then 0% else if close == 3 then 25% \
                   else if close == 4 then 100% else if close == 5 then 150% else 25% / none";
    let closes = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let expected = [0.0, 0.0, 0.25, 1.0, 1.0, 0.0];
    for call in ["fill(open, close", "paint_background(up"] {
        let code = &format!("input none = 0 \"N\"\n{call}, opacity: {changing})");
        let found = drawn_on(code, &closes, |_, drawn| match drawn {
            Drawn::Fill { opacity, .. } | Drawn::PaintBackground { opacity, .. } => opacity,
            Drawn::Plot { .. }
            | Drawn::Hline { .. }
            | Drawn::Marker { .. }
            | Drawn::PaintCandles { .. }
            | Drawn::Show { .. }
            | _ => panic!("{drawn:?}"),
        });
        assert_eq!(found, expected, "{code}");
    }
}

// BUILTINS.md §13: a width of `na` or below 0 counts as 0, and an offset ends at 4,294,967,295 bars.
#[test]
fn a_width_and_an_offset_are_ones_a_host_can_use() {
    let widths = drawn_on(
        "plot(close, \"C\", width: close)",
        &[2.5, 0.0, -1.0, f64::NAN],
        |_, drawn| {
            let Drawn::Plot { width, .. } = drawn else {
                panic!("a plot");
            };
            width
        },
    );
    assert_eq!(widths, [2.5, 0.0, 0.0, 0.0]);
    for (offset, expected) in [
        ("4_294_967_295", 4_294_967_295_i64),
        ("4_294_967_296", 4_294_967_295),
        ("-3", -3),
        ("-5e300", -4_294_967_295),
    ] {
        let machine = machine_of(&format!("plot(close, \"C\", offset: {offset})"));
        let OutputKind::Plot { offset: found, .. } = machine.program().outputs()[0].kind else {
            panic!("a plot");
        };
        assert_eq!(found, expected, "{offset}");
    }
}

// ADR 0005: whether two colours are the same at run time is whether they're one in the table (ADR 0027).
#[test]
fn equal_colours_are_built_the_same_way() {
    for (a, b, same) in [
        ("up", "fade(up, 100%)", true),
        (
            "fade(mix(up, down, 50%), 40%)",
            "fade(mix(up, down, 50%), 40%)",
            true,
        ),
        (
            "mix(up, down, 50%)",
            "fade(mix(up, down, 50%), 100%)",
            false,
        ),
        ("up", "mix(up, up, 50%)", false),
    ] {
        let source = script(&format!("let same = {a} == {b}"));
        let mut machine = Machine::new(program_with(&source, &Settings::new()));
        run(&mut machine, &[1.0], &[1.0], Pass::Close);
        let (_, found) = machine.values(&source).next().unwrap();
        assert_eq!(found, Value::Bool(same), "{a} == {b}");
        assert_eq!(machine.missed_colors(), 0);
    }
}

// BUILTINS.md §5: an input can be a `fade`'s opacity, from 0% to 100%, which is the opaque colour itself.
// `every_kind_of_constant_is_checked_with_the_settings` has one past an end.
#[test]
fn a_fade_takes_its_opacity_from_an_input() {
    let source = script("input much = 50% \"M\"\npaint_candles(fade(up, much))");
    for (much, expected, colors) in [(0.0, "up 0%", 2), (0.25, "up 25%", 2), (1.0, "up 100%", 1)] {
        let mut settings = Settings::new();
        settings.set("much", InputValue::Number(much));
        let mut machine = Machine::new(program_with(&source, &settings));
        run(&mut machine, &[1.0], &[1.0], Pass::Close);
        let Some(Drawn::PaintCandles { color }) = machine.drawn().next() else {
            panic!("candles");
        };
        assert_eq!(written(machine.program(), color), expected, "{much}");
        assert_eq!(machine.program().colors().len(), colors, "{much}");
    }
}

// BUILTINS.md §13: a cell shows a number, a bool or text.
#[test]
fn a_cell_shows_its_value() {
    let code = "\
show(\"a\", \"b\", close)
show(\"a\", \"c\", close > open, color: up)
show(\"\", \"d\", \"t\\u{e9}\")";
    let mut machine = machine_of(code);
    run(&mut machine, &[2.0], &[3.0], Pass::Close);
    let up = machine.program().colors()[0];
    assert_eq!(up, Color::Written(WrittenColor::role(Role::Up)));
    let cells: Vec<(&str, &str, Shown<'_>, bool)> = machine
        .drawn()
        .map(|drawn| {
            let Drawn::Show {
                row,
                column,
                value,
                color,
            } = drawn
            else {
                panic!("a cell: {drawn:?}");
            };
            (row, column, value, color.is_some())
        })
        .collect();
    assert_eq!(
        cells,
        [
            ("a", "b", Shown::Number(3.0), false),
            ("a", "c", Shown::Bool(true), true),
            ("", "d", Shown::Text("t\u{e9}"), false),
        ]
    );
}

// BUILTINS.md §5: `fade` replaces the opacity, each colour gives its own mix, and `na` stays `na`.
#[test]
fn colours_are_made_at_run_time() {
    let tints = |code: &str| {
        drawn_on(code, &[3.0, 1.0, 2.0], |program, drawn| {
            let Drawn::PaintCandles { color } = drawn else {
                panic!("candles");
            };
            written(program, color)
        })
    };
    let chosen = "if close > open then up else if close < open then down else na";
    assert_eq!(
        tints(&format!("paint_candles(fade(fade({chosen}, 10%), 40%))")),
        ["up 40%", "down 40%", "na"]
    );
    assert_eq!(
        tints(&format!("paint_candles(mix({chosen}, muted, 50%))")),
        [
            "(up 100%, muted 100%, 0.5)",
            "(down 100%, muted 100%, 0.5)",
            "na"
        ]
    );
    assert_eq!(
        tints(&format!("paint_candles(({chosen}) ?? muted)")),
        ["up 100%", "down 100%", "muted 100%"]
    );
    let same = format!("let c = {chosen}\npaint_candles(if c == up then warning else paper)");
    assert_eq!(tints(&same), ["warning 100%", "paper 100%", "paper 100%"]);
    let blank = format!("let c = {chosen}\npaint_candles(if c is na then warning else paper)");
    assert_eq!(tints(&blank), ["paper 100%", "paper 100%", "warning 100%"]);
    // The colour of the bar before is empty on the first (LANGUAGE.md §5).
    assert_eq!(
        tints(&format!("let c = {chosen}\npaint_candles(c[1])")),
        ["na", "up 100%", "down 100%"]
    );
    // ADR 0027: a colour that fades its own history.
    assert_eq!(
        tints("let c = up\nc = if close > open then up else fade(c[1], 40%)\npaint_candles(c)"),
        ["up 100%", "up 40%", "up 40%"]
    );
}

// LANGUAGE.md §6: an output draws with the settings of the inputs.
#[test]
fn a_setting_changes_what_is_drawn() {
    let source = script(
        "input tint = up \"T\"\ninput style = dashed \"S\"\nhline(1, \"H\", color: tint, dash: style)",
    );
    let color = WrittenColor {
        paint: Paint::Role(Role::Down),
        opacity: 0.5,
    };
    let mut settings = Settings::new();
    settings.set("tint", InputValue::Color(color));
    settings.set("style", InputValue::Dash(Dash::Dotted));
    for (with, expected) in [
        (Settings::new(), "up 100% Dashed"),
        (settings, "down 50% Dotted"),
    ] {
        let mut machine = Machine::new(program_with(&source, &with));
        run(&mut machine, &[1.0], &[1.0], Pass::Close);
        let Some(Drawn::Hline { color: tint, dash }) = machine.drawn().next() else {
            panic!("a line");
        };
        let found = format!("{} {dash:?}", written(machine.program(), tint));
        assert_eq!(found, expected);
    }
}

/// The value of the only plot, or `None` if the machine draws nothing.
fn plotted(machine: &Machine) -> Option<f64> {
    machine.drawn().next().map(|drawn| {
        let Drawn::Plot { value, .. } = drawn else {
            panic!("a plot");
        };
        value
    })
}

// LANGUAGE.md §12: each run draws, a tick too, and a run that fails leaves what's on the chart.
#[test]
fn what_is_drawn_is_of_the_last_run_that_finished() {
    let code = "\
state total = 0
total = total[1] + close
plot(total, \"T\")
let slow = 0
for i in 0..close * 1_000 { slow += 1 }";
    let mut machine = machine_of(code);
    assert_eq!(plotted(&machine), None, "nothing has run");
    let mut try_on = |closes: &[f64], pass: Pass| {
        let bars = Bars {
            close: closes,
            ..Bars::default()
        };
        let finished = machine.run(&bars, pass).is_ok();
        (finished, plotted(&machine))
    };
    assert_eq!(
        try_on(&[2_000.0], Pass::Tick),
        (false, None),
        "it ran out of fuel, so nothing has finished"
    );
    assert_eq!(try_on(&[1.0], Pass::Tick), (true, Some(1.0)));
    assert_eq!(try_on(&[2.0], Pass::Close), (true, Some(2.0)));
    assert_eq!(try_on(&[2.0, 5.0], Pass::Tick), (true, Some(7.0)));
    // It has got to the `plot` when it runs out.
    assert_eq!(try_on(&[2.0, 2_000.0], Pass::Tick), (false, Some(7.0)));
    assert_eq!(try_on(&[2.0], Pass::Tick), (false, Some(7.0)), "no bar");
    assert_eq!(try_on(&[2.0, 4.0], Pass::Tick), (true, Some(6.0)));
    assert_eq!(try_on(&[2.0, 3_000.0], Pass::Close), (false, Some(6.0)));
    machine.restart();
    assert_eq!(plotted(&machine), None, "as new");
}
