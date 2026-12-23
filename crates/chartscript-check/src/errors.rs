//! The checker's errors and their messages: those for names (LANGUAGE.md §6), for types and calls
//! ([`TypeError`]), for history and `na` ([`HistoryError`]), and for where a statement or a call
//! may go ([`PlacementError`]), for constants ([`ConstantError`]), and how an error names a type
//! ([`TypeName`]).

mod constants;
mod history;
mod placement;
mod type_names;
mod types;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use chartscript_syntax::{LineColumn, MAX_ERRORS, Span};

use crate::builtins::{Builtin, BuiltinKind};
use crate::names::DeclarationKind;

pub use constants::{
    Assigned, Bound, ConstantError, ConstantUse, NeedsConstant, Passed, ValueFrom,
};
pub(crate) use constants::{shown, shown_percent};
pub use history::{Brackets, HistoryError};
pub use placement::{Enclosing, PlacementError, Skipped};
pub use type_names::TypeName;
pub use types::{Arity, InputPart, Keyword, Operator, TypeError, WrittenAs};

/// An error the checker found: where it is and what's wrong.
///
/// [`message`](Self::message) gives the text a user sees after the line and column, in the
/// language's words.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CheckError {
    /// The source the error points at, such as the name that's wrong.
    pub span: Span,
    /// What's wrong.
    pub kind: CheckErrorKind,
}

impl CheckError {
    /// An error of `kind` at `span`. The compiler makes them for what only it can check, such as a
    /// constant worked out from the settings.
    #[must_use]
    pub const fn new(span: Span, kind: CheckErrorKind) -> Self {
        Self { span, kind }
    }

    /// The error's message, in the language's words. It quotes `source`, the script the error was
    /// found in, and gives the line of any other place it names.
    #[must_use]
    pub fn message<'a>(&'a self, source: &'a str) -> impl fmt::Display + 'a {
        Message {
            error: self,
            source,
        }
    }
}

/// The first [`MAX_ERRORS`] errors a pass finds, in source order, and how many more it found.
///
/// A script can have an error on every line, so the errors past those are counted, never stored.
/// The passes find errors mostly in source order, so an error rarely starts before every one
/// kept.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptErrors {
    /// At most `MAX_ERRORS`, in the order found.
    kept: Vec<CheckError>,
    more: usize,
}

impl KeptErrors {
    /// Keeps `error` if it's among the first `MAX_ERRORS` in source order so far, in place of the
    /// kept one that starts last, and counts it or the one it replaces.
    pub(crate) fn push(&mut self, error: CheckError) {
        if self.kept.len() < MAX_ERRORS {
            self.kept.push(error);
            return;
        }
        self.more = self.more.saturating_add(1);
        if let Some(latest) = self.latest()
            && let Some(kept) = self.kept.get(latest)
            && error.span.start < kept.span.start
        {
            // Not put in its slot: `kept` stays in the order found, which `into_sorted` keeps for
            // errors that start together.
            self.kept.remove(latest);
            self.kept.push(error);
        }
    }

    /// Whether an error at `span` would be kept, for an error whose message takes work to make.
    pub(crate) fn keeps(&self, span: Span) -> bool {
        self.kept.len() < MAX_ERRORS
            || self
                .latest()
                .and_then(|latest| self.kept.get(latest))
                .is_some_and(|kept| span.start < kept.span.start)
    }

    /// The errors kept, in source order, and how many more were found.
    pub(crate) fn into_sorted(mut self) -> (Vec<CheckError>, usize) {
        self.kept.sort_by_key(|error| error.span.start);
        (self.kept, self.more)
    }

    /// The place of the kept error that starts last, the later one of two that start together.
    fn latest(&self) -> Option<usize> {
        self.kept
            .iter()
            .enumerate()
            .max_by_key(|(_, error)| error.span.start)
            .map(|(index, _)| index)
    }
}

/// The longest source a message quotes in a fix. Longer source, or source over more than one
/// line, is written `x`.
const QUOTED_BYTES: usize = 40;

/// The line `span` starts on in `source`.
fn line_of(source: &str, span: Span) -> u32 {
    LineColumn::of(source, span.start).line
}

/// `text` as a fix quotes it: itself when it's short and on one line, and `x` otherwise.
fn quoted(text: &str) -> &str {
    if text.len() <= QUOTED_BYTES && !text.contains('\n') {
        text
    } else {
        "x"
    }
}

/// What a [`CheckError`] is about.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CheckErrorKind {
    /// A name that is neither built in nor declared in a scope around it.
    UnknownName {
        /// A built-in or a declared name a few letters away, which the script may have meant.
        suggestion: Option<String>,
    },
    /// A name used above its declaration (LANGUAGE.md §6).
    UsedBeforeDeclaration {
        /// The name in the declaration.
        declaration: Span,
    },
    /// A name read in its own declaration, as in `let x = x + 1`, before it has a value.
    UsedInOwnDeclaration,
    /// A name declared a second time in the same scope (LANGUAGE.md §6).
    DeclaredTwice {
        /// The name in the first declaration.
        first: Span,
        /// Whether both declarations are `let` or `state`, so the second was likely meant as an
        /// assignment.
        could_assign: bool,
    },
    /// A name declared in an inner scope that hides the same name in an outer one
    /// (LANGUAGE.md §6).
    HidesName {
        /// The name in the outer declaration.
        outer: Span,
    },
    /// A declaration of a built-in function, value or reserved name (LANGUAGE.md §4).
    HidesBuiltin {
        /// The built-in.
        builtin: &'static Builtin,
    },
    /// A `return` outside a function's body (GRAMMAR.md §5).
    ReturnOutsideFunction,
    /// A function that reads the script's `let` or `state` (LANGUAGE.md §9).
    FunctionReadsScriptValue {
        /// How the script declared it.
        keyword: ScriptValue,
    },
    /// A function that assigns the script's `let` or `state` (LANGUAGE.md §9).
    FunctionAssignsScriptValue {
        /// How the script declared it.
        keyword: ScriptValue,
    },
    /// An assignment to a name that isn't a `let` or a `state` (GRAMMAR.md §5).
    NotAssignable {
        /// What the name is.
        what: NameKind,
    },
    /// A name in the header that isn't built in. The header comes before every declaration, and
    /// its options take constants only (LANGUAGE.md §6).
    NameInHeader,
    /// An error in the types of a script or in a call's arguments (LANGUAGE.md §5 to §7).
    Type(TypeError),
    /// An error in a read of history, of a `state` or of `na` (LANGUAGE.md §5 and §6).
    History(HistoryError),
    /// An error in where a statement or a call goes (LANGUAGE.md §8 and §9).
    Placement(PlacementError),
    /// An error in a value that must be a constant, or in the constant (BUILTINS.md §2).
    Constant(ConstantError),
}

/// How the script declared a value outside its functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ScriptValue {
    /// With `let`.
    Let,
    /// With `state`.
    State,
}

/// What a name is, for an error about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NameKind {
    /// A name the script declared.
    Declared(DeclarationKind),
    /// A built-in.
    Builtin(BuiltinKind),
}

/// An error's message, with the source it quotes.
struct Message<'a> {
    error: &'a CheckError,
    source: &'a str,
}

impl fmt::Display for Message<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.error.span.text(self.source);
        match &self.error.kind {
            CheckErrorKind::UnknownName { suggestion } => match suggestion {
                Some(meant) => write!(f, "`{name}` isn't declared; did you mean `{meant}`?"),
                None => write!(
                    f,
                    "`{name}` isn't declared; declare it above this line, as in `let {name} = …`"
                ),
            },
            CheckErrorKind::UsedBeforeDeclaration { declaration } => write!(
                f,
                "`{name}` is used before its declaration on line {}; move the declaration above \
                 this line",
                self.line(*declaration)
            ),
            CheckErrorKind::UsedInOwnDeclaration => write!(
                f,
                "`{name}` is read in its own declaration, where it has no value yet; read last \
                 bar's value with `{name}[1]` after the declaration, or use another name"
            ),
            CheckErrorKind::DeclaredTwice {
                first,
                could_assign,
            } => self.declared_twice(f, name, *first, *could_assign),
            CheckErrorKind::HidesName { outer } => write!(
                f,
                "`{name}` is already declared on line {}, outside this block or function; pick \
                 another name",
                self.line(*outer)
            ),
            CheckErrorKind::HidesBuiltin { builtin } => write!(
                f,
                "`{name}` is {} ({}); pick another name",
                builtin_kind(builtin.kind),
                builtin.doc
            ),
            CheckErrorKind::ReturnOutsideFunction => {
                f.write_str("`return` only goes in a function's body")
            }
            CheckErrorKind::FunctionReadsScriptValue { keyword } => {
                function_touches(f, name, *keyword, false)
            }
            CheckErrorKind::FunctionAssignsScriptValue { keyword } => {
                function_touches(f, name, *keyword, true)
            }
            CheckErrorKind::NotAssignable { what } => write!(
                f,
                "`{name}` is {}, so it can't be assigned; declare a `let` for the new value",
                name_kind(*what)
            ),
            CheckErrorKind::NameInHeader => write!(
                f,
                "`{name}` isn't built in, and the header's options take constants only; write \
                 the value itself, as in `capital: 10_000`"
            ),
            CheckErrorKind::Type(error) => error.write(f, name, self.source),
            CheckErrorKind::History(error) => error.write(f, name, self.source),
            CheckErrorKind::Placement(error) => error.write(f, name),
            CheckErrorKind::Constant(error) => error.write(f, name, self.source),
        }
    }
}

impl Message<'_> {
    fn declared_twice(
        &self,
        f: &mut fmt::Formatter<'_>,
        name: &str,
        first: Span,
        could_assign: bool,
    ) -> fmt::Result {
        let line = self.line(first);
        write!(f, "`{name}` is already declared on line {line}; ")?;
        if could_assign {
            write!(f, "to change it, write `{name} = …`")
        } else {
            f.write_str("pick another name")
        }
    }

    /// The line `span` starts on.
    fn line(&self, span: Span) -> u32 {
        line_of(self.source, span)
    }
}

/// The message for a function that reads the script's `let` or `state` `name`, or assigns it when
/// `assigned`.
fn function_touches(
    f: &mut fmt::Formatter<'_>,
    name: &str,
    value: ScriptValue,
    assigned: bool,
) -> fmt::Result {
    let keyword = keyword_text(value);
    if assigned {
        write!(
            f,
            "`{name}` is the script's {keyword}, which a function can't change; return the new \
             value and assign it outside the function"
        )
    } else {
        write!(
            f,
            "`{name}` is the script's {keyword}, which a function can't read; pass it in as a \
             parameter"
        )
    }
}

/// The keyword that declared `value`, in backticks.
const fn keyword_text(value: ScriptValue) -> &'static str {
    match value {
        ScriptValue::Let => "`let`",
        ScriptValue::State => "`state`",
    }
}

/// What a built-in is, for a name that can't be declared because of it.
const fn builtin_kind(kind: BuiltinKind) -> &'static str {
    match kind {
        BuiltinKind::Function => "a built-in function",
        BuiltinKind::Value => "a built-in value",
        // Constants and methods can be declared, so they never get here.
        BuiltinKind::Constant(_) | BuiltinKind::Method | BuiltinKind::Reserved => "reserved",
    }
}

/// What a name is, for "… is X, so it can't be assigned": "an input", "built in".
fn name_kind(kind: NameKind) -> &'static str {
    match kind {
        NameKind::Declared(declared) => match declared {
            DeclarationKind::Input => "an input",
            DeclarationKind::Function => "a function",
            DeclarationKind::Parameter => "a parameter",
            DeclarationKind::LoopVariable => "a loop variable",
            DeclarationKind::Library => "a library",
            DeclarationKind::Let => "a `let`",
            DeclarationKind::State => "a `state`",
        },
        NameKind::Builtin(_) => "built in",
    }
}
