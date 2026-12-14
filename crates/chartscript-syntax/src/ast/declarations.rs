//! Views of the script, its header and the top-level declarations (GRAMMAR.md §3, §4).

use super::expressions::{Arg, Expr, Text};
use super::statements::{Block, Stmt};
use super::{child, children, token, token_after, token_before, view_enum, views};
use crate::token::SyntaxKind;
use crate::tree::{SyntaxNode, SyntaxToken};

views! {
    /// The whole script: `script` (GRAMMAR.md §3).
    Script;
    /// `chartscript 1`: `version_line`.
    VersionLine;
    /// `indicator "RSI" in pane`: a `run_header`.
    IndicatorHeader;
    /// `strategy "Cross" on chart, capital: 10_000`: a `run_header`.
    StrategyHeader;
    /// `library "levels" version 1.0`, the start of a `library_script`.
    LibraryHeader;
    /// `on chart` or `in pane`: `placement`.
    Placement;
    /// `use "levels" 1.x as lv`: `use_decl`.
    UseDecl;
    /// `fn name(params) = expr` or `fn name(params) { … }`: `fn_decl`, with `export` before it in
    /// a library.
    FnDecl;
    /// `(a, b: number)`: `params` and their brackets.
    ParamList;
    /// `b: number`: `param`.
    Param;
    /// `input length = 14 from 1 to 100 "Length"`: `input_decl` (GRAMMAR.md §4).
    InputDecl;
    /// `= 14`, an input's default.
    InputDefault;
    /// `from 1`, an input's lower bound.
    InputFrom;
    /// `to 100`, an input's upper bound.
    InputTo;
    /// `step 5`, an input's step.
    InputStep;
    /// `from ["a", "b"]`, an input's choices.
    InputChoices;
    /// `group "Bands" { … }`: `group_decl`.
    GroupDecl;
}

view_enum! {
    /// A script's header.
    Header {
        /// `indicator …`
        Indicator(IndicatorHeader),
        /// `strategy …`
        Strategy(StrategyHeader),
        /// `library …`
        Library(LibraryHeader),
    }
}

view_enum! {
    /// A top-level item: `top_item`, or an exported function of a library.
    Item {
        /// `fn …`
        Fn(FnDecl),
        /// `input …`
        Input(InputDecl),
        /// `group …`
        Group(GroupDecl),
        /// A statement.
        Stmt(Stmt),
    }
}

view_enum! {
    /// A function's body.
    FnBody {
        /// `= expr`
        Expr(Expr),
        /// `{ … }`
        Block(Block),
    }
}

impl<'a> Script<'a> {
    /// The version line.
    #[must_use]
    pub fn version_line(self) -> Option<VersionLine<'a>> {
        child(self.0)
    }

    /// The header.
    #[must_use]
    pub fn header(self) -> Option<Header<'a>> {
        child(self.0)
    }

    /// The `use` lines.
    pub fn uses(self) -> impl Iterator<Item = UseDecl<'a>> + 'a {
        children(self.0)
    }

    /// The top-level items, in order.
    pub fn items(self) -> impl Iterator<Item = Item<'a>> + 'a {
        children(self.0)
    }
}

impl<'a> VersionLine<'a> {
    /// The version, such as the `1` of `chartscript 1`, if it's well formed.
    #[must_use]
    pub fn version(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::LanguageVersion)
    }
}

impl<'a> IndicatorHeader<'a> {
    /// The title.
    #[must_use]
    pub fn title(self) -> Option<Text<'a>> {
        child(self.0)
    }

    /// Where it draws: `on chart` or `in pane`.
    #[must_use]
    pub fn placement(self) -> Option<Placement<'a>> {
        child(self.0)
    }
}

impl<'a> StrategyHeader<'a> {
    /// The title.
    #[must_use]
    pub fn title(self) -> Option<Text<'a>> {
        child(self.0)
    }

    /// Where it draws: `on chart` or `in pane`.
    #[must_use]
    pub fn placement(self) -> Option<Placement<'a>> {
        child(self.0)
    }

    /// The options after the title, such as `capital: 10_000`.
    pub fn options(self) -> impl Iterator<Item = Arg<'a>> + 'a {
        children(self.0)
    }
}

impl<'a> LibraryHeader<'a> {
    /// The library's name.
    #[must_use]
    pub fn name(self) -> Option<Text<'a>> {
        child(self.0)
    }

    /// The library's version, such as `1.0`.
    #[must_use]
    pub fn version(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Version)
    }
}

impl<'a> Placement<'a> {
    /// `chart` or `pane`, the word after `on` or `in`.
    #[must_use]
    pub fn target(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Ident)
    }
}

impl<'a> UseDecl<'a> {
    /// The library's name.
    #[must_use]
    pub fn library(self) -> Option<Text<'a>> {
        child(self.0)
    }

    /// The versions it accepts, such as `1.x`.
    #[must_use]
    pub fn versions(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::VersionRange)
    }

    /// The name after `as`.
    #[must_use]
    pub fn alias(self) -> Option<SyntaxToken<'a>> {
        token_after(self.0, SyntaxKind::AsKw, SyntaxKind::Ident)
    }
}

impl<'a> FnDecl<'a> {
    /// Whether `export` comes before it.
    #[must_use]
    pub fn is_exported(self) -> bool {
        token(self.0, SyntaxKind::ExportKw).is_some()
    }

    /// The function's name.
    #[must_use]
    pub fn name(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Ident)
    }

    /// The parameters.
    pub fn params(self) -> impl Iterator<Item = Param<'a>> + 'a {
        child::<ParamList<'a>>(self.0)
            .into_iter()
            .flat_map(ParamList::params)
    }

    /// The body: an expression after `=`, or a block.
    #[must_use]
    pub fn body(self) -> Option<FnBody<'a>> {
        child(self.0)
    }
}

impl<'a> ParamList<'a> {
    /// The parameters.
    pub fn params(self) -> impl Iterator<Item = Param<'a>> + 'a {
        children(self.0)
    }
}

impl<'a> Param<'a> {
    /// The parameter's name, before the `:`.
    #[must_use]
    pub fn name(self) -> Option<SyntaxToken<'a>> {
        token_before(self.0, SyntaxKind::Colon, SyntaxKind::Ident)
    }

    /// The type after `:`, such as `number`, if it's written.
    #[must_use]
    pub fn type_name(self) -> Option<SyntaxToken<'a>> {
        token_after(self.0, SyntaxKind::Colon, SyntaxKind::Ident)
    }
}

impl<'a> InputDecl<'a> {
    /// The input's name.
    #[must_use]
    pub fn name(self) -> Option<SyntaxToken<'a>> {
        token(self.0, SyntaxKind::Ident)
    }

    /// `= …`, the default.
    #[must_use]
    pub fn default(self) -> Option<InputDefault<'a>> {
        child(self.0)
    }

    /// The label, the text after the default and the limits.
    ///
    /// The default, the bounds, the step and the choices are nodes of their own, so the label is
    /// the input's only expression.
    #[must_use]
    pub fn label(self) -> Option<Text<'a>> {
        child(self.0)
    }

    /// `from …`, the lower bound.
    #[must_use]
    pub fn from(self) -> Option<InputFrom<'a>> {
        child(self.0)
    }

    /// `to …`, the upper bound.
    #[must_use]
    pub fn to(self) -> Option<InputTo<'a>> {
        child(self.0)
    }

    /// `step …`.
    #[must_use]
    pub fn step(self) -> Option<InputStep<'a>> {
        child(self.0)
    }

    /// `from […]`, the choices.
    #[must_use]
    pub fn choices(self) -> Option<InputChoices<'a>> {
        child(self.0)
    }
}

impl<'a> InputDefault<'a> {
    /// The value after `=`.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> InputFrom<'a> {
    /// The bound.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> InputTo<'a> {
    /// The bound.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> InputStep<'a> {
    /// The step.
    #[must_use]
    pub fn value(self) -> Option<Expr<'a>> {
        child(self.0)
    }
}

impl<'a> InputChoices<'a> {
    /// The choices, in order.
    pub fn values(self) -> impl Iterator<Item = Expr<'a>> + 'a {
        children(self.0)
    }
}

impl<'a> GroupDecl<'a> {
    /// The group's label.
    #[must_use]
    pub fn label(self) -> Option<Text<'a>> {
        child(self.0)
    }

    /// The inputs in the group.
    pub fn inputs(self) -> impl Iterator<Item = InputDecl<'a>> + 'a {
        children(self.0)
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{FnBody, Header, Item, Script};
    use crate::ast::{AstNode, Stmt};
    use crate::testing::{text, tree};
    use crate::tree::SyntaxTree;

    fn script(built: &SyntaxTree) -> Script<'_> {
        Script::cast(built.root()).expect("the root is a script")
    }

    // GRAMMAR.md §3: a script is the version line, the header, the `use` lines and the items.
    #[test]
    fn a_script_and_its_parts() {
        let source = "chartscript 1\nindicator \"RSI\" in pane\nuse \"lv\" 1.x as lv\n\
                      let x = 1\n";
        let shape = "(VersionLine chartscript 1 ;) \
                     (IndicatorHeader indicator (Text \" RSI \") (Placement in pane)) ; \
                     (UseDecl use (Text \" lv \") 1.x as lv) ; \
                     (LetDecl let x = (Literal 1)) ;";
        let built = tree(source, shape);
        let script = script(&built);
        let version_line = script.version_line().unwrap();
        assert_eq!(version_line.version().unwrap().text(), "1", "the version");
        let Some(Header::Indicator(header)) = script.header() else {
            panic!("an indicator's header");
        };
        assert_eq!(text(header.title()), Some("\"RSI\""), "the title");
        let placement = header.placement().unwrap();
        assert_eq!(placement.target().unwrap().text(), "pane", "in pane");
        let uses: Vec<_> = script.uses().collect();
        assert_eq!(uses.len(), 1, "one use");
        assert_eq!(text(uses[0].library()), Some("\"lv\""), "the library");
        assert_eq!(uses[0].versions().unwrap().text(), "1.x", "the versions");
        assert_eq!(uses[0].alias().unwrap().text(), "lv", "the alias");
        let items: Vec<_> = script.items().collect();
        assert_eq!(items.len(), 1, "the header and uses aren't items");
        assert!(
            matches!(items[0], Item::Stmt(Stmt::Let(_))),
            "a `let`: {:?}",
            items[0]
        );
    }

    // ADR 0015: a part a broken script lacks is `None`.
    #[test]
    fn a_broken_version_line_and_header() {
        let built = tree(
            "chartscript x\nindicator",
            "(VersionLine chartscript x ;) (IndicatorHeader indicator)",
        );
        let script = script(&built);
        assert!(
            script.version_line().unwrap().version().is_none(),
            "no version"
        );
        let Some(Header::Indicator(header)) = script.header() else {
            panic!("an indicator's header");
        };
        assert!(header.title().is_none(), "no title");
        assert!(header.placement().is_none(), "no placement");
        assert!(script.uses().next().is_none(), "no uses");
    }

    // GRAMMAR.md §3: `run_header` for a strategy, with options.
    #[test]
    fn a_strategy_header() {
        let built = tree(
            "strategy \"Cross\" on chart, capital: 1",
            "(StrategyHeader strategy (Text \" Cross \") (Placement on chart) , \
             (Arg capital : (Literal 1)))",
        );
        let Some(Header::Strategy(header)) = script(&built).header() else {
            panic!("a strategy's header");
        };
        assert_eq!(text(header.title()), Some("\"Cross\""), "the title");
        let placement = header.placement().unwrap();
        assert_eq!(placement.target().unwrap().text(), "chart", "on chart");
        let options: Vec<_> = header.options().collect();
        assert_eq!(options.len(), 1, "one option");
        assert_eq!(options[0].name().unwrap().text(), "capital", "its name");
    }

    // GRAMMAR.md §3: `library_script` and an exported function.
    #[test]
    fn a_library_header_and_an_exported_function() {
        let built = tree(
            "library \"lv\" version 1.0\nexport fn f() = 1",
            "(LibraryHeader library (Text \" lv \") version 1.0) ; \
             (FnDecl export fn f (ParamList '(' ')') = (Literal 1))",
        );
        let script = script(&built);
        let Some(Header::Library(header)) = script.header() else {
            panic!("a library's header");
        };
        assert_eq!(text(header.name()), Some("\"lv\""), "the name");
        assert_eq!(header.version().unwrap().text(), "1.0", "the version");
        let Some(Item::Fn(function)) = script.items().next() else {
            panic!("a function");
        };
        assert!(function.is_exported(), "exported");
        assert_eq!(function.params().count(), 0, "no parameters");
        assert!(
            matches!(function.body(), Some(FnBody::Expr(_))),
            "an expression body"
        );
    }

    // GRAMMAR.md §3: `fn_decl` with parameters and a block.
    #[test]
    fn a_function_with_parameters() {
        let built = tree(
            "fn f(a, b: number) { return a }",
            "(FnDecl fn f (ParamList '(' (Param a) , (Param b : number) ')') \
             (Block { (ReturnStmt return (NameExpr a)) }))",
        );
        let Some(Item::Fn(function)) = script(&built).items().next() else {
            panic!("a function");
        };
        assert!(!function.is_exported(), "not exported");
        assert_eq!(function.name().unwrap().text(), "f", "the name");
        let params: Vec<_> = function.params().collect();
        assert_eq!(params.len(), 2, "two parameters");
        assert_eq!(params[0].name().unwrap().text(), "a", "the first");
        assert!(params[0].type_name().is_none(), "untyped");
        assert_eq!(params[1].name().unwrap().text(), "b", "the second");
        assert_eq!(params[1].type_name().unwrap().text(), "number", "typed");
        let Some(FnBody::Block(block)) = function.body() else {
            panic!("a block body");
        };
        assert_eq!(block.statements().count(), 1, "one statement");
    }

    // ADR 0015: a parameter with no name has none, not its type.
    #[test]
    fn a_parameter_without_a_name() {
        let built = tree(
            "fn f(: number) = 1",
            "(FnDecl fn f (ParamList '(' (Param : number) ')') = (Literal 1))",
        );
        let Some(Item::Fn(function)) = script(&built).items().next() else {
            panic!("a function");
        };
        let param = function.params().next().unwrap();
        assert!(param.name().is_none(), "no name");
        assert_eq!(param.type_name().unwrap().text(), "number", "the type");
    }

    // GRAMMAR.md §4: `input_decl` with bounds and a step.
    #[test]
    fn an_input_with_bounds() {
        let built = tree(
            "input n = 14 from 1 to 99 step 2 \"N\"",
            "(InputDecl input n (InputDefault = (Literal 14)) (InputFrom from (Literal 1)) \
             (InputTo to (Literal 99)) (InputStep step (Literal 2)) (Text \" N \"))",
        );
        let Some(Item::Input(input)) = script(&built).items().next() else {
            panic!("an input");
        };
        assert_eq!(input.name().unwrap().text(), "n", "the name");
        assert_eq!(text(input.default()), Some("= 14"), "the default");
        assert_eq!(
            text(input.default().unwrap().value()),
            Some("14"),
            "its value"
        );
        assert_eq!(text(input.from().unwrap().value()), Some("1"), "from");
        assert_eq!(text(input.to().unwrap().value()), Some("99"), "to");
        assert_eq!(text(input.step().unwrap().value()), Some("2"), "step");
        assert!(input.choices().is_none(), "no choices");
        assert_eq!(text(input.label()), Some("\"N\""), "the label");
    }

    // GRAMMAR.md §4: `input_decl` with choices, and a label that's missing.
    #[test]
    fn an_input_with_choices_and_no_label() {
        let built = tree(
            "input s = 1 from [1, 2]",
            "(InputDecl input s (InputDefault = (Literal 1)) \
             (InputChoices from [ (Literal 1) , (Literal 2) ]))",
        );
        let Some(Item::Input(input)) = script(&built).items().next() else {
            panic!("an input");
        };
        let choices: Vec<_> = input.choices().unwrap().values().collect();
        assert_eq!(choices.len(), 2, "two choices");
        assert_eq!(choices[1].syntax().text(), "2", "the second");
        assert!(input.from().is_none(), "no bound");
        assert!(input.label().is_none(), "no label");
    }

    // GRAMMAR.md §4: the label is a text, not just any second expression.
    #[test]
    fn a_label_is_a_text() {
        let built = tree(
            "input s = 1 2",
            "(InputDecl input s (InputDefault = (Literal 1)) (Literal 2))",
        );
        let Some(Item::Input(input)) = script(&built).items().next() else {
            panic!("an input");
        };
        assert!(input.label().is_none(), "a number isn't a label");
    }

    // ADR 0015: with the default missing, the label is still the label, never the default.
    #[test]
    fn an_input_without_a_default() {
        let built = tree(
            "input x = from 1 \"L\"",
            "(InputDecl input x (InputDefault =) (InputFrom from (Literal 1)) (Text \" L \"))",
        );
        let Some(Item::Input(input)) = script(&built).items().next() else {
            panic!("an input");
        };
        assert!(input.default().unwrap().value().is_none(), "no default");
        assert_eq!(text(input.label()), Some("\"L\""), "the label");
    }

    // ADR 0015: a text default stays the default, and the label is missing.
    #[test]
    fn a_text_default_is_not_a_label() {
        let built = tree(
            "input t = \"a\"",
            "(InputDecl input t (InputDefault = (Text \" a \")))",
        );
        let Some(Item::Input(input)) = script(&built).items().next() else {
            panic!("an input");
        };
        assert_eq!(
            text(input.default().unwrap().value()),
            Some("\"a\""),
            "the default"
        );
        assert!(input.label().is_none(), "no label");
    }

    // GRAMMAR.md §4: `group_decl`.
    #[test]
    fn a_group_of_inputs() {
        let built = tree(
            "group \"G\" { input a = 1 \"A\" }",
            "(GroupDecl group (Text \" G \") \
             { (InputDecl input a (InputDefault = (Literal 1)) (Text \" A \")) })",
        );
        let Some(Item::Group(group)) = script(&built).items().next() else {
            panic!("a group");
        };
        assert_eq!(text(group.label()), Some("\"G\""), "the label");
        let inputs: Vec<_> = group.inputs().collect();
        assert_eq!(inputs.len(), 1, "one input");
        assert_eq!(inputs[0].name().unwrap().text(), "a", "its name");
    }
}
