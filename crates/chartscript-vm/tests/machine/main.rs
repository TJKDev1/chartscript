//! The VM, from a script's text to what its names hold on each bar (ADR 0014, "A run").

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod against_reference;
#[cfg(test)]
mod draws;
#[cfg(test)]
#[path = "../compiler/generator.rs"]
mod generator;
#[cfg(test)]
mod indicators;
#[cfg(test)]
mod lists;
#[cfg(test)]
mod orders;
#[cfg(test)]
mod reference;
#[cfg(test)]
mod runs;
#[cfg(test)]
mod texts;
#[cfg(test)]
mod whens;
