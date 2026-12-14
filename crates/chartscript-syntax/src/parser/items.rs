//! A script's top level: the version line, the header, `use` and the top-level items
//! (GRAMMAR.md §3), and the declarations only the top level holds: `fn`, `input` and `group`
//! (GRAMMAR.md §3 and §4).

use super::expressions::{arg, bracketed, expr, list, text};
use super::recovery::{end_statement, error_here, expected, skip_bracket, take_line};
use super::statements::{
    block_after, brace_next, error_node, foreign_keyword, statement, statements, unbraced_lines,
};
use super::{Parser, Stuck};
use crate::errors::{Expected, Nesting, SyntaxErrorKind};
use crate::token::SyntaxKind;

/// What the header says the script is, which decides what its top level may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// An indicator or a strategy, or a script with no header, read as one.
    Run,
    /// A library, which holds only functions.
    Library,
}

/// Reads a whole `script`: the version line, the header, then the `use` lines and the other
/// items (GRAMMAR.md §3).
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn script(p: &mut Parser<'_>) -> Result<(), Stuck> {
    version_line(p)?;
    let kind = header(p)?;
    // `use` lines come right after the header, before any other item.
    let mut in_uses = true;
    loop {
        match p.nth(0)? {
            None => return Ok(()),
            Some(SyntaxKind::Newline) => p.bump(),
            Some(SyntaxKind::UseKw) => {
                use_decl(p, in_uses)?;
            }
            Some(_) => {
                in_uses = false;
                item(p, kind)?;
            }
        }
    }
}

/// Reads the `version_line`, `chartscript 1`, with its line end (GRAMMAR.md §3). The lexer has
/// checked it and reported what's wrong (ADR 0016), and reads code after the version as the next
/// line's, so the header can follow on the same line.
fn version_line(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if !p.at(SyntaxKind::ChartscriptKw)? {
        return Ok(());
    }
    let marker = p.start()?;
    p.bump();
    if matches!(
        p.nth(0)?,
        Some(SyntaxKind::LanguageVersion | SyntaxKind::Error)
    ) {
        p.bump();
    }
    p.eat(SyntaxKind::Newline)?;
    marker.complete(p, SyntaxKind::VersionLine);
    Ok(())
}

/// Reads the header, a `run_header` or the start of a `library_script` (GRAMMAR.md §3), and says
/// what kind of script it makes. A missing header is reported, and the script is read as an
/// indicator.
fn header(p: &mut Parser<'_>) -> Result<Kind, Stuck> {
    match p.nth(0)? {
        Some(SyntaxKind::IndicatorKw | SyntaxKind::StrategyKw) => {
            run_header(p)?;
            Ok(Kind::Run)
        }
        Some(SyntaxKind::LibraryKw) => {
            library_header(p)?;
            Ok(Kind::Library)
        }
        _ => {
            error_here(p, SyntaxErrorKind::MissingHeader)?;
            Ok(Kind::Run)
        }
    }
}

/// Reads a `run_header`: `indicator "Name"` or `strategy "Name"`, its `placement`, and a
/// strategy's options (GRAMMAR.md §3).
fn run_header(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    let node = if p.at(SyntaxKind::StrategyKw)? {
        SyntaxKind::StrategyHeader
    } else {
        SyntaxKind::IndicatorHeader
    };
    p.bump();
    title(p)?;
    if matches!(p.nth(0)?, Some(SyntaxKind::OnKw | SyntaxKind::InKw)) {
        placement(p)?;
    }
    if node == SyntaxKind::StrategyHeader {
        while p.eat(SyntaxKind::Comma)? {
            strategy_option(p)?;
        }
    }
    end_statement(p)?;
    marker.complete(p, node);
    Ok(())
}

/// Reads a library's header, `library "Name" version 1.0`, the start of a `library_script`
/// (GRAMMAR.md §3).
fn library_header(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    title(p)?;
    if p.expect(SyntaxKind::VersionKw)? {
        version_token(p, SyntaxKind::Version, Expected::LibraryVersion)?;
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::LibraryHeader);
    Ok(())
}

/// Reads a `TEXT` that names a script, a library or a group (GRAMMAR.md §3 and §4).
fn title(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if p.at(SyntaxKind::TextStart)? {
        text(p)?;
        Ok(())
    } else {
        expected(p, Expected::Title)
    }
}

/// Takes a `VERSION` or `VERSION_RANGE`, as `kind` says, or the `Error` token the lexer made of a
/// wrong one and reported (GRAMMAR.md §2, "Versions").
fn version_token(p: &mut Parser<'_>, kind: SyntaxKind, what: Expected) -> Result<(), Stuck> {
    match p.nth(0)? {
        Some(found) if found == kind || found == SyntaxKind::Error => {
            p.bump();
            Ok(())
        }
        _ => expected(p, what),
    }
}

/// Reads a `placement`: `on chart` or `in pane` (GRAMMAR.md §3).
fn placement(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    let word = if p.at(SyntaxKind::OnKw)? {
        "chart"
    } else {
        "pane"
    };
    p.bump();
    if p.at_word(word)? {
        p.bump();
    } else {
        expected(p, Expected::Token(word))?;
    }
    marker.complete(p, SyntaxKind::Placement);
    Ok(())
}

/// Reads one of a strategy's options, a `named_arg`: `name: value` (GRAMMAR.md §3). A value
/// without its name is reported and read as a value.
fn strategy_option(p: &mut Parser<'_>) -> Result<(), Stuck> {
    // A name followed by `=` is an argument's mistake, which `arg` reports.
    let named = matches!(p.nth(1)?, Some(SyntaxKind::Colon | SyntaxKind::Equals));
    if !named && p.at_value()? {
        error_here(p, SyntaxErrorKind::UnnamedStrategyOption)?;
    }
    arg(p)
}

/// Reads a `use_decl`: `use "name" 1.x as alias` (GRAMMAR.md §3). One after the other items is
/// reported and read the same.
fn use_decl(p: &mut Parser<'_>, in_place: bool) -> Result<(), Stuck> {
    let marker = p.start()?;
    if !in_place {
        error_here(p, SyntaxErrorKind::MisplacedUse)?;
    }
    p.bump();
    title(p)?;
    version_token(p, SyntaxKind::VersionRange, Expected::VersionRange)?;
    if p.expect(SyntaxKind::AsKw)? {
        p.name(&[SyntaxKind::Newline])?;
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::UseDecl);
    Ok(())
}

/// Reads a `top_item` of a script of this kind (GRAMMAR.md §3), or in a library, an `fn_decl`.
/// Anything else in a library is reported, and its line skipped in an `Error` node.
fn item(p: &mut Parser<'_>, kind: Kind) -> Result<(), Stuck> {
    let first = p.nth(0)?;
    if matches!(first, Some(SyntaxKind::FnKw | SyntaxKind::ExportKw))
        || foreign_keyword(p)? == Some("fn")
    {
        return fn_decl(p, kind);
    }
    match (kind, first) {
        (Kind::Run, Some(SyntaxKind::InputKw)) => input_decl(p),
        (Kind::Run, Some(SyntaxKind::GroupKw)) => group_decl(p),
        (Kind::Run, _) => statement(p),
        (Kind::Library, _) => {
            let marker = p.start()?;
            error_here(p, SyntaxErrorKind::NotAFunctionInLibrary)?;
            take_line(p)?;
            marker.complete(p, SyntaxKind::Error);
            Ok(())
        }
    }
}

/// Reads an `fn_decl`: `fn name(params) = value` or `fn name(params) { … }`, with `export`
/// before it (GRAMMAR.md §3). `export` outside a library is reported and read the same, and so
/// is another language's word for `fn`, as in `function f(a)`.
fn fn_decl(p: &mut Parser<'_>, kind: Kind) -> Result<(), Stuck> {
    let marker = p.start()?;
    if p.at(SyntaxKind::ExportKw)? {
        if kind == Kind::Run {
            error_here(p, SyntaxErrorKind::ExportOutsideLibrary)?;
        }
        p.bump();
    }
    let has_keyword = if foreign_keyword(p)? == Some("fn") {
        error_here(p, SyntaxErrorKind::WordForKeyword { keyword: "fn" })?;
        error_node(p)?;
        true
    } else {
        p.expect(SyntaxKind::FnKw)?
    };
    if has_keyword {
        p.name(&[SyntaxKind::OpenParen])?;
        if p.at(SyntaxKind::OpenParen)? {
            bracketed(p, SyntaxKind::ParamList, |inner| {
                inner.bump();
                list(inner, SyntaxKind::CloseParen, param)
            })?;
        } else {
            expected(p, Expected::Token("("))?;
        }
        if p.eat(SyntaxKind::Equals)? {
            expr(p)?;
        } else {
            block_after(p, Expected::FnBody)?;
        }
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::FnDecl);
    Ok(())
}

/// Reads a `param`: `name` or `name: type` (GRAMMAR.md §3).
fn param(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    let from = p.position();
    if !p.at(SyntaxKind::Colon)? {
        p.name(&[SyntaxKind::Colon, SyntaxKind::Comma, SyntaxKind::CloseParen])?;
    }
    if p.at(SyntaxKind::Colon)? {
        if p.position() == from {
            expected(p, Expected::Name)?;
        }
        p.bump();
        if !p.eat(SyntaxKind::Ident)? {
            expected(p, Expected::Type)?;
        }
    }
    marker.complete_if_any(p, from, SyntaxKind::Param);
    Ok(())
}

/// Reads an `input_decl`: `input name = default limits "Label"` (GRAMMAR.md §4). The default is
/// in an `InputDefault` node, and each of `from`, `to` and `step` in a node of its own, so the
/// views find each part even when another is missing.
fn input_decl(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    p.name(&[SyntaxKind::Equals])?;
    input_default(p)?;
    input_limit(p)?;
    if p.at(SyntaxKind::TextStart)? {
        text(p)?;
    } else {
        expected(p, Expected::Label)?;
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::InputDecl);
    Ok(())
}

/// Reads an input's `= default`. A missing `=` is reported, and a value after it read as the
/// default, unless it's a text, which is more likely the label.
fn input_default(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let has_equals = p.at(SyntaxKind::Equals)?;
    let label_next = p.at(SyntaxKind::TextStart)?;
    if !has_equals {
        expected(p, Expected::Token("="))?;
        if label_next || !p.at_value()? {
            return Ok(());
        }
    }
    let marker = p.start()?;
    p.eat(SyntaxKind::Equals)?;
    expr(p)?;
    marker.complete(p, SyntaxKind::InputDefault);
    Ok(())
}

/// Reads an `input_limit`, if one is written: `from a to b` with an optional `step`, `step`
/// alone, or `from [choices]` (GRAMMAR.md §4). Choices take no `step`.
fn input_limit(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if p.at_word("from")? {
        if p.nth(1)? == Some(SyntaxKind::OpenBracket) {
            return choices(p);
        }
        limit(p, SyntaxKind::InputFrom)?;
        if p.at_word("to")? {
            limit(p, SyntaxKind::InputTo)?;
        } else {
            expected(p, Expected::Token("to"))?;
        }
    }
    if p.at_word("step")? {
        limit(p, SyntaxKind::InputStep)?;
    }
    Ok(())
}

/// Reads `from value`, `to value` or `step value`, as a `kind` node.
fn limit(p: &mut Parser<'_>, kind: SyntaxKind) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    expr(p)?;
    marker.complete(p, kind);
    Ok(())
}

/// Reads an input's choices, `from [a, b, …]`. The `[` is a level of nesting.
fn choices(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    if p.at(SyntaxKind::OpenBracket)? {
        // The list's brackets are the choices' own, so the node is the `InputChoices`.
        let at = p.next_span()?;
        let read = p.nested(at, Nesting::Expression, |inner| {
            inner.bump();
            // At least one choice (GRAMMAR.md §4, `input_limit`).
            if inner.at(SyntaxKind::CloseBracket)? {
                expected(inner, Expected::Value)?;
            }
            list(inner, SyntaxKind::CloseBracket, |each| {
                expr(each).map(|_| ())
            })
        })?;
        if read.is_none() {
            skip_bracket(p)?;
        }
    }
    marker.complete(p, SyntaxKind::InputChoices);
    Ok(())
}

/// Reads a `group_decl`: `group "Label" { inputs }` (GRAMMAR.md §4). Anything but an `input`
/// inside it is reported and skipped, in an `Error` node where the input would be. A `{` on the
/// next line, or one missing, is read as a block's is (see [`block_after`]).
fn group_decl(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    title(p)?;
    if brace_next(p)? {
        let at = p.next_span()?;
        let read = p.nested(at, Nesting::Block, |inner| {
            inner.bump();
            statements(inner, group_item)
        })?;
        if read.is_none() {
            skip_bracket(p)?;
        }
    } else {
        expected(p, Expected::Token("{"))?;
        unbraced_lines(p, group_item)?;
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::GroupDecl);
    Ok(())
}

/// Reads one line of a group: an `input_decl`, or an `Error` node for anything else.
fn group_item(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if p.at(SyntaxKind::InputKw)? {
        return input_decl(p);
    }
    let marker = p.start()?;
    error_here(p, SyntaxErrorKind::NotAnInputInGroup)?;
    take_line(p)?;
    marker.complete(p, SyntaxKind::Error);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::testing::{check_parses, check_scripts};

    // GRAMMAR.md §4, `input_decl` and `input_limit`: the default ends at `from`, `step` or the
    // label, the lower bound at `to`, and `from [` starts the choices.
    #[test]
    fn inputs() {
        check_parses(&[
            (
                r#"input length = 14 from 2 to 200 step 1 "Length""#,
                r#"(InputDecl input length (InputDefault = (Literal 14)) (InputFrom from (Literal 2)) (InputTo to (Literal 200)) (InputStep step (Literal 1)) (Text " Length "))"#,
                &[],
            ),
            (
                r#"input kind = "EMA" from ["SMA", "EMA",] "Average""#,
                r#"(InputDecl input kind (InputDefault = (Text " EMA ")) (InputChoices from [ (Text " SMA ") , (Text " EMA ") , ]) (Text " Average "))"#,
                &[],
            ),
            (
                r#"input band = up "Band""#,
                r#"(InputDecl input band (InputDefault = (NameExpr up)) (Text " Band "))"#,
                &[],
            ),
            (
                r#"input s = 1 step 1 "S""#,
                r#"(InputDecl input s (InputDefault = (Literal 1)) (InputStep step (Literal 1)) (Text " S "))"#,
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, `input_decl` and `input_limit`, broken: a keyword as the name is reported and
    // read as the name; a missing name, `=`, `to` or label is reported and the rest read as
    // written, with a value after the name read as the default and a text as the label. Choices
    // take no `step`, and a word where the label goes is skipped to the end of the line.
    #[test]
    fn broken_inputs() {
        check_parses(&[
            (
                r#"input in = 1 "L""#,
                r#"(InputDecl input in (InputDefault = (Literal 1)) (Text " L "))"#,
                &[(
                    "in",
                    "`in` is a keyword, so it can't be a name; pick another name",
                )],
            ),
            (
                r#"input = 1 "L""#,
                r#"(InputDecl input (InputDefault = (Literal 1)) (Text " L "))"#,
                &[("=", "expected a name after `input`, found `=`")],
            ),
            (
                r#"input x "L""#,
                r#"(InputDecl input x (Text " L "))"#,
                &[(r#"""#, "expected `=` after `x`, found a text")],
            ),
            (
                r#"input x 5 "L""#,
                r#"(InputDecl input x (InputDefault (Literal 5)) (Text " L "))"#,
                &[("5", "expected `=` after `x`, found `5`")],
            ),
            (
                "input x = 1",
                "(InputDecl input x (InputDefault = (Literal 1)))",
                &[(
                    "",
                    "expected a label in quotes after `1`, found the end of the script",
                )],
            ),
            (
                "input x = 1 2",
                "(InputDecl input x (InputDefault = (Literal 1)) (Error 2))",
                &[("2", "expected a label in quotes after `1`, found `2`")],
            ),
            (
                r#"input x = 1 from 2 "L""#,
                r#"(InputDecl input x (InputDefault = (Literal 1)) (InputFrom from (Literal 2)) (Text " L "))"#,
                &[(r#"""#, "expected `to` after `2`, found a text")],
            ),
            (
                r#"input x = 1 from [] "L""#,
                r#"(InputDecl input x (InputDefault = (Literal 1)) (InputChoices from [ ]) (Text " L "))"#,
                &[("]", "expected a value after `[`, found `]`")],
            ),
            (
                r#"input x = 1 to 3 "L""#,
                r#"(InputDecl input x (InputDefault = (Literal 1)) (Error to 3 " L "))"#,
                &[("to", "expected a label in quotes after `1`, found `to`")],
            ),
            (
                r#"input x = "a" from ["a", "b"] step 1 "L""#,
                r#"(InputDecl input x (InputDefault = (Text " a ")) (InputChoices from [ (Text " a ") , (Text " b ") ]) (Error step 1 " L "))"#,
                &[("step", "expected a label in quotes after `]`, found `step`")],
            ),
        ]);
    }

    // GRAMMAR.md §4, `group_decl`: a group holds inputs only.
    #[test]
    fn groups() {
        check_parses(&[
            (
                "group \"Levels\" {\n    input upper = 70 \"Overbought\"\n    input lower = 30 \"Oversold\"\n}",
                r#"(GroupDecl group (Text " Levels ") { (InputDecl input upper (InputDefault = (Literal 70)) (Text " Overbought ")) ; (InputDecl input lower (InputDefault = (Literal 30)) (Text " Oversold ")) })"#,
                &[],
            ),
            (
                r#"group "G" { }"#,
                r#"(GroupDecl group (Text " G ") { })"#,
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, `group_decl`, broken: a line in a group that isn't an `input` is reported and
    // skipped, brackets and all, and the inputs after it read as usual. A missing name is
    // reported. A `{` on the next line is reported and read as if it ended the line before; with
    // no `{`, the inputs indented under the group are its own (GRAMMAR.md §7, "Recovery", rule 5).
    #[test]
    fn broken_groups() {
        check_parses(&[
            (
                "group \"G\" {\n    let x = 1\n    input y = 1 \"Y\"\n}",
                r#"(GroupDecl group (Text " G ") { (Error let x = 1) ; (InputDecl input y (InputDefault = (Literal 1)) (Text " Y ")) })"#,
                &[("let", "a `group` holds only inputs")],
            ),
            (
                r#"group "G" input x = 1 "X""#,
                r#"(GroupDecl group (Text " G ") (Error input x = 1 " X "))"#,
                &[("input", r#"expected `{` after `"G"`, found `input`"#)],
            ),
            (
                r#"group { input x = 1 "X" }"#,
                r#"(GroupDecl group { (InputDecl input x (InputDefault = (Literal 1)) (Text " X ")) })"#,
                &[("{", "expected a name in quotes after `group`, found `{`")],
            ),
            (
                "group \"G\" {\n    group \"H\" { }\n}",
                r#"(GroupDecl group (Text " G ") { (Error group " H " { }) })"#,
                &[("group", "a `group` holds only inputs")],
            ),
            (
                "group \"G\" {\n    {\n        input x = 1 \"X\"\n    }\n    input y = 1 \"Y\"\n}",
                r#"(GroupDecl group (Text " G ") { (Error { input x = 1 " X " }) ; (InputDecl input y (InputDefault = (Literal 1)) (Text " Y ")) })"#,
                &[("{", "a `group` holds only inputs")],
            ),
            (
                "group \"G\"\n{\n    input x = 1 \"X\"\n}",
                r#"(GroupDecl group (Text " G ") ; { (InputDecl input x (InputDefault = (Literal 1)) (Text " X ")) })"#,
                &[("{", "put `{` at the end of the line before")],
            ),
            (
                "group \"G\"\n    input x = 1 \"X\"\n}",
                r#"(GroupDecl group (Text " G ") ; (InputDecl input x (InputDefault = (Literal 1)) (Text " X ")) ; })"#,
                &[(
                    "\n",
                    r#"expected `{` after `"G"`, found the end of the line"#,
                )],
            ),
        ]);
    }

    // GRAMMAR.md §3, `fn_decl`, `params` and `param`: `export` only in a library.
    #[test]
    fn functions() {
        check_parses(&[
            (
                "fn mid(a, b) = (a + b) / 2",
                "(FnDecl fn mid (ParamList ( (Param a) , (Param b) )) = (BinaryExpr (ParenExpr ( (BinaryExpr (NameExpr a) + (NameExpr b)) )) / (Literal 2)))",
                &[],
            ),
            (
                "fn f(a: number, b,) {\n    return a\n}",
                "(FnDecl fn f (ParamList ( (Param a : number) , (Param b) , )) (Block { (ReturnStmt return (NameExpr a)) }))",
                &[],
            ),
            (
                "fn f() = 1",
                "(FnDecl fn f (ParamList ( )) = (Literal 1))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §3, `fn_decl`, `params` and `param`, broken: a keyword as a name is reported and
    // read as the name; a missing name, `(`, type or body is reported and the rest read as written;
    // a broken parameter is skipped to the next `,` or the `)`.
    #[test]
    fn broken_functions() {
        check_parses(&[
            (
                "fn (a) = 1",
                "(FnDecl fn (ParamList ( (Param a) )) = (Literal 1))",
                &[("(", "expected a name after `fn`, found `(`")],
            ),
            (
                "fn in() = 1",
                "(FnDecl fn in (ParamList ( )) = (Literal 1))",
                &[(
                    "in",
                    "`in` is a keyword, so it can't be a name; pick another name",
                )],
            ),
            (
                "fn f",
                "(FnDecl fn f)",
                &[("", "expected `(` after `f`, found the end of the script")],
            ),
            (
                "fn f() x",
                "(FnDecl fn f (ParamList ( )) (Error x))",
                &[("x", "expected `=` or `{` after `)`, found `x`")],
            ),
            (
                "fn f(a b) = 1",
                "(FnDecl fn f (ParamList ( (Param a) (Error b) )) = (Literal 1))",
                &[("b", "expected `,` or `)` after `a`, found `b`")],
            ),
            (
                "fn f(a: ) = 1",
                "(FnDecl fn f (ParamList ( (Param a :) )) = (Literal 1))",
                &[(")", "expected a type after `:`, found `)`")],
            ),
            (
                "fn f(: number) = 1",
                "(FnDecl fn f (ParamList ( (Param : number) )) = (Literal 1))",
                &[(":", "expected a name after `(`, found `:`")],
            ),
            (
                "fn f(in) = 1",
                "(FnDecl fn f (ParamList ( (Param in) )) = (Literal 1))",
                &[(
                    "in",
                    "`in` is a keyword, so it can't be a name; pick another name",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §3: `export` outside a library is reported, and the function after it read as
    // usual; with no `fn` after it, the rest of the line is skipped.
    #[test]
    fn export_outside_a_library() {
        check_parses(&[
            (
                "export fn f() = 1",
                "(FnDecl export fn f (ParamList ( )) = (Literal 1))",
                &[(
                    "export",
                    "only a library exports functions; remove `export`",
                )],
            ),
            (
                "export let x = 1",
                "(FnDecl export (Error let x = 1))",
                &[(
                    "export",
                    "only a library exports functions; remove `export`",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §7, "Recovery", rule 5: a function body's `{` on the next line is reported and
    // read as if it ended the line before; with no `{`, the lines indented under the function are
    // its body.
    #[test]
    fn misplaced_function_braces() {
        check_parses(&[
            (
                "fn f(a)\n{\n    let b = a * 2\n    return b\n}",
                "(FnDecl fn f (ParamList ( (Param a) )) ; (Block { (LetDecl let b = (BinaryExpr (NameExpr a) * (Literal 2))) ; (ReturnStmt return (NameExpr b)) }))",
                &[("{", "put `{` at the end of the line before")],
            ),
            (
                "fn f(a)\n    return a\n}",
                "(FnDecl fn f (ParamList ( (Param a) )) (Block ; (ReturnStmt return (NameExpr a)) ; }))",
                &[(
                    "\n",
                    "expected `=` or `{` after `)`, found the end of the line",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §3, `uses`: `use` comes right after the header.
    #[test]
    fn uses() {
        check_parses(&[(
            "use \"x\" 1.x as y\nuse \"z\" 1.2.3 as w",
            r#"(UseDecl use (Text " x ") 1.x as y) ; (UseDecl use (Text " z ") 1.2.3 as w)"#,
            &[],
        )]);
    }

    // GRAMMAR.md §3, `uses`: `use` comes right after the header.
    #[test]
    fn misplaced_uses() {
        check_parses(&[(
            "x = 1\nuse \"x\" 1.x as y",
            r#"(AssignStmt (NameExpr x) = (Literal 1)) ; (UseDecl use (Text " x ") 1.x as y)"#,
            &[(
                "use",
                "a `use` goes right after the header, before the rest of the script",
            )],
        )]);
    }

    // GRAMMAR.md §3, `script`: the version line, the header, `use` and the items; blank lines and
    // comments may come before the version line.
    #[test]
    fn scripts() {
        check_scripts(&[
            (
                "chartscript 1\nindicator \"RSI\" in pane\nuse \"levels\" 1.x as lv\n\nlet r = rsi(close, 14)\nplot(r, \"RSI\")\n",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " RSI ") (Placement in pane)) ; (UseDecl use (Text " levels ") 1.x as lv) ; (LetDecl let r = (PostfixExpr (NameExpr rsi) (CallSuffix ( (Arg (NameExpr close)) , (Arg (Literal 14)) )))) ; (ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr r)) , (Arg (Text " RSI ")) )))) ;"#,
                &[],
            ),
            (
                "// top\n\nchartscript 1\nindicator \"x\"\n\n\nlet x = 1\n\n",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " x ")) ; (LetDecl let x = (Literal 1)) ;"#,
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §3, `version_line`: the lexer reports what's wrong with it (LANGUAGE.md §2), and
    // code after the version reads as the next line.
    #[test]
    fn version_lines() {
        check_scripts(&[
            (
                "chartscript 1 indicator \"x\"\nlet x = 1",
                r#"(VersionLine chartscript 1) (IndicatorHeader indicator (Text " x ")) ; (LetDecl let x = (Literal 1))"#,
                &[(
                    r#"indicator "x""#,
                    "the version line holds only the version; start a new line after `chartscript 1`",
                )],
            ),
            (
                "chartscript 2.0\nindicator \"x\"",
                r#"(VersionLine chartscript 2.0 ;) (IndicatorHeader indicator (Text " x "))"#,
                &[(
                    "2.0",
                    "the ChartScript version is a whole number from 1; write `chartscript 2`",
                )],
            ),
            (
                "chartscript\nindicator \"x\"",
                r#"(VersionLine chartscript ;) (IndicatorHeader indicator (Text " x "))"#,
                &[(
                    "",
                    "the ChartScript version is a whole number from 1; write `chartscript 1`",
                )],
            ),
            (
                "indicator \"x\"\nlet x = 1",
                r#"(IndicatorHeader indicator (Text " x ")) ; (LetDecl let x = (Literal 1))"#,
                &[(
                    "indicator",
                    "a script starts with the ChartScript version it's written for; add `chartscript 1` as its first line",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §3, `run_header` and `placement`: a script needs a header after its version line.
    #[test]
    fn headers() {
        check_scripts(&[
            (
                "chartscript 1\nindicator \"x\" on chart",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " x ") (Placement on chart))"#,
                &[],
            ),
            (
                "chartscript 1\nstrategy \"s\" on chart, capital: 10_000, fees: 0.1%",
                r#"(VersionLine chartscript 1 ;) (StrategyHeader strategy (Text " s ") (Placement on chart) , (Arg capital : (Literal 10_000)) , (Arg fees : (Literal 0.1%)))"#,
                &[],
            ),
            (
                "chartscript 1\nstrategy \"s\", capital: 1",
                r#"(VersionLine chartscript 1 ;) (StrategyHeader strategy (Text " s ") , (Arg capital : (Literal 1)))"#,
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §3, `run_header` and `placement`, broken: a strategy's option without its name, a
    // wrong placement word or a missing name is reported and the rest read as written; a missing
    // header is reported once, and what follows read as an indicator's items.
    #[test]
    fn broken_headers() {
        check_scripts(&[
            (
                "chartscript 1\nstrategy \"s\", 10_000",
                r#"(VersionLine chartscript 1 ;) (StrategyHeader strategy (Text " s ") , (Arg (Literal 10_000)))"#,
                &[(
                    "10_000",
                    "a strategy's options are named, as in `capital: 10_000`",
                )],
            ),
            (
                "chartscript 1\nstrategy \"s\", capital = 1",
                r#"(VersionLine chartscript 1 ;) (StrategyHeader strategy (Text " s ") , (Arg capital = (Literal 1)))"#,
                &[(
                    "=",
                    r#"a named argument is written `name: value`, as in `title: "RSI"`"#,
                )],
            ),
            (
                "chartscript 1\nindicator \"s\" on pane",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " s ") (Placement on) (Error pane))"#,
                &[("pane", "expected `chart` after `on`, found `pane`")],
            ),
            (
                "chartscript 1\nindicator \"s\" in chart",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " s ") (Placement in) (Error chart))"#,
                &[("chart", "expected `pane` after `in`, found `chart`")],
            ),
            (
                "chartscript 1\nindicator \"s\" over chart",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " s ") (Error over chart))"#,
                &[(
                    "over",
                    r#"expected the end of the line after `"s"`, found `over`"#,
                )],
            ),
            (
                "chartscript 1\nindicator",
                "(VersionLine chartscript 1 ;) (IndicatorHeader indicator)",
                &[(
                    "",
                    "expected a name in quotes after `indicator`, found the end of the script",
                )],
            ),
            (
                "chartscript 1\nlet x = 1",
                "(VersionLine chartscript 1 ;) (LetDecl let x = (Literal 1))",
                &[(
                    "let",
                    r#"after the version line comes the header: `indicator "…"`, `strategy "…"` or `library "…" version 1.0`"#,
                )],
            ),
            (
                "chartscript 1",
                "(VersionLine chartscript 1)",
                &[(
                    "",
                    r#"after the version line comes the header: `indicator "…"`, `strategy "…"` or `library "…" version 1.0`"#,
                )],
            ),
        ]);
    }

    // GRAMMAR.md §3, `library_script`: a library holds only functions.
    #[test]
    fn libraries() {
        check_scripts(&[(
            "chartscript 1\nlibrary \"levels\" version 1.0\nexport fn mid(a: number, b: number) = (a + b) / 2\nfn half(a) = a / 2",
            r#"(VersionLine chartscript 1 ;) (LibraryHeader library (Text " levels ") version 1.0) ; (FnDecl export fn mid (ParamList ( (Param a : number) , (Param b : number) )) = (BinaryExpr (ParenExpr ( (BinaryExpr (NameExpr a) + (NameExpr b)) )) / (Literal 2))) ; (FnDecl fn half (ParamList ( (Param a) )) = (BinaryExpr (NameExpr a) / (Literal 2)))"#,
            &[],
        )]);
    }

    // GRAMMAR.md §7, "Messages": another language's word for `fn` before a name and `(` is
    // reported, and the function read as if `fn` were there, so its name is still declared.
    #[test]
    fn words_for_fn() {
        check_parses(&[(
            "function f(a) = a",
            "(FnDecl (Error function) f (ParamList ( (Param a) )) = (NameExpr a))",
            &[("function", "write `fn` instead of `function`")],
        )]);
        check_scripts(&[(
            "chartscript 1\nlibrary \"l\" version 1.0\nexport def f(a) = a",
            r#"(VersionLine chartscript 1 ;) (LibraryHeader library (Text " l ") version 1.0) ; (FnDecl export (Error def) f (ParamList ( (Param a) )) = (NameExpr a))"#,
            &[("def", "write `fn` instead of `def`")],
        )]);
    }

    // GRAMMAR.md §3, `library_script`, broken: a line that isn't a function is reported and skipped,
    // brackets and all, and a missing or wrong `version` reported, with the functions after read as
    // usual.
    #[test]
    fn broken_libraries() {
        check_scripts(&[
            (
                "chartscript 1\nlibrary \"l\" version 1.0\nlet x = 1\ninput y = 1 \"Y\"",
                r#"(VersionLine chartscript 1 ;) (LibraryHeader library (Text " l ") version 1.0) ; (Error let x = 1) ; (Error input y = 1 " Y ")"#,
                &[
                    (
                        "let",
                        "a library holds only functions, written `fn` or `export fn`",
                    ),
                    (
                        "input",
                        "a library holds only functions, written `fn` or `export fn`",
                    ),
                ],
            ),
            (
                "chartscript 1\nlibrary \"l\"\nfn f() = 1",
                r#"(VersionLine chartscript 1 ;) (LibraryHeader library (Text " l ")) ; (FnDecl fn f (ParamList ( )) = (Literal 1))"#,
                &[(
                    "\n",
                    r#"expected `version` after `"l"`, found the end of the line"#,
                )],
            ),
            (
                "chartscript 1\nlibrary \"l\" version\nfn f() = 1",
                r#"(VersionLine chartscript 1 ;) (LibraryHeader library (Text " l ") version) ; (FnDecl fn f (ParamList ( )) = (Literal 1))"#,
                &[(
                    "\n",
                    "expected the library's version after `version`, found the end of the line",
                )],
            ),
            (
                "chartscript 1\nlibrary version 1.0",
                "(VersionLine chartscript 1 ;) (LibraryHeader library version 1.0)",
                &[(
                    "version",
                    "expected a name in quotes after `library`, found `version`",
                )],
            ),
            (
                "chartscript 1\nlibrary \"l\" version 1\nfn f() = 1",
                r#"(VersionLine chartscript 1 ;) (LibraryHeader library (Text " l ") version 1) ; (FnDecl fn f (ParamList ( )) = (Literal 1))"#,
                &[(
                    "1",
                    "a library's version is two or three whole numbers, such as `1.0` or `1.0.2`",
                )],
            ),
            (
                "chartscript 1\nlibrary \"l\" version 1.0\n{\n    x = 1\n}\nfn f() = 1",
                r#"(VersionLine chartscript 1 ;) (LibraryHeader library (Text " l ") version 1.0) ; (Error { x = 1 }) ; (FnDecl fn f (ParamList ( )) = (Literal 1))"#,
                &[(
                    "{",
                    "a library holds only functions, written `fn` or `export fn`",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §3, `use_decl`, broken: a missing version range, `as` or name is reported and the
    // rest read as written; a keyword as the name is read as the name; a wrong version range is the
    // lexer's one error.
    #[test]
    fn broken_use_declarations() {
        check_scripts(&[
            (
                "chartscript 1\nindicator \"x\"\nuse \"a\" as b",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " x ")) ; (UseDecl use (Text " a ") as b)"#,
                &[("as", r#"expected a version range after `"a"`, found `as`"#)],
            ),
            (
                "chartscript 1\nindicator \"x\"\nuse \"a\" 1.x b",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " x ")) ; (UseDecl use (Text " a ") 1.x (Error b))"#,
                &[("b", "expected `as` after `1.x`, found `b`")],
            ),
            (
                "chartscript 1\nindicator \"x\"\nuse \"a\" 1.x as",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " x ")) ; (UseDecl use (Text " a ") 1.x as)"#,
                &[(
                    "",
                    "expected a name after `as`, found the end of the script",
                )],
            ),
            (
                "chartscript 1\nindicator \"x\"\nuse \"a\" 1.x as in",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " x ")) ; (UseDecl use (Text " a ") 1.x as in)"#,
                &[(
                    "in",
                    "`in` is a keyword, so it can't be a name; pick another name",
                )],
            ),
            (
                "chartscript 1\nindicator \"x\"\nuse 1.x as b",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " x ")) ; (UseDecl use (Error 1 . x as b))"#,
                &[("1", "expected a name in quotes after `use`, found `1`")],
            ),
            (
                "chartscript 1\nindicator \"x\"\nuse \"a\" 1 as b",
                r#"(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text " x ")) ; (UseDecl use (Text " a ") 1 as b)"#,
                &[(
                    "1",
                    "a version range is written `1.x`, `1.2`, `1.2.x` or `1.2.3`",
                )],
            ),
        ]);
    }
}
