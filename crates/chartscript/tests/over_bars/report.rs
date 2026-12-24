//! What a script draws on bars, as the text the tests compare.
//!
//! Each output has a part, in source order. It starts with the output's title and every colour it can
//! have. Then come its runs, and those that draw the same one after another share a line. What has its
//! usual value is left out: a width of 1, a plot's `line` and `solid`, and a colour's full opacity.
//!
//! ```text
//! plot "Close": accent, muted opacity 0.5
//!   bar 0: 101.5 accent
//!   bar 1: 103 muted opacity 0.5
//!   bar 2, tick 1: 104 accent
//! marker "Up": up
//!   bar 0: -
//!   bar 1 to bar 2, tick 1: up circle above
//! ```
//!
//! - `-` is a marker that isn't on that bar.
//! - `na` in place of a colour draws nothing, or in a `show` gives the table's own colour.
//! - `moved 1` is an `offset` of 1.
//! - A `fill` has its two sides, its colour and its opacity: `104 to 99 up, opacity 0.1`.
//! - A `show` has its row, column, value and colour: `"Close" "Now" 103 na`.
//! - What the script fires comes after its outputs, with a line for each alert and order:
//!   `bar 2, tick 1: live enter long 25%, stop 2%`. A bar is `live` from the first one with ticks on. No
//!   order is filled, so a strategy never has a position.
//! - `failed` is a run that gave an error. The errors come last, each with its run: `bar 3: Line 10, …`.
//!   One on a run that closes its bar stops the script.
//! - Warnings come first. A script that doesn't compile gives only its errors.

use core::fmt::{Debug, Write as _};

use chartscript::{
    Amount, Color, ColorId, Dash, Drawn, Effect, Entry, Fired, Machine, Output, OutputKind, Paint,
    Pass, Place, PlotKind, Program, Script, Settings, Shown, WrittenColor,
};

use crate::history::History;

/// The name of the part with alerts and orders.
const FIRED: &str = "alerts and orders";

/// A run's name, and what each output drew in it, or `None` if it failed.
type Run = (String, Option<Vec<String>>);

/// Runs `source` over `bars`, the name and the text of a CSV file, and writes what it draws.
pub(crate) fn report(source: &str, bars: (&str, &str), settings: &Settings) -> String {
    let (file, csv) = bars;
    let history = History::read(csv).unwrap_or_else(|error| panic!("{file}, {error}"));
    let mut script = match Script::compile(source, settings) {
        Ok(script) => script,
        Err(error) => return format!("{}\n", error.located(source)),
    };
    let mut out = String::new();
    if !script.warnings().is_empty() {
        writeln!(out, "{}", script.located_warnings(source)).unwrap();
    }
    let mut runs: Vec<Run> = Vec::new();
    let (mut fired, mut errors) = (String::new(), String::new());
    let mut is_live = false;
    let stopped = history.replay(|now, name, pass| {
        if pass == Pass::Tick && !is_live {
            is_live = true;
            script.set_live_from(script.machine().closed_bars());
        }
        let done = script.run(now, pass);
        for found in script.machine().fired() {
            writeln!(fired, "  {name}: {}", effect(&found)).unwrap();
        }
        let drew = done.is_ok().then(|| cells(script.machine()));
        runs.push((name.to_owned(), drew));
        let Err(error) = done else {
            return Ok(());
        };
        writeln!(errors, "{name}: {}", error.located(source)).unwrap();
        if pass == Pass::Close {
            Err(error)
        } else {
            Ok(())
        }
    });
    assert!(
        stopped.is_ok() || script.run(&chartscript::Bars::default(), Pass::Tick) == stopped,
        "a script that stopped gives the same error again"
    );
    write_outputs(&mut out, script.machine().program(), &runs);
    if !fired.is_empty() {
        write!(out, "{FIRED}\n{fired}").unwrap();
    }
    out.push_str(&errors);
    out
}

/// What each output drew in the last run.
fn cells(machine: &Machine) -> Vec<String> {
    assert_eq!(machine.missed_colors(), 0, "every colour is in the table");
    let outputs = machine.program().outputs().iter();
    outputs
        .zip(machine.drawn())
        .map(|(output, drawn)| cell(machine.program(), output, drawn))
        .collect()
}

/// Writes a part for each output, with what it drew in `runs`.
fn write_outputs(out: &mut String, program: &Program, runs: &[Run]) {
    for (index, output) in program.outputs().iter().enumerate() {
        out.push_str(&heading(program, output));
        out.push('\n');
        let drew = |run: &Run| match &run.1 {
            Some(cells) => cells[index].clone(),
            None => "failed".to_owned(),
        };
        for same in runs.chunk_by(|a, b| drew(a) == drew(b)) {
            let first = &same[0];
            let to = match same {
                [_, .., (last, _)] => format!(" to {last}"),
                _ => String::new(),
            };
            writeln!(out, "  {}{to}: {}", first.0, drew(first)).unwrap();
        }
    }
}

/// An output's title and what else never changes, and its colours.
fn heading(program: &Program, output: &Output) -> String {
    let name = match &output.kind {
        OutputKind::Plot { title, offset } => format!("plot {title:?}{}", moved(*offset)),
        OutputKind::Hline { title, price } => format!("hline {title:?} at {price}"),
        OutputKind::Marker { title, offset } => format!("marker {title:?}{}", moved(*offset)),
        OutputKind::Fill => "fill".to_owned(),
        OutputKind::PaintCandles => "paint_candles".to_owned(),
        OutputKind::PaintBackground => "paint_background".to_owned(),
        OutputKind::Show => "show".to_owned(),
        _ => panic!("the report lacks {output:?}"),
    };
    if output.colors.is_empty() {
        return name;
    }
    let colors = output.colors.iter().map(|id| color(program, Some(*id)));
    format!("{name}: {}", colors.collect::<Vec<_>>().join(", "))
}

fn moved(offset: i64) -> String {
    unless(offset == 0, &format!("moved {offset}"))
}

/// What an output draws in a run.
fn cell(program: &Program, output: &Output, drawn: Drawn<'_>) -> String {
    let tinted = |tint: Option<ColorId>| {
        let listed = tint.is_none_or(|id| output.colors.contains(&id));
        assert!(listed, "{tint:?} is in the list of {output:?}");
        color(program, tint)
    };
    match drawn {
        Drawn::Plot {
            value,
            color: tint,
            width,
            kind,
            dash,
        } => {
            let point = format!("{} {}", number(value), tinted(tint));
            let thick = unless(
                width.to_bits() == 1.0_f64.to_bits(),
                &format!("width {width}"),
            );
            let drawn_as = unless(kind == PlotKind::Line, &word(kind));
            format!("{point}{thick}{drawn_as}{}", dashes(dash))
        }
        Drawn::Hline { color: tint, dash } => format!("{}{}", tinted(tint), dashes(dash)),
        Drawn::Marker {
            shown,
            at,
            color: tint,
            shape,
            place,
            text,
        } => {
            if !shown {
                return "-".to_owned();
            }
            let label = unless(text.is_empty(), &format!("{text:?}"));
            let side = side(at, place);
            format!("{} {} {side}{label}", tinted(tint), word(shape))
        }
        Drawn::Fill {
            a,
            b,
            color: tint,
            opacity,
        } => {
            let (from, to) = (number(a), number(b));
            format!("{from} to {to} {}, opacity {opacity}", tinted(tint))
        }
        Drawn::PaintCandles { color: tint } => tinted(tint),
        Drawn::PaintBackground {
            color: tint,
            opacity,
        } => format!("{}, opacity {opacity}", tinted(tint)),
        Drawn::Show {
            row,
            column,
            value,
            color: tint,
        } => format!("{row:?} {column:?} {} {}", held(value), tinted(tint)),
        _ => panic!("the report lacks {drawn:?}"),
    }
}

/// Where a marker is: `above`, or `at 104` for a price of its own.
fn side(at: f64, place: Place) -> String {
    if at.is_nan() {
        word(place)
    } else {
        format!("at {at}")
    }
}

/// An alert or an order, as the script writes it.
fn effect(fired: &Fired<'_>) -> String {
    let what = match fired.effect {
        Effect::Alert { message } => format!("alert {message:?}"),
        Effect::Enter(entry) => order(&entry),
        Effect::Exit { side, size } => format!("exit {} {}", word(side), amount(size)),
        Effect::Cancel => "cancel".to_owned(),
        other => panic!("the report lacks {other:?}"),
    };
    format!("{}{what}", if fired.is_live { "live " } else { "" })
}

/// An `enter`, with what the script gives of the rest.
fn order(entry: &Entry) -> String {
    let given = [
        ("stop", entry.stop.map(amount)),
        ("take", entry.take.map(amount)),
        ("stop_price", entry.stop_price.map(number)),
        ("take_price", entry.take_price.map(number)),
        ("trail", entry.trail.map(amount)),
        ("limit", entry.limit.map(number)),
    ];
    let mut text = format!("enter {} {}", word(entry.side), amount(entry.size));
    for (name, value) in given {
        if let Some(found) = value {
            write!(text, ", {name} {found}").unwrap();
        }
    }
    text
}

/// An amount in the unit the script gives it in: `100`, `25%` or `3R`.
fn amount(given: Amount) -> String {
    match given {
        Amount::Number(plain) => number(plain),
        Amount::Fraction(share) => format!("{}%", number(share * 100.0)),
        Amount::Risk(times) => format!("{}R", number(times)),
        _ => panic!("the report lacks {given:?}"),
    }
}

/// ` text`, or nothing if what it says is `usual`.
fn unless(usual: bool, text: &str) -> String {
    if usual {
        String::new()
    } else {
        format!(" {text}")
    }
}

/// The value of a `show`.
fn held(value: Shown<'_>) -> String {
    match value {
        Shown::Number(price) => number(price),
        Shown::Bool(on) => on.to_string(),
        Shown::Text(text) => format!("{text:?}"),
        _ => panic!("the report lacks {value:?}"),
    }
}

/// `value` with every digit it needs to read back the same (LANGUAGE.md §4).
fn number(value: f64) -> String {
    if value.is_nan() {
        "na".to_owned()
    } else {
        value.to_string()
    }
}

/// The script's own word for `value`: `arrow_up` for `ArrowUp`.
fn word(value: impl Debug) -> String {
    let mut text = String::new();
    for letter in format!("{value:?}").chars() {
        if letter.is_uppercase() && !text.is_empty() {
            text.push('_');
        }
        text.extend(letter.to_lowercase());
    }
    text
}

fn dashes(dash: Dash) -> String {
    unless(dash == Dash::Solid, &word(dash))
}

/// How the colour `id` is made, with its opacity unless that's 1.
fn color(program: &Program, id: Option<ColorId>) -> String {
    let Some(found) = id else {
        return "na".to_owned();
    };
    let index = usize::try_from(found.index()).unwrap();
    let (base, opacity) = match program.colors()[index] {
        Color::Written(WrittenColor { paint, opacity }) => {
            let base = match paint {
                Paint::Role(role) => word(role),
                Paint::Rgb([red, green, blue]) => format!("#{red:02x}{green:02x}{blue:02x}"),
                _ => panic!("the report lacks {paint:?}"),
            };
            let full = opacity.to_bits() == 1.0_f64.to_bits();
            (base, (!full).then_some(opacity))
        }
        Color::Mix {
            a,
            b,
            share,
            opacity,
        } => {
            let (from, to) = (color(program, Some(a)), color(program, Some(b)));
            (format!("mix({from}, {to}, {share})"), opacity)
        }
        other => panic!("the report lacks {other:?}"),
    };
    opacity.map_or(base.clone(), |share| format!("{base} opacity {share}"))
}
