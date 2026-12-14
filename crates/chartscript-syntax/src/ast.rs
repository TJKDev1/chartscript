//! Typed views over the syntax tree, one per node kind, for the checker (ADR 0015, "The tree").
//!
//! A view wraps a [`SyntaxNode`] of its kind and reads its parts: [`LetDecl::name`],
//! [`LetDecl::value`]. Enums such as [`Expr`] and [`Stmt`] cover the kinds that can stand in one
//! place. A part a broken script may lack returns an `Option`, so the checker can skip what's
//! missing.
//!
//! Views find a part by its kind where it's the only one of that kind, and by the token that
//! separates it otherwise: a `let`'s value is the expression after `=`. Where neither would do,
//! the part has a node of its own, as an input's default has [`InputDefault`]. So a missing part
//! never makes a view return the wrong one.
//!
//! One view falls back to order: an `if` expression's branch with no `then`, as in `if a b else c`
//! (GRAMMAR.md §7, "Recovery"). There [`IfExprBranch::condition`] is the first child node and
//! [`IfExprBranch::value`] the second, each if it's an expression. Order can't pick the wrong
//! part there, because the parser reads a branch's condition before its value, with no `then` it
//! reads a value only after a condition, and an `Error` node counts in the order too: in
//! `if 1.5h b`, the condition is the `Error` node for `1.5h`, so it's missing, and `b` is the
//! value.
//!
//! A chain is one flat node (ADR 0015): `a + b - c` is a [`BinaryExpr`] whose
//! [`first`](BinaryExpr::first) operand is `a` and whose [`steps`](BinaryExpr::steps) are `+ b`
//! and `- c`. Folding the steps from the left gives `(a + b) - c`.

mod declarations;
mod expressions;
mod statements;

pub use declarations::{
    FnBody, FnDecl, GroupDecl, Header, IndicatorHeader, InputChoices, InputDecl, InputDefault,
    InputFrom, InputStep, InputTo, Item, LibraryHeader, Param, ParamList, Placement, Script,
    StrategyHeader, UseDecl, VersionLine,
};
pub use expressions::{
    Arg, BinaryExpr, BinaryOp, BinaryStep, CallSuffix, ElseExprBranch, Expr, FieldSuffix, IfExpr,
    IfExprBranch, IndexSuffix, Interpolation, IsNaExpr, Literal, NameExpr, ParenExpr, PostfixExpr,
    Suffix, Text, TextPart, UnaryExpr, UnaryOp,
};
pub use statements::{
    AssignOp, AssignStmt, Block, ElseBranch, ExprStmt, ForStmt, IfBranch, IfStmt, LetDecl,
    ReturnStmt, StateDecl, Stmt, Timing, WhenStmt, WhenTiming,
};

use crate::token::SyntaxKind;
use crate::tree::{Element, SyntaxNode, SyntaxToken};

/// A typed view of a node. It's sealed: only this module's views implement it, so a view always
/// covers a node kind the tree can hold.
pub trait AstNode<'a>: sealed::Sealed + Sized + Copy + 'a {
    /// The view of `node`, if `node` is of a kind this view covers.
    fn cast(node: SyntaxNode<'a>) -> Option<Self>;

    /// The node under the view.
    fn syntax(self) -> SyntaxNode<'a>;
}

mod sealed {
    /// Keeps [`AstNode`](super::AstNode) to this module's views.
    pub trait Sealed {}
}

/// Declares a view of each node kind named: a struct of the kind's name over a node of it.
macro_rules! views {
    ($($(#[$doc:meta])* $name:ident;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug)]
        pub struct $name<'a>(SyntaxNode<'a>);

        impl $crate::ast::sealed::Sealed for $name<'_> {}

        impl<'a> $crate::ast::AstNode<'a> for $name<'a> {
            fn cast(node: SyntaxNode<'a>) -> Option<Self> {
                (node.kind() == SyntaxKind::$name).then_some(Self(node))
            }

            fn syntax(self) -> SyntaxNode<'a> {
                self.0
            }
        }
    )*};
}

/// Declares an enum over several views, one variant each, whose `cast` tries them in order.
macro_rules! view_enum {
    (
        $(#[$doc:meta])*
        $name:ident { $($(#[$variant_doc:meta])* $variant:ident($view:ident),)* }
    ) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug)]
        #[non_exhaustive]
        pub enum $name<'a> {
            $($(#[$variant_doc])* $variant($view<'a>),)*
        }

        impl $crate::ast::sealed::Sealed for $name<'_> {}

        impl<'a> $crate::ast::AstNode<'a> for $name<'a> {
            fn cast(node: SyntaxNode<'a>) -> Option<Self> {
                None$(.or_else(|| $view::cast(node).map(Self::$variant)))*
            }

            fn syntax(self) -> SyntaxNode<'a> {
                match self {
                    $(Self::$variant(view) => view.syntax(),)*
                }
            }
        }
    };
}

use {view_enum, views};

/// The first child of `node` that is a `T`.
fn child<'a, T: AstNode<'a>>(node: SyntaxNode<'a>) -> Option<T> {
    node.children().find_map(T::cast)
}

/// The children of `node` that are `T`s.
fn children<'a, T: AstNode<'a>>(node: SyntaxNode<'a>) -> impl Iterator<Item = T> + 'a {
    node.children().filter_map(T::cast)
}

/// The tokens of `node` in no child, trivia left out.
fn own_tokens(node: SyntaxNode<'_>) -> impl Iterator<Item = SyntaxToken<'_>> + '_ {
    node.elements().filter_map(|element| match element {
        Element::Token(token) => (!token.kind().is_trivia()).then_some(token),
        Element::Node(_) => None,
    })
}

/// The first token of `node` of `kind`, in no child.
fn token(node: SyntaxNode<'_>, kind: SyntaxKind) -> Option<SyntaxToken<'_>> {
    own_tokens(node).find(|token| token.kind() == kind)
}

/// The first token of `node` whose kind is one of `kinds`, in no child.
fn token_of<'a>(node: SyntaxNode<'a>, kinds: &[SyntaxKind]) -> Option<SyntaxToken<'a>> {
    own_tokens(node).find(|token| kinds.contains(&token.kind()))
}

/// The first token of `node` of `kind` before its first token of `before`, or before its end if
/// it has none, in no child: the name before the `:` of a parameter.
fn token_before(
    node: SyntaxNode<'_>,
    before: SyntaxKind,
    kind: SyntaxKind,
) -> Option<SyntaxToken<'_>> {
    own_tokens(node)
        .take_while(|token| token.kind() != before)
        .find(|token| token.kind() == kind)
}

/// The first token of `node` of `kind` after its first token of `after`, in no child: the type
/// after the `:` of a parameter.
fn token_after(
    node: SyntaxNode<'_>,
    after: SyntaxKind,
    kind: SyntaxKind,
) -> Option<SyntaxToken<'_>> {
    own_tokens(node)
        .skip_while(|token| token.kind() != after)
        .find(|token| token.kind() == kind)
}

/// The value `table` pairs with `kind`, such as the operator of a token.
fn op_of<T: Copy>(table: &[(SyntaxKind, T)], kind: SyntaxKind) -> Option<T> {
    table
        .iter()
        .find(|(op_kind, _)| *op_kind == kind)
        .map(|(_, op)| *op)
}

/// The first child `T` of `node` before and the first after its first own token whose kind is in
/// `separators`, or `None` if it has no such token.
fn sides<'a, T: AstNode<'a>>(
    node: SyntaxNode<'a>,
    separators: &[SyntaxKind],
) -> Option<(Option<T>, Option<T>)> {
    let mut before = None;
    let mut separated = false;
    for element in node.elements() {
        match element {
            Element::Token(token) if !separated => separated = separators.contains(&token.kind()),
            Element::Token(_) => {}
            Element::Node(child) => match T::cast(child) {
                Some(view) if separated => return Some((before, Some(view))),
                Some(view) => before = before.or(Some(view)),
                None => {}
            },
        }
    }
    separated.then_some((before, None))
}

#[cfg(test)]
mod tests {
    use super::{AstNode, Expr, LetDecl, op_of, sides, token_after, token_before};
    use crate::testing::tree;
    use crate::token::SyntaxKind as K;

    #[test]
    fn views_cast_only_their_own_kind() {
        let tree = tree("let x = 1", "(LetDecl let x = (Literal 1))");
        let root = tree.root();
        let decl = root.children().next().unwrap();
        assert!(LetDecl::cast(decl).is_some(), "a `let`");
        assert!(LetDecl::cast(root).is_none(), "the root isn't one");
        assert_eq!(
            LetDecl::cast(decl).unwrap().syntax().id(),
            decl.id(),
            "same node"
        );
        assert!(Expr::cast(decl).is_none(), "a `let` isn't an expression");
    }

    #[test]
    fn sides_split_at_the_first_separator() {
        let tree = tree(
            "a b .. c d",
            "(ForStmt (NameExpr a) (NameExpr b) .. (NameExpr c) (NameExpr d))",
        );
        let node = tree.root().children().next().unwrap();
        let (before, after) = sides::<Expr<'_>>(node, &[K::DotDot]).expect("a `..`");
        assert_eq!(before.unwrap().syntax().text(), "a", "the first before");
        assert_eq!(after.unwrap().syntax().text(), "c", "the first after");
        assert!(sides::<Expr<'_>>(node, &[K::Comma]).is_none(), "no `,`");
        assert!(
            sides::<Expr<'_>>(tree.root(), &[K::DotDot]).is_none(),
            "not an own token"
        );
    }

    #[test]
    fn a_separator_with_nothing_after_it() {
        let tree = tree("a ..", "(ForStmt (NameExpr a) ..)");
        let node = tree.root().children().next().unwrap();
        let (before, after) = sides::<Expr<'_>>(node, &[K::DotDot]).expect("a `..`");
        assert_eq!(before.unwrap().syntax().text(), "a", "before");
        assert!(after.is_none(), "nothing after");
    }

    #[test]
    fn tokens_after_a_separator() {
        let tree = tree("b : c", "(Param b : c)");
        let node = tree.root().children().next().unwrap();
        let found = token_after(node, K::Colon, K::Ident).unwrap();
        assert_eq!(found.text(), "c", "after the `:`");
        assert!(token_after(node, K::Comma, K::Ident).is_none(), "no `,`");
    }

    #[test]
    fn tokens_before_a_separator() {
        let named = tree("b : c", "(Param b : c)");
        let node = named.root().children().next().unwrap();
        let found = token_before(node, K::Colon, K::Ident).unwrap();
        assert_eq!(found.text(), "b", "before the `:`");
        let unnamed_tree = tree(": c", "(Param : c)");
        let unnamed = unnamed_tree.root().children().next().unwrap();
        assert!(
            token_before(unnamed, K::Colon, K::Ident).is_none(),
            "nothing before the `:`"
        );
        let found_all = token_before(node, K::Comma, K::Ident).unwrap();
        assert_eq!(found_all.text(), "b", "no `,`, so the whole node");
    }

    #[test]
    fn op_of_finds_the_pair() {
        let table = [(K::Plus, 1), (K::Minus, 2)];
        assert_eq!(op_of(&table, K::Minus), Some(2), "found");
        assert_eq!(op_of(&table, K::Star), None, "not in the table");
    }
}
