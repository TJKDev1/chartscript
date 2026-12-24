//! Scripts, the bars they run on, and what they draw.

use chartscript::{InputValue, Paint, Role, Settings, WrittenColor};

use crate::report::report;

/// The text of a file in this folder.
macro_rules! file {
    ($folder:literal, $name:literal, $extension:literal) => {
        include_str!(concat!($folder, "/", $name, ".", $extension))
    };
}

/// Checks that `cases/NAME.chartscript` draws what `cases/NAME.txt` says over the bars of
/// `bars/BARS.csv`, with every input at its default or `with` other settings.
macro_rules! check {
    ($name:literal over $bars:literal) => {
        check!($name over $bars with &Settings::new());
    };
    ($name:literal over $bars:literal with $settings:expr) => {
        let bars = (concat!("bars/", $bars, ".csv"), file!("bars", $bars, "csv"));
        compare(
            $name,
            &report(file!("cases", $name, "chartscript"), bars, $settings),
            file!("cases", $name, "txt"),
        );
    };
}

/// Checks that `drawn` is the text of `cases/NAME.txt`, and otherwise shows the first line that differs
/// and all of `drawn`, as the file would have it.
#[track_caller]
fn compare(name: &str, drawn: &str, expected: &str) {
    assert!(
        drawn == expected,
        "`cases/{name}.txt`, {}\n\nAll that the script draws:\n\n{drawn}",
        first_difference(drawn, expected)
    );
}

/// Where two texts that aren't the same first differ, and the line of each.
fn first_difference(drawn: &str, expected: &str) -> String {
    let (mut found, mut wanted) = (drawn.lines(), expected.lines());
    for number in 1_u32.. {
        let (shown, filed) = (found.next(), wanted.next());
        if shown.is_none() && filed.is_none() {
            break;
        }
        if shown != filed {
            let [now, saved] = [shown, filed].map(|line| line.unwrap_or("(nothing)"));
            return format!(
                "line {number}:\n  the file says:    {saved}\n  the script draws: {now}"
            );
        }
    }
    "at its end: the lines are the same, but not the line end after the last".to_owned()
}

#[test]
fn a_failure_shows_the_first_line_that_differs() {
    let both = |says: &str, draws: &str| {
        format!("line 2:\n  the file says:    {says}\n  the script draws: {draws}")
    };
    for (drawn, expected, text) in [
        ("a\n b\nc\n", "a\n x\nc\n", both(" x", " b")),
        ("a\n", "a\nb\n", both("b", "(nothing)")),
        ("a\nb\n", "a\n", both("(nothing)", "b")),
    ] {
        assert_eq!(first_difference(drawn, expected), text);
    }
    let end = first_difference("a\nb\n", "a\nb");
    assert!(end.starts_with("at its end"), "{end}");
}

// LANGUAGE.md §8, BUILTINS.md §13: every kind of output, with colours that change.
#[test]
fn every_output() {
    check!("every_output" over "eight_days");
}

// LANGUAGE.md §6: a setting takes the place of an input's default, in the width of a line, a colour and
// its opacity.
#[test]
fn settings() {
    let mut settings = Settings::new();
    settings.set("days", InputValue::Number(2.0));
    settings.set("strength", InputValue::Number(0.75));
    settings.set(
        "tint",
        InputValue::Color(WrittenColor {
            paint: Paint::Role(Role::Warning),
            opacity: 1.0,
        }),
    );
    check!("settings" over "eight_days" with &settings);
}

// LANGUAGE.md §8: each tick starts from the last closed bar, so a total counts the open bar once.
#[test]
fn vwap() {
    check!("vwap" over "ticks");
}

// LANGUAGE.md §3 and §8, BUILTINS.md §14: each alert and order fires at most once on a bar, and is only sent
// for a bar that arrived live.
#[test]
fn alerts_and_orders() {
    check!("alerts_and_orders" over "ticks");
}

// LANGUAGE.md §8: a script that runs out of fuel stops there, and what it drew before stays.
#[test]
fn out_of_fuel() {
    check!("out_of_fuel" over "eight_days");
}

// LANGUAGE.md §8: a tick that runs out of fuel is as if it hadn't happened, and the script goes on.
#[test]
fn out_of_fuel_on_a_tick() {
    check!("out_of_fuel_on_a_tick" over "ticks");
}

// LANGUAGE.md §5, BUILTINS.md §12: a list of records in a `state`, which loses the ones a loop picks.
#[test]
fn lists() {
    check!("lists" over "eight_days");
}

// LANGUAGE.md §5 and §8: what a tick does to a list is gone before the next run.
#[test]
fn lists_on_ticks() {
    check!("lists_on_ticks" over "ticks");
}
