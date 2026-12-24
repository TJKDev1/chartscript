//! The compiler, from a script's text to the listing of its program (ADR 0014, ADR 0023).

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod colors;
#[cfg(test)]
mod corpus;
#[cfg(test)]
mod errors;
#[cfg(test)]
mod generator;
#[cfg(test)]
mod history;
#[cfg(test)]
mod limits;
#[cfg(test)]
mod listings;
#[cfg(test)]
mod prices;
#[cfg(test)]
mod properties;
#[cfg(test)]
mod scripts;
