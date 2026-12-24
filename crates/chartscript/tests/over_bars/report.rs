//! What a script draws on bars, as the text the tests compare.
//!
//! Each output has a part, in source order. It starts with the output's title and every colour it can
//! have. Then come its runs, and those that draw the same one after another share a line. What has its
//! usual value is left out: a width of 1, and a plot's `line` and `solid`. An error ends the text.
//!
//! ```text
//! plot "Close": accent
//!   bar 0: 101.5 accent
//!   bar 1: 103 accent
//!   bar 2, tick 1: 104 accent
//! marker "Up": up
//!   bar 0: -
//!   bar 1 to bar 2, tick 1: up Circle Above
//! ```

use core::fmt::Write as _;

use chartscript::{
    Color, ColorId, Dash, Drawn, Error, LineIndex, Machine, Output, OutputKind, Paint, PlotKind,
    Program, Script, Settings, Shown, WrittenColor,
};

use crate::history::History;

/// Runs `source` over the bars of `csv`, and writes what it draws.
pub(crate) fn report(source: &str, csv: &str, settings: &Settings) -> String {
    let history = History::read(csv).unwrap();
    let mut script = match Script::compile(source, settings) {
        Ok(script) => script,
        Err(error) => return format!("{}\n", error.located(source)),
    };
    let mut out = warnings(&script, source);
    let mut runs = Vec::new();
    let done: Result<(), Error> = history.replay(|bars, name, pass| {
        script.run(bars, pass)?;
        runs.push((name.to_owned(), cells(script.machine())));
        Ok(())
    });
    write_outputs(&mut out, script.machine().program(), &runs);
    if let Err(error) = done {
        writeln!(out, "{}", error.located(source)).unwrap();
    }
    out
}

fn warnings(script: &Script, source: &str) -> String {
    let lines = LineIndex::new(source);
    let mut out = String::new();
    for warning in script.warnings() {
        let at = lines.line_column(source, warning.span.start);
        let message = warning.message(source);
        writeln!(out, "Line {}, column {}: {message}", at.line, at.column).unwrap();
    }
    out
}

/// What each output drew in the last run.
fn cells(machine: &Machine) -> Vec<String> {
    assert_eq!(machine.missed_colors(), 0, "every colour is in the table");
    let outputs = machine.drawn();
    outputs
        .map(|drawn| cell(machine.program(), drawn))
        .collect()
}

/// Writes a part for each output, with what it drew in `runs`, each a name and a cell for each output.
fn write_outputs(out: &mut String, program: &Program, runs: &[(String, Vec<String>)]) {
    for (index, output) in program.outputs().iter().enumerate() {
        out.push_str(&heading(program, output));
        out.push('\n');
        for same in runs.chunk_by(|(_, a), (_, b)| a[index] == b[index]) {
            let (first, cells) = &same[0];
            let to = match same {
                [_, .., (last, _)] => format!(" to {last}"),
                _ => String::new(),
            };
            writeln!(out, "  {first}{to}: {}", cells[index]).unwrap();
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
fn cell(program: &Program, drawn: Drawn<'_>) -> String {
    let tinted = |tint| color(program, tint);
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
            let drawn_as = unless(kind == PlotKind::Line, &format!("{kind:?}"));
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
            let side = if at.is_nan() {
                format!("{place:?}")
            } else {
                format!("at {at}")
            };
            let label = unless(text.is_empty(), &format!("{text:?}"));
            format!("{} {shape:?} {side}{label}", tinted(tint))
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

fn dashes(dash: Dash) -> String {
    unless(dash == Dash::Solid, &format!("{dash:?}"))
}

/// How the colour `id` is made, with an opacity from 0 to 1 if it isn't opaque.
fn color(program: &Program, id: Option<ColorId>) -> String {
    let Some(found) = id else {
        return "na".to_owned();
    };
    let index = usize::try_from(found.index()).unwrap();
    let (base, opacity) = match program.colors()[index] {
        Color::Written(WrittenColor { paint, opacity }) => {
            let base = match paint {
                Paint::Role(role) => format!("{role:?}").to_lowercase(),
                Paint::Rgb([red, green, blue]) => format!("#{red:02x}{green:02x}{blue:02x}"),
                _ => panic!("the report lacks {paint:?}"),
            };
            (base, Some(opacity).filter(|share| *share < 1.0))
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
    opacity.map_or(base.clone(), |share| format!("{base} at {share}"))
}
