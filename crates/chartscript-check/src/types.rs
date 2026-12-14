//! Types: what each value in a script is (LANGUAGE.md §5).
//!
//! The type checker (#15) works out a type for every value, keeping the types in a
//! [`table::TypeTable`] as it goes.

// The type checker that reads the table comes in the next change (#15), and only the table's own
// tests use it until then.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the type checker that uses the table comes next (#15)"
    )
)]

mod table;

use alloc::string::String;

/// A type in the [`table::TypeTable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Type(u32);

/// A field of a record type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    name: String,
    ty: Type,
}
