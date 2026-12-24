//! Every number rule against exact arithmetic on big integers, and with its bits pinned
//! (ADR 0013). `scripts/check-no-std.sh --wasm-tests` runs the same tests on WASM.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod arithmetic;
#[cfg(test)]
mod exact;
#[cfg(test)]
mod exp;
#[cfg(test)]
mod log;
#[cfg(test)]
mod pinned;
#[cfg(test)]
mod pow;
#[cfg(test)]
mod print;
#[cfg(test)]
mod range;
#[cfg(test)]
mod read;
#[cfg(test)]
mod round;
#[cfg(test)]
mod samples;
