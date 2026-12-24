//! Bars from a CSV file, with the runs a host does on them.
//!
//! The first line names the columns, in any order. Each is optional:
//!
//! - `open`, `high`, `low`, `close` and `volume`: a number, or nothing for one that's missing.
//! - `time`: when the bar opened, in seconds since 1970 UTC.
//! - `pass`: `tick` for a tick of the open bar, or `close` for its last run. Without the column every
//!   row closes a bar.
//!
//! Each row is one run. The rows after a `tick` are for the same bar, up to and with its `close`. A file
//! that ends in ticks leaves its last bar open. There are no quotes, and spaces around a cell are left
//! out.

use chartscript::{Bars, Pass};

/// The runs of a file, in order.
#[derive(Debug, PartialEq)]
pub(crate) struct History {
    has_time: bool,
    runs: Vec<Run>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    /// The open, high, low, close and volume, with NaN for one that's missing.
    prices: [f64; 5],
    time: i64,
    pass: Pass,
}

/// The names of [`Run::prices`].
const PRICES: [&str; 5] = ["open", "high", "low", "close", "volume"];

const NANOSECONDS: i64 = 1_000_000_000;

impl History {
    /// Reads `text`. An error names the line.
    pub(crate) fn read(text: &str) -> Result<Self, String> {
        let mut lines = text.lines();
        let header = lines.next().unwrap_or_default();
        let columns: Vec<&str> = header.split(',').map(str::trim).collect();
        for (index, column) in columns.iter().enumerate() {
            if !PRICES.contains(column) && !["time", "pass"].contains(column) {
                return Err(format!("line 1: there's no column `{column}`"));
            }
            if columns[..index].contains(column) {
                return Err(format!("line 1: `{column}` is there twice"));
            }
        }
        let mut runs = Vec::new();
        for (number, line) in (2..).zip(lines) {
            let run = read_run(&columns, line);
            runs.push(run.map_err(|error| format!("line {number}: {error}"))?);
        }
        Ok(Self {
            has_time: columns.contains(&"time"),
            runs,
        })
    }

    /// Calls `run` for each run, with the bars up to its own and its name: `bar 3` for the only run of
    /// bar 3. If the bar has ticks, they're `bar 3, tick 1` and so on, and the run that closes it is
    /// `bar 3, close`. Bars count from 0. It stops at the first error.
    pub(crate) fn replay<E>(
        &self,
        mut run: impl FnMut(&Bars<'_>, &str, Pass) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut prices: [Vec<f64>; 5] = Default::default();
        let mut time = Vec::new();
        let (mut bar, mut ticks) = (0, 0_u32);
        for step in &self.runs {
            for (column, price) in prices.iter_mut().zip(step.prices) {
                column.truncate(bar);
                column.push(price);
            }
            if self.has_time {
                time.truncate(bar);
                time.push(step.time);
            }
            let bars = Bars {
                open: &prices[0],
                high: &prices[1],
                low: &prices[2],
                close: &prices[3],
                volume: &prices[4],
                time: &time,
            };
            if step.pass == Pass::Close {
                let closing = if ticks == 0 { "" } else { ", close" };
                run(&bars, &format!("bar {bar}{closing}"), step.pass)?;
                (bar, ticks) = (bar.saturating_add(1), 0);
            } else {
                ticks = ticks.saturating_add(1);
                run(&bars, &format!("bar {bar}, tick {ticks}"), step.pass)?;
            }
        }
        Ok(())
    }
}

/// Reads a row. An error has no line yet.
fn read_run(columns: &[&str], line: &str) -> Result<Run, String> {
    let cells: Vec<&str> = line.split(',').map(str::trim).collect();
    if cells.len() != columns.len() {
        let (found, wanted) = (cells.len(), columns.len());
        return Err(format!("{found} cells for {wanted} columns"));
    }
    let mut run = Run {
        prices: [f64::NAN; 5],
        time: 0,
        pass: Pass::Close,
    };
    for (column, cell) in columns.iter().zip(cells) {
        if let Some(index) = PRICES.iter().position(|name| name == column) {
            if !cell.is_empty() {
                run.prices[index] = number(cell).ok_or(format!("`{cell}` isn't a number"))?;
            }
        } else if *column == "time" {
            let seconds: Option<i64> = cell.parse().ok();
            let time = seconds.and_then(|count| count.checked_mul(NANOSECONDS));
            run.time = time.ok_or(format!("`{cell}` isn't a time in seconds"))?;
        } else {
            run.pass = match cell {
                "tick" => Pass::Tick,
                "close" => Pass::Close,
                _ => return Err(format!("`{cell}` isn't `tick` or `close`")),
            };
        }
    }
    Ok(run)
}

/// The number in `cell`. A missing price is an empty cell, so `NaN` and `inf` are mistakes.
fn number(cell: &str) -> Option<f64> {
    cell.parse().ok().filter(|value: &f64| value.is_finite())
}

/// What a run sees: its name, the pass, the newest close and time, and how many rows the close has.
type Seen = (String, Pass, Option<f64>, Option<i64>, usize);

/// What each run of `text` sees.
fn seen(text: &str) -> Vec<Seen> {
    let mut found = Vec::new();
    let done: Result<(), String> = History::read(text).unwrap().replay(|bars, name, pass| {
        let (close, time) = (bars.close.last().copied(), bars.time.last().copied());
        found.push((name.to_owned(), pass, close, time, bars.close.len()));
        Ok(())
    });
    assert_eq!(done, Ok(()), "nothing stops it");
    found
}

/// A run that sees this.
fn run(name: &str, pass: Pass, close: f64, time: Option<i64>, rows: usize) -> Seen {
    (name.to_owned(), pass, Some(close), time, rows)
}

#[test]
fn a_row_is_a_bar() {
    assert_eq!(
        seen("time,close\n60,1.5\n120, 2 \n"),
        [
            run("bar 0", Pass::Close, 1.5, Some(60_000_000_000), 1),
            run("bar 1", Pass::Close, 2.0, Some(120_000_000_000), 2),
        ]
    );
    assert_eq!(seen("close\n"), [], "no bars");
}

#[test]
fn ticks_replace_the_open_bar() {
    let text = "close,pass\n1,close\n2,tick\n3,tick\n4,close\n5,tick\n";
    assert_eq!(
        seen(text),
        [
            run("bar 0", Pass::Close, 1.0, None, 1),
            run("bar 1, tick 1", Pass::Tick, 2.0, None, 2),
            run("bar 1, tick 2", Pass::Tick, 3.0, None, 2),
            run("bar 1, close", Pass::Close, 4.0, None, 2),
            run("bar 2, tick 1", Pass::Tick, 5.0, None, 3),
        ]
    );
}

#[test]
fn each_column_goes_to_its_own_series() {
    let text = "volume,low,close,open,high\n5,3,4,1,2\n6,,,,\n";
    let mut found = Vec::new();
    let done: Result<(), String> = History::read(text).unwrap().replay(|bars, _, _| {
        let columns = [bars.open, bars.high, bars.low, bars.close, bars.volume];
        found.push(
            columns
                .map(|column| format!("{:?}", column.last()))
                .join(" "),
        );
        assert!(bars.time.is_empty(), "no times");
        Ok(())
    });
    assert_eq!(done, Ok(()), "nothing stops it");
    assert_eq!(
        found,
        [
            "Some(1.0) Some(2.0) Some(3.0) Some(4.0) Some(5.0)",
            "Some(NaN) Some(NaN) Some(NaN) Some(NaN) Some(6.0)",
        ]
    );
}

// A mistake in a file fails the test, instead of running on other bars than it says.
#[test]
fn a_wrong_file_is_refused() {
    for (text, expected) in [
        ("", "line 1: there's no column ``"),
        ("clse\n1\n", "line 1: there's no column `clse`"),
        ("close,open,close\n", "line 1: `close` is there twice"),
        ("open,close\n1,2\n1\n", "line 3: 1 cells for 2 columns"),
        ("close\n1\n\n2\nx\n", "line 5: `x` isn't a number"),
        ("close\nNaN\n", "line 2: `NaN` isn't a number"),
        ("time\n1.5\n", "line 2: `1.5` isn't a time in seconds"),
        (
            "time\n9999999999999\n",
            "line 2: `9999999999999` isn't a time in seconds",
        ),
        (
            "close,pass\n1,open\n",
            "line 2: `open` isn't `tick` or `close`",
        ),
    ] {
        assert_eq!(History::read(text), Err(expected.to_owned()), "{text:?}");
    }
}
