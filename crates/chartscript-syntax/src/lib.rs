//! ChartScript's syntax: its tokens and the lexer that reads them, and later the parser and the
//! syntax tree ([ADR 0015]).
//!
//! [`lex`] turns a script's source into [`Token`]s, ready for the parser. Every byte of the source
//! is in exactly one token, spaces and comments included, so printing the tokens gives the source
//! back. The lexer never fails on a script within [`MAX_SCRIPT_BYTES`]: what it can't read becomes
//! an [`SyntaxKind::Error`] token, with a [`SyntaxError`] that says what's wrong in the language's
//! words (GRAMMAR.md §7).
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

mod bytes;
mod errors;
mod lexer;
mod span;
#[cfg(test)]
mod testing;
mod token;
mod version_line;

pub use errors::{Bracket, Fix, SyntaxError, SyntaxErrorKind};
pub use lexer::{Lexed, lex};
pub use span::{LineColumn, LineIndex, Span};
pub use token::{SyntaxKind, Token};
pub use version_line::{LanguageVersion, VersionError, VersionErrorKind, read_version};

/// The largest script, in bytes: 1,048,576, or 1 MiB (GRAMMAR.md §7).
///
/// The largest script in the corpus is under 7 KB. The limit keeps every offset within a `u32`.
pub const MAX_SCRIPT_BYTES: usize = 1_048_576;
