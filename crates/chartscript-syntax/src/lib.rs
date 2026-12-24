//! ChartScript's syntax: its tokens and the lexer that reads them, the parser, and the syntax tree
//! it builds ([ADR 0015]).
//!
//! [`lex`] turns a script's source into [`Token`]s, ready for the parser. Every byte of the source
//! is in exactly one token, spaces and comments included, so printing the tokens gives the source
//! back. The lexer never fails on a script within [`MAX_SCRIPT_BYTES`]: what it can't read becomes
//! an [`SyntaxKind::Error`] token, with a [`SyntaxError`] that says what's wrong in the language's
//! words (GRAMMAR.md §7).
//!
//! [`parse`] builds a [`SyntaxTree`]: every token, trivia included, with nodes over them, so
//! printing the tree gives the source back. What doesn't fit the grammar is in `Error` nodes, and
//! the tree's errors say what's wrong, at most one per statement. Typed views in [`ast`], such as
//! [`ast::LetDecl`], read its parts for the checker.
//!
//! [`read_version`] reads only the version line that starts every script ([ADR 0016]), so a host
//! can learn a script's language version without parsing it. [`lex`] and [`parse`] read the script
//! with the rules of the version its line names, and a pass after them asks
//! [`LanguageVersion::has`] whether a [`Change`] applies.
//!
//! ```
//! use chartscript_syntax::{lex, SyntaxKind};
//!
//! let source = "chartscript 1\nlet fast = ema(close, 12)\n";
//! let lexed = lex(source).expect("the script is under 1 MiB");
//! assert!(lexed.errors.is_empty());
//! let words: Vec<&str> = lexed
//!     .tokens
//!     .iter()
//!     .filter(|token| token.kind == SyntaxKind::Ident)
//!     .map(|token| token.span.text(source))
//!     .collect();
//! assert_eq!(words, ["fast", "ema", "close"]);
//! ```
//!
//! [ADR 0015]: https://github.com/TJKDev1/chartscript/blob/main/docs/adr/0015-hand-written-parser.md
//! [ADR 0016]: https://github.com/TJKDev1/chartscript/blob/main/docs/adr/0016-language-version-line.md
#![no_std]

extern crate alloc;
// For `std::thread_local!`, which holds the tests' count of steps (`work/steps.rs`).
#[cfg(test)]
extern crate std;

pub mod ast;
mod bytes;
mod change;
mod errors;
mod lexer;
mod parser;
mod span;
#[cfg(test)]
mod testing;
mod token;
mod tree;
mod version_line;
mod work;

pub use change::Change;
pub use errors::{Bracket, Expected, Fix, Nesting, SyntaxError, SyntaxErrorKind};
pub use lexer::{Lexed, lex};
pub use parser::parse;
pub use span::{LineColumn, LineIndex, Span};
pub use token::{SyntaxKind, Token};
pub use tree::{Children, Element, Elements, Node, NodeId, SyntaxNode, SyntaxToken, SyntaxTree};
pub use version_line::{LanguageVersion, VersionError, VersionErrorKind, read_version};

/// The largest script, in bytes: 1,048,576, or 1 MiB (GRAMMAR.md §7).
///
/// The largest script in the corpus is under 7 KB. The limit keeps every offset within a `u32`.
pub const MAX_SCRIPT_BYTES: usize = 1_048_576;

/// The most levels a script may nest: 256 (GRAMMAR.md §7, "Limits").
///
/// Levels count the language's brackets, `if`s, operator chains, `-` and `not`, not tree nodes. The
/// parser costs at most 3 tree levels per level, so later passes may recurse over the tree.
pub const MAX_NESTING: usize = 256;

/// The stack, in bytes, that the `script.chartscript` plugin is linked with: 1 MiB, the default
/// for Rust's WASM targets (ADR 0015, "Limits").
///
/// The parser, and each pass after it, must handle a script at [`MAX_NESTING`] within this
/// stack. The WASM tests are linked with the same stack (`scripts/check-no-std.sh`), and a test
/// parses a script at the limit of each kind of nesting in them.
pub const PLUGIN_STACK_SIZE: usize = 1_048_576;

/// The most errors a script reports: 100 (GRAMMAR.md §7, "How many errors"). A
/// [`SyntaxTree`] keeps at most this many and counts the rest in
/// [`more_errors`](SyntaxTree::more_errors).
pub const MAX_ERRORS: usize = 100;
