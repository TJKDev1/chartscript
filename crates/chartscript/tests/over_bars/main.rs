//! Runs scripts over bars from a CSV file, and compares what they draw with a file checked in beside
//! them (ADR 0011, "Fuzzing and the test harness"). Most tests of what a script gives go here.
//!
//! To add one:
//!
//! 1. Write `cases/NAME.chartscript`.
//! 2. Use the bars of a file in `bars/`, or add one. The `history` module has the format.
//! 3. Make an empty `cases/NAME.txt`, because the test doesn't compile without it.
//! 4. Add a test named after the case to `cases.rs`: `check!("NAME" over "BARS");`, or for a script whose
//!    inputs are set, `check!("NAME" over "BARS" with &settings);`.
//! 5. Run `cargo test -p chartscript --test over_bars NAME`. It fails, and shows what the script draws.
//!    Check that by hand or against other software, then save it as `cases/NAME.txt`. The `report`
//!    module has the format.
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
