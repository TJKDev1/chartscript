//! ChartScript's syntax: its tokens and the lexer that reads them, the syntax tree, and later the
//! parser ([ADR 0015]).
//!
//! [`lex`] turns a script's source into [`Token`]s, ready for the parser. Every byte of the source
//! is in exactly one token, spaces and comments included, so printing the tokens gives the source
//! back. The lexer never fails on a script within [`MAX_SCRIPT_BYTES`]: what it can't read becomes
//! an [`SyntaxKind::Error`] token, with a [`SyntaxError`] that says what's wrong in the language's
//! words (GRAMMAR.md §7).
//!
//! The parser (#10, #11) builds a [`SyntaxTree`]: every token, trivia included, with nodes over
//! them, so printing the tree gives the source back. Typed views in [`ast`], such as
//! [`ast::LetDecl`], read its parts for the checker.
//!
//! [`read_version`] reads only the version line that starts every script ([ADR 0016]), so a host
//! can learn a script's language version without parsing it.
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

pub mod ast;
mod bytes;
mod errors;
mod lexer;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the parser's rules (#10, #11) are its first users"
    )
)]
mod parser;
mod span;
#[cfg(test)]
mod testing;
mod token;
mod tree;
mod version_line;

pub use errors::{Bracket, Fix, Nesting, SyntaxError, SyntaxErrorKind};
pub use lexer::{Lexed, lex};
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

/// The most errors a script reports: 100 (GRAMMAR.md §7, "How many errors"). A
/// [`SyntaxTree`] keeps at most this many and counts the rest in
/// [`more_errors`](SyntaxTree::more_errors).
pub const MAX_ERRORS: usize = 100;
