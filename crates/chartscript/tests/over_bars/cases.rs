//! Scripts, the bars they run on, and what they draw.

use chartscript::Settings;

use crate::report::report;

/// The text of a file in this folder.
macro_rules! file {
    ($folder:literal, $name:literal, $extension:literal) => {
        include_str!(concat!($folder, "/", $name, ".", $extension))
    };
}

/// Checks that `cases/NAME.chartscript` draws what `cases/NAME.txt` says over the bars of
/// `bars/BARS.csv`.
macro_rules! check {
    ($name:literal over $bars:literal) => {
        compare(
            $name,
            &report(
                file!("cases", $name, "chartscript"),
                file!("bars", $bars, "csv"),
                &Settings::new(),
            ),
            file!("cases", $name, "txt"),
        );
    };
}

/// Checks that `drawn` is the text of `cases/NAME.txt`, and otherwise shows it as that file has it.
#[track_caller]
fn compare(name: &str, drawn: &str, expected: &str) {
    let mut lines = drawn.lines().zip(expected.lines());
    let same = lines.position(|(found, wanted)| found != wanted);
    let first = same.unwrap_or_else(|| drawn.lines().count().min(expected.lines().count()));
    assert!(
        drawn == expected,
        "`cases/{name}.txt` differs after line {first}; the script draws:\n\n{drawn}"
    );
}

// LANGUAGE.md §8, BUILTINS.md §13: every kind of output, with colours that change.
#[test]
fn every_output() {
    check!("every_output" over "eight_days");
}

// LANGUAGE.md §8: each tick starts from the last closed bar, so a total counts the open bar once.
#[test]
fn ticks_on_the_open_bar() {
    check!("vwap" over "ticks");
}

// LANGUAGE.md §8: a script that runs out of fuel stops there, and what it drew before stays.
#[test]
fn out_of_fuel_on_a_later_bar() {
    check!("out_of_fuel" over "eight_days");
}
