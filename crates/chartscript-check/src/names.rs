//! Names and scopes: which declaration or built-in each name in a script means (LANGUAGE.md §6,
//! GRAMMAR.md §5, "Names").
//!
//! [`resolve_names`] walks the tree once, in source order, and gives back [`Names`]: every
//! declaration, what each name in an expression resolves to, keyed by the [`NodeId`] of its
//! `NameExpr`, and the errors. Later checks look a name up there instead of resolving it again,
//! and keep what they learn about a declaration, such as its type, by its [`DeclarationId`].
//!
//! The rules are LANGUAGE.md §6, "Scopes".
//!
//! Later checks look a name up in [`Names`] and accept two things without an error of their own:
//! a [`Resolution::Unresolved`] and a [`Declaration::skipped`]. A name that is also a constant
//! resolves to the script's declaration if there is one, except in a function, which can't see the
//! script's `let` and `state`. The type checker decides where the
//! constant wins (ADR 0004). `live` and `all` resolve to the built-in, and the placement rules
//! ([`check_placement`](crate::check_placement)) limit where they may go.
//!
//! A statement that holds a syntax error is skipped, as ADR 0015 says. A name it declares is still
//! declared, with [`Declaration::skipped`] set, so its uses resolve and give no error of their
//! own. Names in a skipped statement have no entry in the table.
//!
//! Lookups go through a `BTreeMap` from each name to its declarations, so a script of 1 MiB of
//! declarations resolves in `O(n log n)`.

mod resolver;
pub(crate) mod suggest;

use alloc::vec::Vec;

use chartscript_syntax::{NodeId, Span, SyntaxTree};

use crate::builtins::Builtin;
use crate::errors::CheckError;
use crate::work::count_steps;

/// Resolves every name in `tree` (LANGUAGE.md §6).
///
/// The tree's language version picks the built-ins, and a tree without one gets the newest
/// version's, as the parser does (ADR 0016). At most [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS)
/// errors are kept, in source order, and the rest are counted.
#[must_use]
pub fn resolve_names(tree: &SyntaxTree) -> Names {
    resolver::Resolver::new(tree).run()
}

/// The names of a script: its declarations, what each name in it resolves to, and the errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    /// In the order the walk declared them, which is source order.
    declarations: Vec<Declaration>,
    /// Each declaring node and its declaration, in node order.
    declared_by: Vec<(NodeId, DeclarationId)>,
    /// Each `NameExpr` checked and what it resolves to, in node order.
    uses: Vec<(NodeId, Resolution)>,
    /// In source order, at most `MAX_ERRORS`.
    errors: Vec<CheckError>,
    /// How many errors past `MAX_ERRORS` were left out.
    more_errors: usize,
}

impl Names {
    /// Every declaration, in source order.
    #[must_use]
    pub fn declarations(&self) -> &[Declaration] {
        &self.declarations
    }

    /// The declaration with this id.
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn declaration(&self, id: DeclarationId) -> Option<&Declaration> {
        count_steps(1);
        self.declarations.get(id.index())
    }

    /// The declaration a node makes: a `let`, `state`, `input`, `fn`, parameter, `for` loop or
    /// `use`.
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn declared_by(&self, node: NodeId) -> Option<DeclarationId> {
        count_steps(1);
        let found = self
            .declared_by
            .binary_search_by_key(&node, |(declaring, _)| *declaring);
        found
            .ok()
            .and_then(|index| self.declared_by.get(index))
            .map(|(_, id)| *id)
    }

    /// What the `NameExpr` node `name` resolves to, or `None` if it's in a skipped statement or
    /// isn't a `NameExpr`.
    ///
    /// Where a constant wins over the script's declaration (ADR 0004), this is still the
    /// declaration. [`Checked::meaning`](crate::Checked::meaning) gives what the name means.
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn resolution(&self, name: NodeId) -> Option<Resolution> {
        count_steps(1);
        let found = self
            .uses
            .binary_search_by_key(&name, |(use_node, _)| *use_node);
        found
            .ok()
            .and_then(|index| self.uses.get(index))
            .map(|(_, resolution)| *resolution)
    }

    /// Every `NameExpr` checked and what it resolves to, in source order.
    #[must_use]
    pub fn uses(&self) -> &[(NodeId, Resolution)] {
        &self.uses
    }

    /// The errors, in source order: the first
    /// [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS).
    #[must_use]
    pub fn errors(&self) -> &[CheckError] {
        &self.errors
    }

    /// How many errors past the first [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS) were left
    /// out.
    #[must_use]
    pub const fn more_errors(&self) -> usize {
        self.more_errors
    }
}

/// A name the script declares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Declaration {
    /// What declares it.
    pub kind: DeclarationKind,
    /// The name's token.
    pub name: Span,
    /// The node that declares it: a `LetDecl`, `StateDecl`, `InputDecl`, `FnDecl`, `Param`,
    /// `ForStmt` or `UseDecl`.
    pub node: NodeId,
    /// Whether its statement holds a syntax error, so the checker skipped it (ADR 0015). Its type
    /// is unknown, and every use accepts it without an error.
    pub skipped: bool,
}

/// What declares a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DeclarationKind {
    /// `input`.
    Input,
    /// `let`.
    Let,
    /// `state`.
    State,
    /// `fn`.
    Function,
    /// A function's parameter.
    Parameter,
    /// A `for` loop's variable.
    LoopVariable,
    /// A library's name after `as` in a `use`.
    Library,
}

/// A declaration's index in [`Names::declarations`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeclarationId(u32);

impl DeclarationId {
    /// The index.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// The index in a table kept by declaration, or [`usize::MAX`], which no table reaches, on a
    /// target where it doesn't fit.
    pub(crate) fn index(self) -> usize {
        usize::try_from(self.0).unwrap_or(usize::MAX)
    }
}

/// What a name resolves to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Resolution {
    /// A name the script declares.
    Declared(DeclarationId),
    /// A built-in.
    Builtin(&'static Builtin),
    /// Nothing: the name has an error, and later checks accept it without one of their own.
    Unresolved,
}
