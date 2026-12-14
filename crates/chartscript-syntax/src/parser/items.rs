//! A script's top level: the version line, the header, `use` and the top-level items
//! (GRAMMAR.md §3), and the declarations only the top level holds: `fn`, `input` and `group`
//! (GRAMMAR.md §3 and §4).

use super::expressions::{arg, bracketed, expr, list, text};
use super::recovery::{
    at_value, at_word, complete_if_any, end_statement, error_here, expect, expected, name,
    skip_bracket, take_to_statement_end,
};
use super::statements::{block, statement, statements};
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

/// Reads a whole script (GRAMMAR.md §3, `script`).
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

/// Reads the version line, `chartscript 1`, with its line end. The lexer has checked it and
/// reported what's wrong (ADR 0016), and reads code after the version as the next line's, so the
/// header can follow on the same line.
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
    if p.at(SyntaxKind::Newline)? {
        p.bump();
    }
    marker.complete(p, SyntaxKind::VersionLine);
    Ok(())
}

/// Reads the header, and says what kind of script it makes. A missing header is reported, and the
/// script is read as an indicator.
fn header(p: &mut Parser<'_>) -> Result<Kind, Stuck> {
    let (node, kind) = match p.nth(0)? {
        Some(SyntaxKind::IndicatorKw) => (SyntaxKind::IndicatorHeader, Kind::Run),
        Some(SyntaxKind::StrategyKw) => (SyntaxKind::StrategyHeader, Kind::Run),
        Some(SyntaxKind::LibraryKw) => (SyntaxKind::LibraryHeader, Kind::Library),
        _ => {
            error_here(p, SyntaxErrorKind::MissingHeader)?;
            return Ok(Kind::Run);
        }
    };
    let marker = p.start()?;
    p.bump();
    title(p)?;
    if node == SyntaxKind::LibraryHeader {
        if expect(p, SyntaxKind::VersionKw)? {
            version_token(p, SyntaxKind::Version, Expected::LibraryVersion)?;
        }
    } else {
        if matches!(p.nth(0)?, Some(SyntaxKind::OnKw | SyntaxKind::InKw)) {
            placement(p)?;
        }
        if node == SyntaxKind::StrategyHeader {
            while p.at(SyntaxKind::Comma)? {
                p.bump();
                strategy_option(p)?;
            }
        }
    }
    end_statement(p)?;
    marker.complete(p, node);
    Ok(kind)
}

/// Reads a name in quotes: a script's, a library's or a group's.
fn title(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if p.at(SyntaxKind::TextStart)? {
        text(p)?;
        Ok(())
    } else {
        expected(p, Expected::Title)
    }
}

/// Takes a version of `kind`, or the `Error` token the lexer made of a wrong one and reported.
fn version_token(p: &mut Parser<'_>, kind: SyntaxKind, what: Expected) -> Result<(), Stuck> {
    match p.nth(0)? {
        Some(found) if found == kind || found == SyntaxKind::Error => {
            p.bump();
            Ok(())
        }
        _ => expected(p, what),
    }
}

/// Reads `on chart` or `in pane` (GRAMMAR.md §3, `placement`).
fn placement(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    let word = if p.at(SyntaxKind::OnKw)? {
        "chart"
    } else {
        "pane"
    };
    p.bump();
    if at_word(p, word)? {
        p.bump();
    } else {
        expected(p, Expected::Token(word))?;
    }
    marker.complete(p, SyntaxKind::Placement);
    Ok(())
}

/// Reads one of a strategy's options, `name: value`. One without its name is reported and read
/// as a value.
fn strategy_option(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if p.nth(1)? != Some(SyntaxKind::Colon) {
        expected(p, Expected::Name)?;
    }
    arg(p)
}

/// Reads `use "name" 1.x as alias` (GRAMMAR.md §3, `use_decl`). One after the other items is
/// reported and read the same.
fn use_decl(p: &mut Parser<'_>, in_place: bool) -> Result<(), Stuck> {
    let marker = p.start()?;
    if !in_place {
        error_here(p, SyntaxErrorKind::MisplacedUse)?;
    }
    p.bump();
    title(p)?;
    version_token(p, SyntaxKind::VersionRange, Expected::VersionRange)?;
    if expect(p, SyntaxKind::AsKw)? {
        name(p, &[SyntaxKind::Newline])?;
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::UseDecl);
    Ok(())
}

/// Reads a top-level item of a script of this kind (GRAMMAR.md §3, `top_item`).
fn item(p: &mut Parser<'_>, kind: Kind) -> Result<(), Stuck> {
    let first = p.nth(0)?;
    match (kind, first) {
        (_, Some(SyntaxKind::FnKw | SyntaxKind::ExportKw)) => fn_decl(p, kind),
        (Kind::Run, Some(SyntaxKind::InputKw)) => input_decl(p),
        (Kind::Run, Some(SyntaxKind::GroupKw)) => group_decl(p),
        (Kind::Run, _) => statement(p),
        (Kind::Library, _) => {
            let marker = p.start()?;
            error_here(p, SyntaxErrorKind::NotAFunctionInLibrary)?;
            p.bump();
            take_to_statement_end(p)?;
            marker.complete(p, SyntaxKind::Error);
            Ok(())
        }
    }
}

/// Reads `fn name(params) = value` or `fn name(params) { … }`, with `export` before it
/// (GRAMMAR.md §3, `fn_decl`). `export` outside a library is reported and read the same.
fn fn_decl(p: &mut Parser<'_>, kind: Kind) -> Result<(), Stuck> {
    let marker = p.start()?;
    if p.at(SyntaxKind::ExportKw)? {
        if kind == Kind::Run {
            error_here(p, SyntaxErrorKind::ExportOutsideLibrary)?;
        }
        p.bump();
    }
    if expect(p, SyntaxKind::FnKw)? {
        name(p, &[SyntaxKind::OpenParen])?;
        if p.at(SyntaxKind::OpenParen)? {
            bracketed(p, SyntaxKind::ParamList, |inner| {
                inner.bump();
                list(inner, SyntaxKind::CloseParen, param)
            })?;
        } else {
            expected(p, Expected::Token("("))?;
        }
        match p.nth(0)? {
            Some(SyntaxKind::Equals) => {
                p.bump();
                expr(p)?;
            }
            Some(SyntaxKind::OpenBrace) => block(p)?,
            _ => expected(p, Expected::FnBody)?,
        }
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::FnDecl);
    Ok(())
}

/// Reads a parameter, `name` or `name: type` (GRAMMAR.md §3, `param`).
fn param(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    let from = p.position();
    if !p.at(SyntaxKind::Colon)? {
        name(
            p,
            &[SyntaxKind::Colon, SyntaxKind::Comma, SyntaxKind::CloseParen],
        )?;
    }
    if p.at(SyntaxKind::Colon)? {
        if p.position() == from {
            expected(p, Expected::Name)?;
        }
        p.bump();
        if p.at(SyntaxKind::Ident)? {
            p.bump();
        } else {
            expected(p, Expected::Type)?;
        }
    }
    complete_if_any(p, marker, from, SyntaxKind::Param);
    Ok(())
}

/// Reads `input name = default limits "Label"` (GRAMMAR.md §4, `input_decl`). The default is in
/// an `InputDefault` node, and each of `from`, `to` and `step` in a node of its own, so the views
/// find each part even when another is missing.
fn input_decl(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    name(p, &[SyntaxKind::Equals])?;
    input_default(p)?;
    if at_word(p, "from")? {
        if p.nth(1)? == Some(SyntaxKind::OpenBracket) {
            choices(p)?;
        } else {
            limit(p, SyntaxKind::InputFrom)?;
            if at_word(p, "to")? {
                limit(p, SyntaxKind::InputTo)?;
            } else {
                expected(p, Expected::Token("to"))?;
            }
        }
    }
    if at_word(p, "step")? {
        limit(p, SyntaxKind::InputStep)?;
    }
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
        if label_next || !at_value(p)? {
            return Ok(());
        }
    }
    let marker = p.start()?;
    if has_equals {
        p.bump();
    }
    expr(p)?;
    marker.complete(p, SyntaxKind::InputDefault);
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

/// Reads `from [a, b, …]`, an input's choices. The `[` is a level of nesting.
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

/// Reads `group "Label" { inputs }` (GRAMMAR.md §4, `group_decl`). Anything but an `input`
/// inside it is reported and skipped, in an `Error` node where the input would be.
fn group_decl(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    title(p)?;
    if p.at(SyntaxKind::OpenBrace)? {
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
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::GroupDecl);
    Ok(())
}

/// Reads one line of a group: an `input`, or an `Error` node for anything else.
fn group_item(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if p.at(SyntaxKind::InputKw)? {
        return input_decl(p);
    }
    let marker = p.start()?;
    error_here(p, SyntaxErrorKind::NotAnInputInGroup)?;
    p.bump();
    take_to_statement_end(p)?;
    marker.complete(p, SyntaxKind::Error);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::testing::{Case, check_parses, check_scripts};

    // GRAMMAR.md §4, `input_decl` and `input_limit`: the default ends at `from`, `step` or the
    // label, the lower bound at `to`, and `from [` starts the choices.
    #[test]
    fn inputs() {
        check_parses(INPUTS);
    }

    const INPUTS: &[Case<'static>] = &[
        (
            "input length = 14 from 2 to 200 step 1 \"Length\"",
            "(InputDecl input length (InputDefault = (Literal 14)) (InputFrom from (Literal 2)) (InputTo to (Literal 200)) (InputStep step (Literal 1)) (Text \" Length \"))",
            &[],
        ),
        (
            "input kind = \"EMA\" from [\"SMA\", \"EMA\",] \"Average\"",
            "(InputDecl input kind (InputDefault = (Text \" EMA \")) (InputChoices from [ (Text \" SMA \") , (Text \" EMA \") , ]) (Text \" Average \"))",
            &[],
        ),
        (
            "input band = up \"Band\"",
            "(InputDecl input band (InputDefault = (NameExpr up)) (Text \" Band \"))",
            &[],
        ),
        (
            "input s = 1 step 1 \"S\"",
            "(InputDecl input s (InputDefault = (Literal 1)) (InputStep step (Literal 1)) (Text \" S \"))",
            &[],
        ),
    ];

    // GRAMMAR.md §4, `input_decl` and `input_limit`: the default ends at `from`, `step` or the
    // label, the lower bound at `to`, and `from [` starts the choices.
    #[test]
    fn broken_inputs() {
        check_parses(BROKEN_INPUTS);
    }

    const BROKEN_INPUTS: &[Case<'static>] = &[
        (
            "input in = 1 \"L\"",
            "(InputDecl input in (InputDefault = (Literal 1)) (Text \" L \"))",
            &[(
                "in",
                "`in` is a keyword, so it can't be a name; pick another name",
            )],
        ),
        (
            "input = 1 \"L\"",
            "(InputDecl input (InputDefault = (Literal 1)) (Text \" L \"))",
            &[("=", "expected a name after `input`, found `=`")],
        ),
        (
            "input x \"L\"",
            "(InputDecl input x (Text \" L \"))",
            &[("\"", "expected `=` after `x`, found a text")],
        ),
        (
            "input x 5 \"L\"",
            "(InputDecl input x (InputDefault (Literal 5)) (Text \" L \"))",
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
            "input x = 1 from 2 \"L\"",
            "(InputDecl input x (InputDefault = (Literal 1)) (InputFrom from (Literal 2)) (Text \" L \"))",
            &[("\"", "expected `to` after `2`, found a text")],
        ),
        (
            "input x = 1 from [] \"L\"",
            "(InputDecl input x (InputDefault = (Literal 1)) (InputChoices from [ ]) (Text \" L \"))",
            &[("]", "expected a value after `[`, found `]`")],
        ),
        (
            "input x = 1 to 3 \"L\"",
            "(InputDecl input x (InputDefault = (Literal 1)) (Error to 3 \" L \"))",
            &[("to", "expected a label in quotes after `1`, found `to`")],
        ),
    ];

    // GRAMMAR.md §4, `group_decl`: a group holds inputs only.
    #[test]
    fn groups() {
        check_parses(GROUPS);
    }

    const GROUPS: &[Case<'static>] = &[
        (
            "group \"Levels\" {\n    input upper = 70 \"Overbought\"\n    input lower = 30 \"Oversold\"\n}",
            "(GroupDecl group (Text \" Levels \") { (InputDecl input upper (InputDefault = (Literal 70)) (Text \" Overbought \")) ; (InputDecl input lower (InputDefault = (Literal 30)) (Text \" Oversold \")) })",
            &[],
        ),
        (
            "group \"G\" { }",
            "(GroupDecl group (Text \" G \") { })",
            &[],
        ),
    ];

    // GRAMMAR.md §4, `group_decl`: a group holds inputs only.
    #[test]
    fn broken_groups() {
        check_parses(BROKEN_GROUPS);
    }

    const BROKEN_GROUPS: &[Case<'static>] = &[
        (
            "group \"G\" {\n    let x = 1\n    input y = 1 \"Y\"\n}",
            "(GroupDecl group (Text \" G \") { (Error let x = 1) ; (InputDecl input y (InputDefault = (Literal 1)) (Text \" Y \")) })",
            &[("let", "a `group` holds only inputs")],
        ),
        (
            "group \"G\" input x = 1 \"X\"",
            "(GroupDecl group (Text \" G \") (Error input x = 1 \" X \"))",
            &[("input", "expected `{` after `\"G\"`, found `input`")],
        ),
        (
            "group { input x = 1 \"X\" }",
            "(GroupDecl group { (InputDecl input x (InputDefault = (Literal 1)) (Text \" X \")) })",
            &[("{", "expected a name in quotes after `group`, found `{`")],
        ),
        (
            "group \"G\" {\n    group \"H\" { }\n}",
            "(GroupDecl group (Text \" G \") { (Error group \" H \" { }) })",
            &[("group", "a `group` holds only inputs")],
        ),
    ];

    // GRAMMAR.md §3, `fn_decl`, `params` and `param`: `export` only in a library.
    #[test]
    fn functions() {
        check_parses(FUNCTIONS);
    }

    const FUNCTIONS: &[Case<'static>] = &[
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
    ];

    // GRAMMAR.md §3, `fn_decl`, `params` and `param`: `export` only in a library.
    #[test]
    fn broken_functions() {
        check_parses(BROKEN_FUNCTIONS);
    }

    const BROKEN_FUNCTIONS: &[Case<'static>] = &[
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
    ];

    // GRAMMAR.md §3, `uses`: `use` comes right after the header.
    #[test]
    fn uses() {
        check_parses(USES);
    }

    const USES: &[Case<'static>] = &[(
        "use \"x\" 1.x as y\nuse \"z\" 1.2.3 as w",
        "(UseDecl use (Text \" x \") 1.x as y) ; (UseDecl use (Text \" z \") 1.2.3 as w)",
        &[],
    )];

    // GRAMMAR.md §3, `uses`: `use` comes right after the header.
    #[test]
    fn misplaced_uses() {
        check_parses(MISPLACED_USES);
    }

    const MISPLACED_USES: &[Case<'static>] = &[(
        "x = 1\nuse \"x\" 1.x as y",
        "(AssignStmt (NameExpr x) = (Literal 1)) ; (UseDecl use (Text \" x \") 1.x as y)",
        &[(
            "use",
            "a `use` goes right after the header, before the rest of the script",
        )],
    )];

    // GRAMMAR.md §3, `script`: the version line, the header, `use` and the items; blank lines and
    // comments may come before the version line.
    #[test]
    fn scripts() {
        check_scripts(SCRIPTS);
    }

    const SCRIPTS: &[Case<'static>] = &[
        (
            "chartscript 1\nindicator \"RSI\" in pane\nuse \"levels\" 1.x as lv\n\nlet r = rsi(close, 14)\nplot(r, \"RSI\")\n",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" RSI \") (Placement in pane)) ; (UseDecl use (Text \" levels \") 1.x as lv) ; (LetDecl let r = (PostfixExpr (NameExpr rsi) (CallSuffix ( (Arg (NameExpr close)) , (Arg (Literal 14)) )))) ; (ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr r)) , (Arg (Text \" RSI \")) )))) ;",
            &[],
        ),
        (
            "// top\n\nchartscript 1\nindicator \"x\"\n\n\nlet x = 1\n\n",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" x \")) ; (LetDecl let x = (Literal 1)) ;",
            &[],
        ),
    ];

    // GRAMMAR.md §3, `version_line`: the lexer reports what's wrong with it (LANGUAGE.md §2), and
    // code after the version reads as the next line.
    #[test]
    fn version_lines() {
        check_scripts(VERSION_LINES);
    }

    const VERSION_LINES: &[Case<'static>] = &[
        (
            "chartscript 1 indicator \"x\"\nlet x = 1",
            "(VersionLine chartscript 1) (IndicatorHeader indicator (Text \" x \")) ; (LetDecl let x = (Literal 1))",
            &[(
                "indicator \"x\"",
                "the version line holds only the version; start a new line after `chartscript 1`",
            )],
        ),
        (
            "chartscript 2.0\nindicator \"x\"",
            "(VersionLine chartscript 2.0 ;) (IndicatorHeader indicator (Text \" x \"))",
            &[(
                "2.0",
                "the ChartScript version is a whole number from 1; write `chartscript 2`",
            )],
        ),
        (
            "chartscript\nindicator \"x\"",
            "(VersionLine chartscript ;) (IndicatorHeader indicator (Text \" x \"))",
            &[(
                "",
                "the ChartScript version is a whole number from 1; write `chartscript 1`",
            )],
        ),
        (
            "indicator \"x\"\nlet x = 1",
            "(IndicatorHeader indicator (Text \" x \")) ; (LetDecl let x = (Literal 1))",
            &[(
                "indicator",
                "a script starts with the ChartScript version it's written for; add `chartscript 1` as its first line",
            )],
        ),
    ];

    // GRAMMAR.md §3, `run_header` and `placement`: a script needs a header after its version line.
    #[test]
    fn headers() {
        check_scripts(HEADERS);
    }

    const HEADERS: &[Case<'static>] = &[
        (
            "chartscript 1\nindicator \"x\" on chart",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" x \") (Placement on chart))",
            &[],
        ),
        (
            "chartscript 1\nstrategy \"s\" on chart, capital: 10_000, fees: 0.1%",
            "(VersionLine chartscript 1 ;) (StrategyHeader strategy (Text \" s \") (Placement on chart) , (Arg capital : (Literal 10_000)) , (Arg fees : (Literal 0.1%)))",
            &[],
        ),
        (
            "chartscript 1\nstrategy \"s\", capital: 1",
            "(VersionLine chartscript 1 ;) (StrategyHeader strategy (Text \" s \") , (Arg capital : (Literal 1)))",
            &[],
        ),
    ];

    // GRAMMAR.md §3, `run_header` and `placement`: a script needs a header after its version line.
    #[test]
    fn broken_headers() {
        check_scripts(BROKEN_HEADERS);
    }

    const BROKEN_HEADERS: &[Case<'static>] = &[
        (
            "chartscript 1\nstrategy \"s\", 10_000",
            "(VersionLine chartscript 1 ;) (StrategyHeader strategy (Text \" s \") , (Arg (Literal 10_000)))",
            &[("10_000", "expected a name after `,`, found `10_000`")],
        ),
        (
            "chartscript 1\nindicator \"s\" on pane",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" s \") (Placement on) (Error pane))",
            &[("pane", "expected `chart` after `on`, found `pane`")],
        ),
        (
            "chartscript 1\nindicator \"s\" in chart",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" s \") (Placement in) (Error chart))",
            &[("chart", "expected `pane` after `in`, found `chart`")],
        ),
        (
            "chartscript 1\nindicator \"s\" over chart",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" s \") (Error over chart))",
            &[(
                "over",
                "expected the end of the line after `\"s\"`, found `over`",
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
                "after the version line comes the header: `indicator \"…\"`, `strategy \"…\"` or `library \"…\" version 1.0`",
            )],
        ),
        (
            "chartscript 1",
            "(VersionLine chartscript 1)",
            &[(
                "",
                "after the version line comes the header: `indicator \"…\"`, `strategy \"…\"` or `library \"…\" version 1.0`",
            )],
        ),
    ];

    // GRAMMAR.md §3, `library_script`: a library holds only functions.
    #[test]
    fn libraries() {
        check_scripts(LIBRARIES);
    }

    const LIBRARIES: &[Case<'static>] = &[(
        "chartscript 1\nlibrary \"levels\" version 1.0\nexport fn mid(a: number, b: number) = (a + b) / 2\nfn half(a) = a / 2",
        "(VersionLine chartscript 1 ;) (LibraryHeader library (Text \" levels \") version 1.0) ; (FnDecl export fn mid (ParamList ( (Param a : number) , (Param b : number) )) = (BinaryExpr (ParenExpr ( (BinaryExpr (NameExpr a) + (NameExpr b)) )) / (Literal 2))) ; (FnDecl fn half (ParamList ( (Param a) )) = (BinaryExpr (NameExpr a) / (Literal 2)))",
        &[],
    )];

    // GRAMMAR.md §3, `library_script`: a library holds only functions.
    #[test]
    fn broken_libraries() {
        check_scripts(BROKEN_LIBRARIES);
    }

    const BROKEN_LIBRARIES: &[Case<'static>] = &[
        (
            "chartscript 1\nlibrary \"l\" version 1.0\nlet x = 1\ninput y = 1 \"Y\"",
            "(VersionLine chartscript 1 ;) (LibraryHeader library (Text \" l \") version 1.0) ; (Error let x = 1) ; (Error input y = 1 \" Y \")",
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
            "(VersionLine chartscript 1 ;) (LibraryHeader library (Text \" l \")) ; (FnDecl fn f (ParamList ( )) = (Literal 1))",
            &[(
                "\n",
                "expected `version` after `\"l\"`, found the end of the line",
            )],
        ),
        (
            "chartscript 1\nlibrary \"l\" version\nfn f() = 1",
            "(VersionLine chartscript 1 ;) (LibraryHeader library (Text \" l \") version) ; (FnDecl fn f (ParamList ( )) = (Literal 1))",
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
            "(VersionLine chartscript 1 ;) (LibraryHeader library (Text \" l \") version 1) ; (FnDecl fn f (ParamList ( )) = (Literal 1))",
            &[(
                "1",
                "a library's version is two or three whole numbers, such as `1.0` or `1.0.2`",
            )],
        ),
    ];

    // GRAMMAR.md §3, `use_decl`.
    #[test]
    fn use_declarations() {
        check_scripts(USE_DECLARATIONS);
    }

    const USE_DECLARATIONS: &[Case<'static>] = &[
        (
            "chartscript 1\nindicator \"x\"\nuse \"a\" as b",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" x \")) ; (UseDecl use (Text \" a \") as b)",
            &[("as", "expected a version range after `\"a\"`, found `as`")],
        ),
        (
            "chartscript 1\nindicator \"x\"\nuse \"a\" 1.x b",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" x \")) ; (UseDecl use (Text \" a \") 1.x (Error b))",
            &[("b", "expected `as` after `1.x`, found `b`")],
        ),
        (
            "chartscript 1\nindicator \"x\"\nuse \"a\" 1.x as",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" x \")) ; (UseDecl use (Text \" a \") 1.x as)",
            &[(
                "",
                "expected a name after `as`, found the end of the script",
            )],
        ),
        (
            "chartscript 1\nindicator \"x\"\nuse \"a\" 1.x as in",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" x \")) ; (UseDecl use (Text \" a \") 1.x as in)",
            &[(
                "in",
                "`in` is a keyword, so it can't be a name; pick another name",
            )],
        ),
        (
            "chartscript 1\nindicator \"x\"\nuse 1.x as b",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" x \")) ; (UseDecl use (Error 1 . x as b))",
            &[("1", "expected a name in quotes after `use`, found `1`")],
        ),
        (
            "chartscript 1\nindicator \"x\"\nuse \"a\" 1 as b",
            "(VersionLine chartscript 1 ;) (IndicatorHeader indicator (Text \" x \")) ; (UseDecl use (Text \" a \") 1 as b)",
            &[(
                "1",
                "a version range is written `1.x`, `1.2`, `1.2.x` or `1.2.3`",
            )],
        ),
    ];
}
