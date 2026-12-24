//! `exp` and `log`: each gives the number nearest the exact result (ADR 0013).
//!
//! They're ported from [CORE-MATH](https://core-math.gitlabpages.inria.fr/), commit
//! 441f0ee772d5643ff21b223ebdaf320505302694, under the MIT licence (LICENSE-CORE-MATH). Each file here names
//! the C file it comes from. `scripts/core-math/` has the scripts that wrote the tables and the test data.
//!
//! **The method.** A quick calculation comes first, with pairs of `f64`s and a bound on its error. If the error
//! leaves only one possible result, that's it, which is so for all but a few inputs in a thousand. Otherwise an
//! accurate calculation decides. Tables of powers and logarithms bring each input down to a small number, for
//! which a polynomial is precise enough.
//!
//! **What differs from the C code:**
//!
//! - It rounds only to nearest, so what serves the other rounding modes is gone, and so is what sets
//!   floating-point flags and `errno`.
//! - Fused multiply-add is `libm::fma`, whose rare wrong roundings (#154) the error bounds have room for. ADR 0013
//!   says how we know.

mod double_double;
mod exp;
mod log;
mod parts;
mod steps;
mod wide128;

pub use exp::exp;
pub use log::log;
