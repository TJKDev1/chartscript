//! How long a text is (LANGUAGE.md §5): at most 1,024 bytes. A run checks the texts that it makes, and the
//! checker what's written out in the script.

use chartscript_syntax::ast::{AstNode as _, Text, TextPart};
use chartscript_syntax::{SyntaxNode, SyntaxTree};

use super::checker::Checker;
use crate::errors::TypeError;
use crate::walk::{Visitor, is_skipped, walk};
use crate::work::{Counted as _, count_steps};

/// The most bytes a text has (LANGUAGE.md §5; ADR 0014, "Text").
const MAX_TEXT_BYTES: u32 = 1_024;

impl Checker<'_> {
    /// Reports every text with too much written out: values, and also the names, titles and labels that no
    /// expression holds.
    pub(super) fn check_text_lengths(&mut self) {
        let tree = self.tree;
        let mut lengths = Lengths {
            tree,
            checker: self,
        };
        walk(tree.root(), &mut lengths);
    }
}

/// The walk over every text of the script.
struct Lengths<'c, 'a> {
    tree: &'a SyntaxTree,
    checker: &'c mut Checker<'a>,
}

impl<'a> Visitor<'a> for Lengths<'_, 'a> {
    fn enter(&mut self, node: SyntaxNode<'a>, _parent: SyntaxNode<'a>) -> bool {
        if is_skipped(self.tree, node) {
            return false;
        }
        let bytes = Text::cast(node).map_or(0, written_bytes);
        if bytes > MAX_TEXT_BYTES {
            let error = TypeError::TextTooLong { bytes };
            self.checker.type_error(node.span(), error);
        }
        true
    }

    fn leave(&mut self, _node: SyntaxNode<'a>) {}
}

/// How many bytes of `text` are written out, with its escapes read. What its `{…}` print comes on top.
fn written_bytes(text: Text<'_>) -> u32 {
    count_steps(text.syntax().text().len());
    let chunks = text.parts().counted().filter_map(TextPart::value);
    let bytes = chunks.fold(0_usize, |total, chunk| total.saturating_add(chunk.len()));
    u32::try_from(bytes).unwrap_or(u32::MAX)
}
