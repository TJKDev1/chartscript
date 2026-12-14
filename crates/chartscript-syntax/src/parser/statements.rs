//! Statements and blocks (GRAMMAR.md §4, "Statements").
//!
//! The first token picks the statement: a keyword picks its rule, and anything that can start a
//! value is a `name_stmt`, an assignment or a call. A line that reads as no statement goes in an
//! `Error` node where the statement would be, and so does an `input`, `group` or `fn` inside a
//! block, with no declaration node under it (ADR 0015, "Limits").
//!
//! Every statement ends at a line end, the `}` of its block or the end of the script. Anything
//! before that is an error, and is skipped (GRAMMAR.md §7, "Recovery", rule 1).

use super::expressions::{expr, postfix};
use super::recovery::{
    at_value, at_word, eat, end_statement, error_here, expect, expected, name, read_since,
    skip_bracket, skip_to_statement_end, starts_value, take_to_statement_end,
};
use super::{Parser, Stuck};
use crate::errors::{Expected, Nesting, SyntaxError, SyntaxErrorKind};
use crate::token::SyntaxKind;

/// The assignment operators (GRAMMAR.md §4, `assign_op`).
const ASSIGN_OPS: [SyntaxKind; 5] = [
    SyntaxKind::Equals,
    SyntaxKind::PlusEquals,
    SyntaxKind::MinusEquals,
    SyntaxKind::StarEquals,
    SyntaxKind::SlashEquals,
];

/// Reads one statement, from its first token to its end. Always takes at least one token, if the
/// next is not the end of a statement.
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn statement(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let Some(first) = p.nth(0)? else {
        return Ok(());
    };
    if let Some((_, rule)) = STATEMENTS.iter().find(|(kind, _)| *kind == first) {
        return rule(p);
    }
    if let Some(error) = misplaced(first) {
        return error_statement(p, Some(error));
    }
    if first == SyntaxKind::Error {
        // The lexer has reported it.
        return error_statement(p, None);
    }
    // A value starts the statement, but not `-` or `not`, which only an operand starts.
    if !matches!(first, SyntaxKind::Minus | SyntaxKind::NotKw) && starts_value(first) {
        return name_stmt(p);
    }
    let marker = p.start()?;
    expected(p, Expected::Statement)?;
    p.bump();
    take_to_statement_end(p)?;
    marker.complete(p, SyntaxKind::Error);
    Ok(())
}

/// The rule each keyword that starts a statement picks (GRAMMAR.md §4).
type Rule = fn(&mut Parser<'_>) -> Result<(), Stuck>;

/// The keywords that start a statement, and their rules.
const STATEMENTS: [(SyntaxKind, Rule); 6] = [
    (SyntaxKind::LetKw, let_decl),
    (SyntaxKind::StateKw, state_decl),
    (SyntaxKind::IfKw, if_stmt),
    (SyntaxKind::WhenKw, when_stmt),
    (SyntaxKind::ForKw, for_stmt),
    (SyntaxKind::ReturnKw, return_stmt),
];

/// The error for a statement that starts with `first`, if it's something that can't go where a
/// statement goes: a declaration of the top level or a header.
fn misplaced(first: SyntaxKind) -> Option<SyntaxErrorKind> {
    if matches!(
        first,
        SyntaxKind::InputKw | SyntaxKind::GroupKw | SyntaxKind::FnKw | SyntaxKind::ExportKw
    ) {
        Some(SyntaxErrorKind::TopLevelOnly { keyword: first })
    } else if first == SyntaxKind::UseKw {
        Some(SyntaxErrorKind::MisplacedUse)
    } else if matches!(
        first,
        SyntaxKind::IndicatorKw | SyntaxKind::StrategyKw | SyntaxKind::LibraryKw
    ) {
        Some(SyntaxErrorKind::ExtraHeader)
    } else {
        None
    }
}

/// Reads a line that is no statement into an `Error` node where the statement would be, with
/// `error` if it's the parser's to report.
fn error_statement(p: &mut Parser<'_>, error: Option<SyntaxErrorKind>) -> Result<(), Stuck> {
    let marker = p.start()?;
    if let Some(kind) = error {
        error_here(p, kind)?;
    }
    p.bump();
    take_to_statement_end(p)?;
    marker.complete(p, SyntaxKind::Error);
    Ok(())
}

/// Reads `let name = value`.
fn let_decl(p: &mut Parser<'_>) -> Result<(), Stuck> {
    declaration(p, SyntaxKind::LetDecl)
}

/// Reads `state name = value`.
fn state_decl(p: &mut Parser<'_>) -> Result<(), Stuck> {
    declaration(p, SyntaxKind::StateDecl)
}

/// Reads `let name = value` or `state name = value`, as a `kind` node.
fn declaration(p: &mut Parser<'_>, kind: SyntaxKind) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    name(p, &[SyntaxKind::Equals])?;
    if expect(p, SyntaxKind::Equals)? || at_value(p)? {
        expr(p)?;
    }
    end_statement(p)?;
    marker.complete(p, kind);
    Ok(())
}

/// Reads a `name_stmt`: an assignment, whose left side must be a plain name, or a value that ends
/// in a call (GRAMMAR.md §4).
fn name_stmt(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let start = p.next_span()?.start;
    let Some((target, last_suffix)) = postfix(p)? else {
        // Its bracket nests too deep, which is reported; what's left of the line is skipped.
        let marker = p.start()?;
        skip_to_statement_end(p)?;
        marker.complete(p, SyntaxKind::Error);
        return Ok(());
    };
    let is_name = target.kind() == SyntaxKind::NameExpr;
    let marker = target.precede(p)?;
    let operator = p.nth(0)?;
    let kind = match operator {
        Some(op) if ASSIGN_OPS.contains(&op) => {
            if !is_name {
                let span = read_since(p, start);
                p.error(SyntaxError {
                    span,
                    kind: SyntaxErrorKind::AssignToNonName { operator: op },
                });
            }
            p.bump();
            expr(p)?;
            SyntaxKind::AssignStmt
        }
        _ => {
            if last_suffix != Some(SyntaxKind::CallSuffix) {
                let span = read_since(p, start);
                p.error(SyntaxError {
                    span,
                    kind: SyntaxErrorKind::ValueAsStatement,
                });
            }
            SyntaxKind::ExprStmt
        }
    };
    end_statement(p)?;
    marker.complete(p, kind);
    Ok(())
}

/// Reads an `if` statement with all its `else if` and `else` branches, as one level of nesting
/// (GRAMMAR.md §7). Past the limit the statement is skipped, in an `Error` node.
fn if_stmt(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let at = p.next_span()?;
    let marker = p.start()?;
    if p.nested(at, Nesting::Block, if_branches)?.is_none() {
        skip_to_statement_end(p)?;
        marker.complete(p, SyntaxKind::Error);
        return Ok(());
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::IfStmt);
    Ok(())
}

/// Reads the branches of an `if` statement, from its `if`.
fn if_branches(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let first = p.start()?;
    p.bump();
    expr(p)?;
    block_after(p)?;
    first.complete(p, SyntaxKind::IfBranch);
    while p.at(SyntaxKind::ElseKw)? {
        let branch = p.start()?;
        p.bump();
        if eat(p, SyntaxKind::IfKw)? {
            expr(p)?;
            block_after(p)?;
            branch.complete(p, SyntaxKind::IfBranch);
        } else {
            block_after(p)?;
            branch.complete(p, SyntaxKind::ElseBranch);
            break;
        }
    }
    Ok(())
}

/// Reads `when condition on timing { … }`.
fn when_stmt(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    expr(p)?;
    if p.at(SyntaxKind::OnKw)? {
        timing(p)?;
    }
    block_after(p)?;
    end_statement(p)?;
    marker.complete(p, SyntaxKind::WhenStmt);
    Ok(())
}

/// Reads `on tick`, `on close`, `on every bar` or `on every tick` (GRAMMAR.md §4, `when_timing`).
fn timing(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    if at_word(p, "tick")? || at_word(p, "close")? {
        p.bump();
    } else if at_word(p, "every")? {
        p.bump();
        if at_word(p, "bar")? || at_word(p, "tick")? {
            p.bump();
        } else {
            expected(p, Expected::Token("bar` or `tick"))?;
            eat(p, SyntaxKind::Ident)?;
        }
    } else {
        // A word that isn't a timing is read as the one meant, so the block after it reads.
        expected(p, Expected::Timing)?;
        eat(p, SyntaxKind::Ident)?;
    }
    marker.complete(p, SyntaxKind::WhenTiming);
    Ok(())
}

/// Reads `for name in list { … }` or `for name in start..end { … }`. The parser reads an
/// expression, then looks for `..` or `..=` (GRAMMAR.md §4).
fn for_stmt(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    name(p, &[SyntaxKind::InKw])?;
    if expect(p, SyntaxKind::InKw)? || at_value(p)? {
        let ranged = matches!(
            p.nth(0)?,
            Some(SyntaxKind::DotDot | SyntaxKind::DotDotEquals)
        );
        if ranged {
            expected(p, Expected::Value)?;
        } else {
            expr(p)?;
        }
        if matches!(
            p.nth(0)?,
            Some(SyntaxKind::DotDot | SyntaxKind::DotDotEquals)
        ) {
            p.bump();
            expr(p)?;
        }
    }
    block_after(p)?;
    end_statement(p)?;
    marker.complete(p, SyntaxKind::ForStmt);
    Ok(())
}

/// Reads `return value`.
fn return_stmt(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    expr(p)?;
    end_statement(p)?;
    marker.complete(p, SyntaxKind::ReturnStmt);
    Ok(())
}

/// Reads the block a statement needs next, or reports that it's missing.
pub(super) fn block_after(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if p.at(SyntaxKind::OpenBrace)? {
        block(p)
    } else {
        expected(p, Expected::Token("{"))
    }
}

/// Reads a block, `{` statements `}`, in a level of nesting. Past the limit the block is skipped
/// whole, in an `Error` node.
pub(super) fn block(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let at = p.next_span()?;
    let marker = p.start()?;
    let read = p.nested(at, Nesting::Block, |inner| {
        inner.bump();
        statements(inner, statement)
    })?;
    if read.is_some() {
        marker.complete(p, SyntaxKind::Block);
    } else {
        marker.abandon(p);
        skip_bracket(p)?;
    }
    Ok(())
}

/// Reads the statements of a block or a group with `item`, one per line, up to and including the
/// `}` that closes it.
pub(super) fn statements(
    p: &mut Parser<'_>,
    mut item: impl FnMut(&mut Parser<'_>) -> Result<(), Stuck>,
) -> Result<(), Stuck> {
    loop {
        match p.nth(0)? {
            None => return Ok(()),
            Some(SyntaxKind::CloseBrace) => {
                p.bump();
                return Ok(());
            }
            Some(SyntaxKind::Newline) => p.bump(),
            Some(_) => item(p)?,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::{Case, check_parses};

    // GRAMMAR.md §4, `let_decl` and `state_decl`; a keyword can't be the name (GRAMMAR.md §2).
    #[test]
    fn let_and_state() {
        check_parses(LET_AND_STATE);
    }

    const LET_AND_STATE: &[Case<'static>] = &[
        (
            "let fast = ema(close, 12)",
            "(LetDecl let fast = (PostfixExpr (NameExpr ema) (CallSuffix ( (Arg (NameExpr close)) , (Arg (Literal 12)) ))))",
            &[],
        ),
        (
            "state count = 0",
            "(StateDecl state count = (Literal 0))",
            &[],
        ),
    ];

    // GRAMMAR.md §4, `let_decl` and `state_decl`; a keyword can't be the name (GRAMMAR.md §2).
    #[test]
    fn broken_let_and_state() {
        check_parses(BROKEN_LET_AND_STATE);
    }

    const BROKEN_LET_AND_STATE: &[Case<'static>] = &[
        (
            "let in = 3",
            "(LetDecl let in = (Literal 3))",
            &[(
                "in",
                "`in` is a keyword, so it can't be a name; pick another name",
            )],
        ),
        (
            "state = 0",
            "(StateDecl state = (Literal 0))",
            &[("=", "expected a name after `state`, found `=`")],
        ),
        (
            "let x 3",
            "(LetDecl let x (Literal 3))",
            &[("3", "expected `=` after `x`, found `3`")],
        ),
        (
            "let x == 3",
            "(LetDecl let x (Error == 3))",
            &[("==", "expected `=` after `x`, found `==`")],
        ),
        (
            "let x =",
            "(LetDecl let x =)",
            &[(
                "",
                "expected a value after `=`, found the end of the script",
            )],
        ),
        (
            "let x = 1 2",
            "(LetDecl let x = (Literal 1) (Error 2))",
            &[("2", "expected the end of the line after `1`, found `2`")],
        ),
    ];

    // GRAMMAR.md §4, `name_stmt`: with an assignment operator, the left side is a plain name.
    #[test]
    fn assignments() {
        check_parses(ASSIGNMENTS);
    }

    const ASSIGNMENTS: &[Case<'static>] = &[
        (
            "peak = high",
            "(AssignStmt (NameExpr peak) = (NameExpr high))",
            &[],
        ),
        (
            "total += x",
            "(AssignStmt (NameExpr total) += (NameExpr x))",
            &[],
        ),
        (
            "total -= x",
            "(AssignStmt (NameExpr total) -= (NameExpr x))",
            &[],
        ),
        (
            "total *= x",
            "(AssignStmt (NameExpr total) *= (NameExpr x))",
            &[],
        ),
        (
            "total /= x",
            "(AssignStmt (NameExpr total) /= (NameExpr x))",
            &[],
        ),
    ];

    // GRAMMAR.md §4, `name_stmt`: with an assignment operator, the left side is a plain name.
    #[test]
    fn broken_assignments() {
        check_parses(BROKEN_ASSIGNMENTS);
    }

    const BROKEN_ASSIGNMENTS: &[Case<'static>] = &[
        (
            "x[1] = 2",
            "(AssignStmt (PostfixExpr (NameExpr x) (IndexSuffix [ (Literal 1) ])) = (Literal 2))",
            &[(
                "x[1]",
                "only a name can be assigned with `=`, as in `peak = high`",
            )],
        ),
        (
            "a.b += 1",
            "(AssignStmt (PostfixExpr (NameExpr a) (FieldSuffix . b)) += (Literal 1))",
            &[(
                "a.b",
                "only a name can be assigned with `+=`, as in `peak = high`",
            )],
        ),
        (
            "f() = 1",
            "(AssignStmt (PostfixExpr (NameExpr f) (CallSuffix ( ))) = (Literal 1))",
            &[(
                "f()",
                "only a name can be assigned with `=`, as in `peak = high`",
            )],
        ),
        (
            "x == 1",
            "(ExprStmt (NameExpr x) (Error == 1))",
            &[(
                "x",
                "a value on its own does nothing; assign it with `=`, or pass it to a function such as `plot`",
            )],
        ),
    ];

    // GRAMMAR.md §4, `name_stmt`: without an assignment operator, the statement ends in a call.
    #[test]
    fn calls() {
        check_parses(CALLS);
    }

    const CALLS: &[Case<'static>] = &[
        (
            "plot(r, \"RSI\")",
            "(ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr r)) , (Arg (Text \" RSI \")) ))))",
            &[],
        ),
        (
            "pivots.push(high)",
            "(ExprStmt (PostfixExpr (NameExpr pivots) (FieldSuffix . push) (CallSuffix ( (Arg (NameExpr high)) ))))",
            &[],
        ),
    ];

    // GRAMMAR.md §4, `name_stmt`: without an assignment operator, the statement ends in a call.
    #[test]
    fn broken_calls() {
        check_parses(BROKEN_CALLS);
    }

    const BROKEN_CALLS: &[Case<'static>] = &[
        (
            "x",
            "(ExprStmt (NameExpr x))",
            &[(
                "x",
                "a value on its own does nothing; assign it with `=`, or pass it to a function such as `plot`",
            )],
        ),
        (
            "x + 1",
            "(ExprStmt (NameExpr x) (Error + 1))",
            &[(
                "x",
                "a value on its own does nothing; assign it with `=`, or pass it to a function such as `plot`",
            )],
        ),
        (
            "f()[1]",
            "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( )) (IndexSuffix [ (Literal 1) ])))",
            &[(
                "f()[1]",
                "a value on its own does nothing; assign it with `=`, or pass it to a function such as `plot`",
            )],
        ),
        (
            "f() == 1",
            "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( ))) (Error == 1))",
            &[("==", "expected the end of the line after `)`, found `==`")],
        ),
        (
            "(f())",
            "(ExprStmt (ParenExpr ( (PostfixExpr (NameExpr f) (CallSuffix ( ))) )))",
            &[(
                "(f())",
                "a value on its own does nothing; assign it with `=`, or pass it to a function such as `plot`",
            )],
        ),
    ];

    // GRAMMAR.md §4, `if_stmt`: branches in one node; the condition ends at `{`, and `else` may
    // start the line after a `}` (GRAMMAR.md §2, rule 4).
    #[test]
    fn if_statements() {
        check_parses(IF_STATEMENTS);
    }

    const IF_STATEMENTS: &[Case<'static>] = &[
        (
            "if a {\n    x = 1\n}",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (AssignStmt (NameExpr x) = (Literal 1)) })))",
            &[],
        ),
        (
            "if a { } else if b { } else { }",
            "(IfStmt (IfBranch if (NameExpr a) (Block { })) (IfBranch else if (NameExpr b) (Block { })) (ElseBranch else (Block { })))",
            &[],
        ),
        (
            "if a {\n}\nelse {\n}",
            "(IfStmt (IfBranch if (NameExpr a) (Block { })) (ElseBranch else (Block { })))",
            &[],
        ),
    ];

    // GRAMMAR.md §4, `if_stmt`: branches in one node; the condition ends at `{`, and `else` may
    // start the line after a `}` (GRAMMAR.md §2, rule 4).
    #[test]
    fn broken_if_statements() {
        check_parses(BROKEN_IF_STATEMENTS);
    }

    const BROKEN_IF_STATEMENTS: &[Case<'static>] = &[
        (
            "if a = b { }",
            "(IfStmt (IfBranch if (BinaryExpr (NameExpr a) = (NameExpr b)) (Block { })))",
            &[("=", "`=` assigns a value; write `==` to compare")],
        ),
        (
            "if { }",
            "(IfStmt (IfBranch if (Block { })))",
            &[("{", "expected a value after `if`, found `{`")],
        ),
        (
            "if a",
            "(IfStmt (IfBranch if (NameExpr a)))",
            &[("", "expected `{` after `a`, found the end of the script")],
        ),
        (
            "if a then b",
            "(IfStmt (IfBranch if (NameExpr a)) (Error then b))",
            &[("then", "expected `{` after `a`, found `then`")],
        ),
        (
            "if a { } x",
            "(IfStmt (IfBranch if (NameExpr a) (Block { })) (Error x))",
            &[("x", "expected the end of the line after `}`, found `x`")],
        ),
        (
            "if a { } else",
            "(IfStmt (IfBranch if (NameExpr a) (Block { })) (ElseBranch else))",
            &[("", "expected `{` after `else`, found the end of the script")],
        ),
        (
            "if a { } else if { }",
            "(IfStmt (IfBranch if (NameExpr a) (Block { })) (IfBranch else if (Block { })))",
            &[("{", "expected a value after `if`, found `{`")],
        ),
    ];

    // GRAMMAR.md §4, `when_stmt` and `when_timing`.
    #[test]
    fn when_statements() {
        check_parses(WHEN_STATEMENTS);
    }

    const WHEN_STATEMENTS: &[Case<'static>] = &[
        (
            "when a { }",
            "(WhenStmt when (NameExpr a) (Block { }))",
            &[],
        ),
        (
            "when a on tick { }",
            "(WhenStmt when (NameExpr a) (WhenTiming on tick) (Block { }))",
            &[],
        ),
        (
            "when a on close { }",
            "(WhenStmt when (NameExpr a) (WhenTiming on close) (Block { }))",
            &[],
        ),
        (
            "when a on every bar { }",
            "(WhenStmt when (NameExpr a) (WhenTiming on every bar) (Block { }))",
            &[],
        ),
        (
            "when a on every tick { }",
            "(WhenStmt when (NameExpr a) (WhenTiming on every tick) (Block { }))",
            &[],
        ),
    ];

    // GRAMMAR.md §4, `when_stmt` and `when_timing`.
    #[test]
    fn broken_when_statements() {
        check_parses(BROKEN_WHEN_STATEMENTS);
    }

    const BROKEN_WHEN_STATEMENTS: &[Case<'static>] = &[
        (
            "when a on bar { }",
            "(WhenStmt when (NameExpr a) (WhenTiming on bar) (Block { }))",
            &[(
                "bar",
                "expected `tick`, `close`, `every bar` or `every tick` after `on`, found `bar`",
            )],
        ),
        (
            "when a on every { }",
            "(WhenStmt when (NameExpr a) (WhenTiming on every) (Block { }))",
            &[("{", "expected `bar` or `tick` after `every`, found `{`")],
        ),
        (
            "when a on { }",
            "(WhenStmt when (NameExpr a) (WhenTiming on) (Block { }))",
            &[(
                "{",
                "expected `tick`, `close`, `every bar` or `every tick` after `on`, found `{`",
            )],
        ),
        (
            "when { }",
            "(WhenStmt when (Block { }))",
            &[("{", "expected a value after `when`, found `{`")],
        ),
    ];

    // GRAMMAR.md §4, `for_stmt`: an expression, then `..` or `..=` for a range.
    #[test]
    fn for_statements() {
        check_parses(FOR_STATEMENTS);
    }

    const FOR_STATEMENTS: &[Case<'static>] = &[
        (
            "for i in 0..length { }",
            "(ForStmt for i in (Literal 0) .. (NameExpr length) (Block { }))",
            &[],
        ),
        (
            "for i in 0..=n { }",
            "(ForStmt for i in (Literal 0) ..= (NameExpr n) (Block { }))",
            &[],
        ),
        (
            "for p in pivots { }",
            "(ForStmt for p in (NameExpr pivots) (Block { }))",
            &[],
        ),
    ];

    // GRAMMAR.md §4, `for_stmt`: an expression, then `..` or `..=` for a range.
    #[test]
    fn broken_for_statements() {
        check_parses(BROKEN_FOR_STATEMENTS);
    }

    const BROKEN_FOR_STATEMENTS: &[Case<'static>] = &[
        (
            "for in xs { }",
            "(ForStmt for in (NameExpr xs) (Block { }))",
            &[("in", "expected a name after `for`, found `in`")],
        ),
        (
            "for i xs { }",
            "(ForStmt for i (NameExpr xs) (Block { }))",
            &[("xs", "expected `in` after `i`, found `xs`")],
        ),
        (
            "for i in ..10 { }",
            "(ForStmt for i in .. (Literal 10) (Block { }))",
            &[("..", "expected a value after `in`, found `..`")],
        ),
        (
            "for i in 0.. { }",
            "(ForStmt for i in (Literal 0) .. (Block { }))",
            &[("{", "expected a value after `..`, found `{`")],
        ),
        (
            "for i in { }",
            "(ForStmt for i in (Block { }))",
            &[("{", "expected a value after `in`, found `{`")],
        ),
        (
            "for i in a",
            "(ForStmt for i in (NameExpr a))",
            &[("", "expected `{` after `a`, found the end of the script")],
        ),
    ];

    // GRAMMAR.md §4, `return_stmt`.
    #[test]
    fn return_statements() {
        check_parses(RETURN_STATEMENTS);
    }

    const RETURN_STATEMENTS: &[Case<'static>] =
        &[("return x", "(ReturnStmt return (NameExpr x))", &[])];

    // GRAMMAR.md §4, `return_stmt`.
    #[test]
    fn broken_return_statements() {
        check_parses(BROKEN_RETURN_STATEMENTS);
    }

    const BROKEN_RETURN_STATEMENTS: &[Case<'static>] = &[
        (
            "return",
            "(ReturnStmt return)",
            &[(
                "",
                "expected a value after `return`, found the end of the script",
            )],
        ),
        (
            "return 1 2",
            "(ReturnStmt return (Literal 1) (Error 2))",
            &[("2", "expected the end of the line after `1`, found `2`")],
        ),
    ];

    // GRAMMAR.md §4, `block`: a statement per line. An `input`, `group`, `fn`, `export` or `use` in a
    // block is an `Error` node with no declaration under it (ADR 0015, "Limits").
    #[test]
    fn blocks() {
        check_parses(BLOCKS);
    }

    const BLOCKS: &[Case<'static>] = &[(
        "if a {\n    let x = 1\n    x += 1\n    plot(x, \"X\")\n}",
        "(IfStmt (IfBranch if (NameExpr a) (Block { (LetDecl let x = (Literal 1)) ; (AssignStmt (NameExpr x) += (Literal 1)) ; (ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr x)) , (Arg (Text \" X \")) )))) })))",
        &[],
    )];

    // GRAMMAR.md §4, `block`: a statement per line. An `input`, `group`, `fn`, `export` or `use` in a
    // block is an `Error` node with no declaration under it (ADR 0015, "Limits").
    #[test]
    fn broken_blocks() {
        check_parses(BROKEN_BLOCKS);
    }

    const BROKEN_BLOCKS: &[Case<'static>] = &[
        (
            "if a { x = 1 y = 2 }",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (AssignStmt (NameExpr x) = (Literal 1) (Error y = 2)) })))",
            &[("y", "expected the end of the line after `1`, found `y`")],
        ),
        (
            "if a {\n    input x = 1 \"L\"\n    y = 2\n}",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (Error input x = 1 \" L \") ; (AssignStmt (NameExpr y) = (Literal 2)) })))",
            &[(
                "input",
                "`input` only goes at the top level of a script, outside every block",
            )],
        ),
        (
            "if a {\n    group \"G\" { input x = 1 \"X\" }\n}",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (Error group \" G \" { input x = 1 \" X \" }) })))",
            &[(
                "group",
                "`group` only goes at the top level of a script, outside every block",
            )],
        ),
        (
            "if a {\n    fn f() { x = 1 }\n}",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (Error fn f ( ) { x = 1 }) })))",
            &[(
                "fn",
                "`fn` only goes at the top level of a script, outside every block",
            )],
        ),
        (
            "if a {\n    export fn f() = 1\n}",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (Error export fn f ( ) = 1) })))",
            &[(
                "export",
                "`export` only goes at the top level of a script, outside every block",
            )],
        ),
        (
            "if a {\n    use \"x\" 1.x as y\n}",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (Error use \" x \" 1.x as y) })))",
            &[(
                "use",
                "a `use` goes right after the header, before the rest of the script",
            )],
        ),
        (
            "if a {\n    let = 1\n    let b = 2\n}",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (LetDecl let = (Literal 1)) ; (LetDecl let b = (Literal 2)) })))",
            &[("=", "expected a name after `let`, found `=`")],
        ),
    ];

    // GRAMMAR.md §4: the first token picks the statement, and a line that starts with an operator
    // is an error (GRAMMAR.md §2).
    #[test]
    fn what_starts_a_statement() {
        check_parses(WHAT_STARTS_A_STATEMENT);
    }

    const WHAT_STARTS_A_STATEMENT: &[Case<'static>] = &[
        (
            "- x",
            "(Error - x)",
            &[("-", "expected a statement, found `-`")],
        ),
        (
            "+ x",
            "(Error + x)",
            &[("+", "expected a statement, found `+`")],
        ),
        (
            "a\n    - b",
            "(ExprStmt (NameExpr a)) ; (Error - b)",
            &[
                (
                    "a",
                    "a value on its own does nothing; assign it with `=`, or pass it to a function such as `plot`",
                ),
                ("-", "expected a statement, found `-`"),
            ],
        ),
        (
            "* x",
            "(Error * x)",
            &[("*", "expected a statement, found `*`")],
        ),
        (
            "mod x",
            "(Error mod x)",
            &[("mod", "expected a statement, found `mod`")],
        ),
        (
            "== x",
            "(Error == x)",
            &[("==", "expected a statement, found `==`")],
        ),
        (
            "not x",
            "(Error not x)",
            &[("not", "expected a statement, found `not`")],
        ),
        (
            ", x",
            "(Error , x)",
            &[(",", "expected a statement, found `,`")],
        ),
        (
            "@ x",
            "(Error @ x)",
            &[("@", "`@` can only appear in text and comments")],
        ),
        (
            "1.5h + 1",
            "(Error 1.5h + 1)",
            &[("1.5h", "timeframes are whole numbers; write `90m`")],
        ),
        (
            "else { }",
            "",
            &[(
                "else",
                "expected the end of the line after `\"t\"`, found `else`",
            )],
        ),
        (
            "indicator \"again\"",
            "(Error indicator \" again \")",
            &[(
                "indicator",
                "a script has one header, right after the version line; remove this one",
            )],
        ),
        (
            "strategy \"s\"",
            "(Error strategy \" s \")",
            &[(
                "strategy",
                "a script has one header, right after the version line; remove this one",
            )],
        ),
        (
            "library \"l\" version 1.0",
            "(Error library \" l \" version 1.0)",
            &[(
                "library",
                "a script has one header, right after the version line; remove this one",
            )],
        ),
        (
            "then x",
            "",
            &[(
                "then",
                "expected the end of the line after `\"t\"`, found `then`",
            )],
        ),
    ];

    // GRAMMAR.md §7, "Recovery": a broken statement ends at its line end or the `}` of its block,
    // and the next statement reads as usual, with an error of its own.
    #[test]
    fn recovery() {
        check_parses(RECOVERY);
    }

    const RECOVERY: &[Case<'static>] = &[
        (
            "let a = = 1\nlet b = 2",
            "(LetDecl let a = (BinaryExpr = (Literal 1))) ; (LetDecl let b = (Literal 2))",
            &[("=", "expected a value after `=`, found `=`")],
        ),
        (
            "let a = f(1,, 2) + )\nlet b = 2",
            "(LetDecl let a = (BinaryExpr (PostfixExpr (NameExpr f) (CallSuffix ( (Arg (Literal 1)) , , (Arg (Literal 2)) ))) + (Error )))) ; (LetDecl let b = (Literal 2))",
            &[(",", "expected a value after `,`, found `,`")],
        ),
        (
            "plot(r, \"RSI\"\nlet b = 2",
            "(ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr r)) , (Arg (Text \" RSI \")) <)>))) ; (LetDecl let b = (Literal 2))",
            &[("(", "this `(` is never closed; add `)` after `\"RSI\"`")],
        ),
        (
            "if a {\n    x = (1 +\n}\ny = 2",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (AssignStmt (NameExpr x) = (ParenExpr ( (BinaryExpr (Literal 1) +) <)>)) }))) ; (AssignStmt (NameExpr y) = (Literal 2))",
            &[("(", "this `(` is never closed; add `)` after `+`")],
        ),
        (
            "if a {\n    x = 1 2\n    y = 3 4\n}",
            "(IfStmt (IfBranch if (NameExpr a) (Block { (AssignStmt (NameExpr x) = (Literal 1) (Error 2)) ; (AssignStmt (NameExpr y) = (Literal 3) (Error 4)) })))",
            &[
                ("2", "expected the end of the line after `1`, found `2`"),
                ("4", "expected the end of the line after `3`, found `4`"),
            ],
        ),
    ];
}
