//! Types: what each value in a script is, and the errors for values of the wrong type
//! (LANGUAGE.md §5 to §7).
//!
//! [`check_types`] walks the tree in source order, after [`resolve_names`]. Types are
//! inferred: a `let` takes the type of its value, an input that of its default, and a function's
//! parameter that of what its body does with it and what its calls pass. A type the walk doesn't
//! know yet is a variable, which the first use that says more fixes: the items of a list are what
//! is pushed to it, even when the push comes below a loop over the list. A second walk checks how
//! long each text is (`types/texts.rs`). The result is [`Types`]:
//! the type of every expression and declaration, which constant each name means where ADR 0004
//! picks the constant over the script's own name, and the errors.
//!
//! A name that resolved to nothing, or that a skipped statement declares, has an unknown type,
//! which goes with every other, so a mistake gives one error. The walk follows the tree with
//! recursion, one level for each level of the tree, which is at most 773 deep. It fits in the
//! plugin's stack ([`PLUGIN_STACK_SIZE`](chartscript_syntax::PLUGIN_STACK_SIZE)) because the
//! functions open at each level keep little on it (see `types/calls.rs`).
//!
//! [`resolve_names`]: crate::resolve_names

mod calls;
mod checker;
mod expressions;
mod header;
pub(crate) mod settings;
pub(crate) mod table;
mod texts;

use alloc::sync::Arc;
use alloc::vec::Vec;

use chartscript_syntax::{NodeId, SyntaxTree};

use crate::builtins::{Builtin, Param, ValueType};
use crate::errors::CheckError;
use crate::names::{DeclarationId, Names};
use crate::work::count_steps;
use table::TypeTable;

/// Works out the type of every expression and declaration in `tree`, whose names are `names`
/// (LANGUAGE.md §5).
///
/// At most [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS) errors are kept, in source order, and
/// the rest are counted.
#[must_use]
pub fn check_types(tree: &SyntaxTree, names: &Names) -> Types {
    checker::Checker::new(tree, names).run()
}

/// The types of a script, and the errors in them.
#[derive(Clone, Debug)]
pub struct Types {
    table: TypeTable,
    /// Each expression checked and its type, in node order.
    expressions: Vec<(NodeId, Type)>,
    /// The type of each declaration, by its index, if the walk reached it.
    declarations: Vec<Option<Type>>,
    /// Each name where the constant wins over the script's declaration, in node order.
    constants: Vec<(NodeId, &'static Builtin)>,
    /// Each argument matched to a built-in's parameter, by its `Arg` node, in node order.
    parameters: Vec<(NodeId, BuiltinParam)>,
    /// In source order, at most `MAX_ERRORS`.
    errors: Vec<CheckError>,
    more_errors: usize,
}

impl Types {
    /// The type of the expression `node`, or `None` if the walk skipped it. For a `[…]` suffix,
    /// it's the type of the value the suffix reads the history of, which is the type of the read
    /// too. For the `(…)` suffix of a call that gives a list, it's the type of that list, and any other
    /// `(…)` has none.
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn of_expression(&self, node: NodeId) -> Option<Type> {
        count_steps(1);
        let found = self.expressions.binary_search_by_key(&node, |(id, _)| *id);
        found
            .ok()
            .and_then(|index| self.expressions.get(index))
            .map(|(_, ty)| *ty)
    }

    /// The type of the declaration `id`: of a function, what it returns.
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn of_declaration(&self, id: DeclarationId) -> Option<Type> {
        count_steps(1);
        self.declarations.get(id.index()).copied().flatten()
    }

    /// What `ty` is.
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn kind(&self, ty: Type) -> TypeKind<'_> {
        count_steps(1);
        self.table.kind(ty)
    }

    /// Whether values of the record type `record` have history.
    pub(crate) fn record_history(&self, record: Type) -> settings::RecordHistory<'_> {
        settings::record_history(&self.table, record)
    }

    /// The constant the name `node` means, where ADR 0004 picks it over the script's own
    /// declaration of the name: `up` in `color: up` after `let up = close > open`.
    /// [`Checked::meaning`](crate::Checked::meaning) puts the two together.
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn constant(&self, node: NodeId) -> Option<&'static Builtin> {
        count_steps(1);
        let found = self.constants.binary_search_by_key(&node, |(id, _)| *id);
        found
            .ok()
            .and_then(|index| self.constants.get(index))
            .map(|(_, builtin)| *builtin)
    }

    /// The built-in and its parameter the argument `arg`, an `Arg` node, was matched to, or
    /// `None` if it's an argument of a function the script declares or has an error of its own
    /// (BUILTINS.md §1).
    #[must_use]
    #[cfg_attr(test, track_caller)]
    pub fn parameter(&self, arg: NodeId) -> Option<BuiltinParam> {
        count_steps(1);
        let found = self.parameters.binary_search_by_key(&arg, |(id, _)| *id);
        found
            .ok()
            .and_then(|index| self.parameters.get(index))
            .map(|(_, param)| *param)
    }

    /// The errors, in source order: the first [`MAX_ERRORS`](chartscript_syntax::MAX_ERRORS).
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

/// A built-in, or a list method, and one of its parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct BuiltinParam {
    /// The built-in the call is of.
    pub builtin: &'static Builtin,
    /// The parameter the argument goes to.
    pub param: &'static Param,
}

/// A type in [`Types`]. [`Types::kind`] says what it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Type(u32);

/// What a [`Type`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum TypeKind<'a> {
    /// A number, a bool, text, a colour and the rest of LANGUAGE.md §5's table.
    Value(ValueType),
    /// A record, with its fields sorted by name.
    Record(&'a [Field]),
    /// A list of items of this type.
    List(Type),
    /// What an output, an effect or `push` gives.
    Nothing,
    /// A type that couldn't be worked out: of a name with an error, or a parameter of a function
    /// no call fixes.
    Unknown,
}

/// A field of a record type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// Always from `TypeTable::field_name`: two names are compared by their `Arc`, not their text,
    /// which may be as long as the script.
    name: Arc<str>,
    ty: Type,
}

impl Field {
    /// The field's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The field's type.
    #[must_use]
    pub const fn ty(&self) -> Type {
        self.ty
    }
}
