//! Runs scripts over bars from a CSV file, and compares what they draw with a file checked in beside
//! them (ADR 0011, "Fuzzing and the test harness"). Most tests of what a script gives go here.
//!
//! To add one:
//!
//! 1. Write `cases/NAME.chartscript`.
//! 2. Use the bars of a file in `bars/`, or add one. The `history` module has the format.
//! 3. Add a test to `cases.rs`. The failure shows what the script draws. Check it by hand or against
//!    other software, and save it as `cases/NAME.txt`. The `report` module has the format.
//!
//! A change to what a script draws shows as a diff of its file, which is reviewed like code.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod cases;
#[cfg(test)]
mod history;
#[cfg(test)]
mod report;
