//! The checker's errors and their messages (LANGUAGE.md §6, "Errors for names").

use alloc::string::String;
use core::fmt;

use chartscript_syntax::{LineColumn, Span};

use crate::builtins::{Builtin, BuiltinKind};
use crate::names::DeclarationKind;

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
        declared: Span,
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
        declared: ScriptValue,
    },
    /// A function that assigns the script's `let` or `state` (LANGUAGE.md §9).
    FunctionAssignsScriptValue {
        /// How the script declared it.
        declared: ScriptValue,
    },
    /// An assignment to a name that isn't a `let` or a `state` (GRAMMAR.md §5).
    NotAssignable {
        /// What the name is.
        name: NameKind,
    },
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
            CheckErrorKind::UsedBeforeDeclaration { declared } => write!(
                f,
                "`{name}` is used before its declaration on line {}; move the declaration above \
                 this line",
                self.line(*declared)
            ),
            CheckErrorKind::UsedInOwnDeclaration => write!(
                f,
                "`{name}` is read in its own declaration, where it has no value yet"
            ),
            CheckErrorKind::DeclaredTwice {
                first,
                could_assign,
            } => self.declared_twice(f, name, *first, *could_assign),
            CheckErrorKind::HidesName { outer } => write!(
                f,
                "`{name}` is already declared on line {}, and a name can't hide another; pick \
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
            CheckErrorKind::FunctionReadsScriptValue { declared } => write!(
                f,
                "`{name}` is the script's {}, which a function can't read; pass it in as a \
                 parameter",
                keyword(*declared)
            ),
            CheckErrorKind::FunctionAssignsScriptValue { declared } => write!(
                f,
                "`{name}` is the script's {}, which a function can't change; return the new \
                 value and assign it outside the function",
                keyword(*declared)
            ),
            CheckErrorKind::NotAssignable { name: kind } => write!(
                f,
                "`{name}` is {}, so it can't be assigned; declare a `let` for the new value",
                name_kind(*kind)
            ),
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
        LineColumn::of(self.source, span.start).line
    }
}

/// The keyword that declared `value`, in backticks.
const fn keyword(value: ScriptValue) -> &'static str {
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
        BuiltinKind::Constant(_) | BuiltinKind::Method | BuiltinKind::Reserved => "reserved",
    }
}

/// What a name is, with an article: "an input", "built in".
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
