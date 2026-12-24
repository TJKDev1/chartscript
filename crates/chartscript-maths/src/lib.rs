//! ChartScript's number rules, so the checker's constant folding and the VM give the same bits
//! on every machine ([ADR 0013]).
//!
//! A **number** here is an `f64` that is finite or `na`, and `na` is a NaN. Any NaN works as an
//! argument, and an `na` that comes back is always [`NA`], the one canonical NaN. Pass a value from
//! outside a script through [`finite_or_na`] first: an infinity isn't a number. A function that
//! gets one anyway still never returns an infinity, but its result has no meaning in the language.
//!
//! [`exp`] and [`log`] are correctly rounded: ports of CORE-MATH, whose licence is in `LICENSE-CORE-MATH`.
//! `pow` isn't here yet (#91).
//!
//! ```
//! use chartscript_maths::{NA, Fixed, Shortest, divide, read_literal, round};
//!
//! assert_eq!(divide(1.0, 0.0).to_bits(), NA.to_bits());
//! assert_eq!(round(2.5, 0.0), 3.0);
//! assert_eq!(read_literal("10_000"), Ok(10_000.0));
//! assert_eq!(Shortest::new(1e21).to_string(), "1e+21");
//! assert_eq!(Fixed::new(0.125, 2).map(|fixed| fixed.to_string()), Some("0.13".to_owned()));
//! ```
//!
//! [ADR 0013]: https://github.com/TJKDev1/chartscript/blob/main/docs/adr/0013-bit-identical-numbers.md
#![no_std]

extern crate alloc;

mod arithmetic;
mod binary;
mod buffer;
mod core_math;
mod print;
mod range;
mod read;
mod round;
mod whole;

pub use arithmetic::{
    NA, abs, add, clamp, divide, equal, finite_or_na, less, less_or_equal, max, min, multiply,
    negate, remainder, subtract,
};
pub use core_math::{exp, log};
pub use print::{Fixed, Shortest};
pub use range::{RangeEnd, range_passes, range_value};
pub use read::{LiteralError, read_literal};
pub use round::{MAX_PLACES, ceil, floor, round, sqrt, whole_index};
