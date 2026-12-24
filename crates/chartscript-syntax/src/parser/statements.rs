//! Statements and blocks (GRAMMAR.md §4, "Statements").
//!
//! The first token picks the statement: a keyword picks its rule, and anything that can start a
//! value is a `name_stmt`, an assignment or a call. A line that reads as no statement goes in an
//! `Error` node where the statement would be, and so does an `input`, `group` or `fn` inside a
//! block, with no declaration node under it (ADR 0015, "Limits").
//!
//! Every statement ends at a line end, the `}` of its block or the end of the script. Anything
//! before that is an error, and is skipped (GRAMMAR.md §7, "Recovery", rule 1).

use super::expressions::{Postfix, continues_value, expr, operators_after, postfix};
use super::recovery::{
    at_statement_end, end_statement, error_here, expected, skip_bracket, skip_to_statement_end,
    take_line,
};
use super::{Parser, Stuck, starts_value};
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

/// The binary operators and `-`, which can't start a statement: a line that starts with one was
/// usually meant to continue the line before (GRAMMAR.md §2). `and` and `or` aren't here, because
/// the lexer joins a line that starts with either to the line before (GRAMMAR.md §2, rule 4).
/// `..` and `..=` are, since a `for` loop's range can be broken before them.
const OPERATORS: [SyntaxKind; 15] = [
    SyntaxKind::Plus,
    SyntaxKind::Minus,
    SyntaxKind::Star,
    SyntaxKind::Slash,
    SyntaxKind::ModKw,
    SyntaxKind::QuestionQuestion,
    SyntaxKind::EqualsEquals,
    SyntaxKind::BangEquals,
    SyntaxKind::Less,
    SyntaxKind::LessEquals,
    SyntaxKind::Greater,
    SyntaxKind::GreaterEquals,
    SyntaxKind::IsKw,
    SyntaxKind::DotDot,
    SyntaxKind::DotDotEquals,
];

/// Reads a `statement`, from its first token to its end (GRAMMAR.md §4). Always takes at least
/// one token, if the next is not the end of a statement.
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn statement(p: &mut Parser<'_>) -> Result<(), Stuck> {
    match p.nth(0)? {
        None => Ok(()),
        Some(SyntaxKind::LetKw) => let_decl(p),
        Some(SyntaxKind::StateKw) => state_decl(p),
        Some(SyntaxKind::IfKw) => if_stmt(p),
        Some(SyntaxKind::WhenKw) => when_stmt(p),
        Some(SyntaxKind::ForKw) => for_stmt(p),
        Some(SyntaxKind::ReturnKw) => return_stmt(p),
        Some(
            keyword @ (SyntaxKind::InputKw
            | SyntaxKind::GroupKw
            | SyntaxKind::FnKw
            | SyntaxKind::ExportKw),
        ) => error_statement(p, Some(SyntaxErrorKind::TopLevelOnly { keyword })),
        Some(SyntaxKind::UseKw) => error_statement(p, Some(SyntaxErrorKind::MisplacedUse)),
        Some(SyntaxKind::IndicatorKw | SyntaxKind::StrategyKw | SyntaxKind::LibraryKw) => {
            error_statement(p, Some(SyntaxErrorKind::ExtraHeader))
        }
        Some(SyntaxKind::ElseKw) => error_statement(p, Some(SyntaxErrorKind::ElseWithoutIf)),
        Some(operator) if OPERATORS.contains(&operator) => {
            // The line before can't go on if it opens or closes a block.
            let continues = p
                .last()
                .is_none_or(|last| !matches!(p.source_at(last), "{" | "}"));
            let error = SyntaxErrorKind::LineStartsWithOperator {
                operator,
                continues,
            };
            error_statement(p, Some(error))
        }
        // The lexer has reported it.
        Some(SyntaxKind::Error) => error_statement(p, None),
        // `-` and `not` start a value, but only as an operand, never a statement.
        Some(first)
            if starts_value(first) && !matches!(first, SyntaxKind::Minus | SyntaxKind::NotKw) =>
        {
            name_stmt(p)
        }
        Some(first) => {
            let not_a_statement = SyntaxErrorKind::Expected {
                expected: Expected::Statement,
                after: None,
                found: Some(first),
            };
            error_statement(p, Some(not_a_statement))
        }
    }
}

/// Reads a line that is no statement into an `Error` node where the statement would be, with
/// `error` if it's the parser's to report.
fn error_statement(p: &mut Parser<'_>, error: Option<SyntaxErrorKind>) -> Result<(), Stuck> {
    let marker = p.start()?;
    if let Some(kind) = error {
        error_here(p, kind)?;
    }
    take_line(p)?;
    marker.complete(p, SyntaxKind::Error);
    Ok(())
}

/// Reads a `let_decl`: `let name = value` (GRAMMAR.md §4).
fn let_decl(p: &mut Parser<'_>) -> Result<(), Stuck> {
    declaration(p, SyntaxKind::LetDecl)
}

/// Reads a `state_decl`: `state name = value` (GRAMMAR.md §4).
fn state_decl(p: &mut Parser<'_>) -> Result<(), Stuck> {
    declaration(p, SyntaxKind::StateDecl)
}

/// Reads a `let_decl` or a `state_decl`, as a `kind` node. Its keyword may be a word another
/// language uses for it, which is reported and kept in an `Error` node.
fn declaration(p: &mut Parser<'_>, kind: SyntaxKind) -> Result<(), Stuck> {
    let marker = p.start()?;
    if let Some(keyword) = foreign_keyword(p)? {
        error_here(p, SyntaxErrorKind::WordForKeyword { keyword })?;
        error_node(p)?;
    } else {
        p.bump();
    }
    p.name(&[SyntaxKind::Equals])?;
    if p.expect(SyntaxKind::Equals)? || p.at_value()? {
        expr(p)?;
    }
    end_statement(p)?;
    marker.complete(p, kind);
    Ok(())
}

/// Takes the next token, a word another language uses for a keyword, which has been reported,
/// into an `Error` node of its own.
pub(super) fn error_node(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    marker.complete(p, SyntaxKind::Error);
    Ok(())
}

/// The keyword ChartScript has where another language writes the word at the next token before
/// a name, if it's clear which: `let` for a type, as in `float x = 1.0`, `state` for
/// `var x = 1`, `else if` for `elif a` and `fn` for `function f(`.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn foreign_keyword(p: &mut Parser<'_>) -> Result<Option<&'static str>, Stuck> {
    let Some(first) = p.nth_token(0)? else {
        return Ok(None);
    };
    if first.kind != SyntaxKind::Ident || p.nth(1)? != Some(SyntaxKind::Ident) {
        return Ok(None);
    }
    let keyword = match (p.text(first), p.nth(2)?) {
        ("elif", _) => Some("else if"),
        ("function" | "def" | "func", Some(SyntaxKind::OpenParen)) => Some("fn"),
        ("var" | "varip", Some(SyntaxKind::Equals)) => Some("state"),
        (_, Some(SyntaxKind::Equals)) => Some("let"),
        _ => None,
    };
    Ok(keyword)
}

/// Reads a statement that starts with a word another language uses for a keyword and then a
/// name, as in `float x = 1.0`, `var x = 1` or `elif a {`, if the next tokens are one. The word
/// is reported with the keyword to write. A declaration is read as the `let` or `state` it was
/// meant to be, so its name is still declared, and any other line is skipped. Says whether there
/// was one.
fn word_for_keyword(p: &mut Parser<'_>) -> Result<bool, Stuck> {
    let Some(keyword) = foreign_keyword(p)? else {
        return Ok(false);
    };
    match keyword {
        "let" => declaration(p, SyntaxKind::LetDecl)?,
        "state" => declaration(p, SyntaxKind::StateDecl)?,
        _ => error_statement(p, Some(SyntaxErrorKind::WordForKeyword { keyword }))?,
    }
    Ok(true)
}

/// Reads a `name_stmt`: an assignment, whose left side must be a plain name, or a value that ends
/// in a call (GRAMMAR.md §4).
///
/// A value that ends in no call is reported where the statement ends, after the operators that
/// follow it, so the error quotes the whole value. When the next line starts with an operator,
/// that line's error says what's wrong and this one says nothing: `a` and then `- b` on the next
/// line is one mistake (GRAMMAR.md §2).
fn name_stmt(p: &mut Parser<'_>) -> Result<(), Stuck> {
    if word_for_keyword(p)? {
        return Ok(());
    }
    let region = p.begin_region()?;
    let start = p.next_span()?.start;
    let Some(Postfix {
        node: target,
        ends_in_call,
    }) = postfix(p)?
    else {
        p.end_region(region);
        // Its bracket nests too deep, which is reported; what's left of the line is skipped.
        let marker = p.start()?;
        skip_to_statement_end(p)?;
        marker.complete(p, SyntaxKind::Error);
        return Ok(());
    };
    if let Some(operator) = p.nth(0)?.filter(|kind| ASSIGN_OPS.contains(kind)) {
        p.end_region(region);
        let is_name = target.kind() == SyntaxKind::NameExpr;
        let marker = target.precede(p)?;
        if !is_name {
            p.error(SyntaxError {
                span: p.read_since(start),
                kind: SyntaxErrorKind::AssignToNonName { operator },
            });
        }
        p.bump();
        expr(p)?;
        end_statement(p)?;
        marker.complete(p, SyntaxKind::AssignStmt);
        return Ok(());
    }
    if target.kind() == SyntaxKind::NameExpr && p.at(SyntaxKind::EqualsEquals)? {
        // As in `x == 1`: reported, then read as the assignment it was likely meant to be. Only a
        // plain name can be assigned, so `x.y == 1` is a value on its own.
        p.end_region(region);
        let marker = target.precede(p)?;
        error_here(p, SyntaxErrorKind::CompareInAssignment)?;
        p.bump();
        expr(p)?;
        end_statement(p)?;
        marker.complete(p, SyntaxKind::AssignStmt);
        return Ok(());
    }
    let after_target = p.position();
    let value = operators_after(p, start, target)?;
    p.end_region(region);
    // A call with operators after it is a value, as in `f() == 1`.
    let is_call = ends_in_call && p.position() == after_target;
    let marker = match value {
        Some(read) => read.precede(p)?,
        None => p.start()?,
    };
    if !is_call && at_statement_end(p)? && !continues_value(p)? {
        p.error(SyntaxError {
            span: p.read_since(start),
            kind: SyntaxErrorKind::ValueAsStatement,
        });
    }
    end_statement(p)?;
    marker.complete(p, SyntaxKind::ExprStmt);
    Ok(())
}

/// Reads an `if_stmt` with all its `else if` and `else` branches, as one level of nesting
/// (GRAMMAR.md §4 and §7). Past the limit the statement is skipped, in an `Error` node.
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

/// Reads the branches of an `if_stmt`, from its `if`. An `elif` where `else if` goes is reported
/// and read as one.
fn if_branches(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let first = p.start()?;
    p.bump();
    expr(p)?;
    block_after(p, Expected::Token("{"))?;
    first.complete(p, SyntaxKind::IfBranch);
    loop {
        let branch = p.start()?;
        if p.at_word("elif")? {
            error_here(p, SyntaxErrorKind::WordForKeyword { keyword: "else if" })?;
            error_node(p)?;
        } else if p.eat(SyntaxKind::ElseKw)? {
            if !p.eat(SyntaxKind::IfKw)? {
                block_after(p, Expected::Token("{"))?;
                branch.complete(p, SyntaxKind::ElseBranch);
                p.read_final_else();
                return Ok(());
            }
        } else {
            branch.abandon(p);
            return Ok(());
        }
        expr(p)?;
        block_after(p, Expected::Token("{"))?;
        branch.complete(p, SyntaxKind::IfBranch);
    }
}

/// Reads a `when_stmt`: `when condition on timing { … }` (GRAMMAR.md §4).
fn when_stmt(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    expr(p)?;
    if p.at(SyntaxKind::OnKw)? {
        timing(p)?;
    }
    block_after(p, Expected::Token("{"))?;
    end_statement(p)?;
    marker.complete(p, SyntaxKind::WhenStmt);
    Ok(())
}

/// Reads a `when_timing`: `on tick`, `on close`, `on every bar` or `on every tick`
/// (GRAMMAR.md §4).
fn timing(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    if p.at_word("tick")? || p.at_word("close")? {
        p.bump();
    } else if p.at_word("every")? {
        p.bump();
        if p.at_word("bar")? || p.at_word("tick")? {
            p.bump();
        } else {
            expected(p, Expected::EveryTiming)?;
            p.eat(SyntaxKind::Ident)?;
        }
    } else {
        // A word that isn't a timing is read as the one meant, so the block after it reads.
        expected(p, Expected::Timing)?;
        p.eat(SyntaxKind::Ident)?;
    }
    marker.complete(p, SyntaxKind::WhenTiming);
    Ok(())
}

/// Reads a `for_stmt`: `for name in list { … }` or `for name in start..end { … }`. The parser
/// reads an expression, then looks for `..` or `..=` (GRAMMAR.md §4).
fn for_stmt(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    p.name(&[SyntaxKind::InKw])?;
    if p.expect(SyntaxKind::InKw)? || p.at_value()? {
        if at_range(p)? {
            expected(p, Expected::Value)?;
        } else {
            expr(p)?;
        }
        if at_range(p)? {
            p.bump();
            expr(p)?;
        }
    }
    block_after(p, Expected::Token("{"))?;
    end_statement(p)?;
    marker.complete(p, SyntaxKind::ForStmt);
    Ok(())
}

/// Whether the next token is `..` or `..=`, which makes a `for` loop count over a range.
fn at_range(p: &mut Parser<'_>) -> Result<bool, Stuck> {
    Ok(matches!(
        p.nth(0)?,
        Some(SyntaxKind::DotDot | SyntaxKind::DotDotEquals)
    ))
}

/// Reads a `return_stmt`: `return value` (GRAMMAR.md §4).
fn return_stmt(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    p.bump();
    expr(p)?;
    end_statement(p)?;
    marker.complete(p, SyntaxKind::ReturnStmt);
    Ok(())
}

/// Reads the `block` a statement needs next (GRAMMAR.md §4). A missing one is reported as
/// `missing`, what the grammar needs there.
///
/// Two mistakes are read as the block they were meant to be (GRAMMAR.md §7, "Recovery",
/// rule 5): a `{` at the start of the next line, and, when the line ends with no `{`, the lines
/// after it that are indented deeper, up to a `}` with no `{` right after them.
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn block_after(p: &mut Parser<'_>, missing: Expected) -> Result<(), Stuck> {
    if brace_next(p)? {
        return block(p);
    }
    expected(p, missing)?;
    let marker = p.start()?;
    let from = p.position();
    unbraced_lines(p, statement)?;
    marker.complete_if_any(p, from, SyntaxKind::Block);
    Ok(())
}

/// Whether a block's `{` comes next. One at the start of the next line is reported, and the line
/// end before it taken, so the block reads as if the `{` ended the line before.
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn brace_next(p: &mut Parser<'_>) -> Result<bool, Stuck> {
    if p.at(SyntaxKind::OpenBrace)? {
        return Ok(true);
    }
    if !p.at(SyntaxKind::Newline)? {
        return Ok(false);
    }
    let Some(brace) = p
        .nth_token(1)?
        .filter(|next| next.kind == SyntaxKind::OpenBrace)
    else {
        return Ok(false);
    };
    p.error(SyntaxError {
        span: brace.span,
        kind: SyntaxErrorKind::BraceOnNextLine,
    });
    p.bump();
    Ok(true)
}

/// Reads the lines of a block whose `{` is missing at the end of its statement's line: those after
/// it that are indented deeper than that line, each with `item`, and a `}` with no `{` right
/// after them, which the lexer has reported and which ends the block. They're one level of
/// nesting, as a block is. Reads nothing if the next line isn't indented deeper.
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn unbraced_lines(
    p: &mut Parser<'_>,
    mut item: impl FnMut(&mut Parser<'_>) -> Result<(), Stuck>,
) -> Result<(), Stuck> {
    // Checked first, because an `else if` can miss its `{` many times on one line, and finding the
    // indentation reads the whole line.
    if !p.at(SyntaxKind::Newline)? {
        return Ok(());
    }
    let Some(line) = p.last() else {
        return Ok(());
    };
    let outer = p.indentation(line.start);
    let Some(first) = p.nth_token(1)? else {
        return Ok(());
    };
    if p.indentation(first.span.start) <= outer {
        return Ok(());
    }
    p.nested(first.span, Nesting::Block, |inner| {
        while inner.at(SyntaxKind::Newline)? {
            let Some(next) = inner.nth_token(1)? else {
                break;
            };
            if next.kind == SyntaxKind::Error && inner.text(next) == "}" {
                // A bare token, not an `Error` node of its own, which would count as a statement
                // and keep the lexer's error as a second one.
                inner.bump();
                inner.bump();
                break;
            }
            if inner.indentation(next.span.start) <= outer {
                break;
            }
            inner.bump();
            item(inner)?;
        }
        Ok(())
    })?;
    Ok(())
}

/// Reads a `block`, `{` statements `}`, in a level of nesting (GRAMMAR.md §4). Past the limit the
/// block is skipped whole, in an `Error` node.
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
    use crate::testing::check_parses;

    // GRAMMAR.md §4, `let_decl` and `state_decl`; a keyword can't be the name (GRAMMAR.md §2).
    #[test]
    fn let_and_state() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §4, `let_decl` and `state_decl`, broken: a keyword as the name is reported and
    // read as the name (GRAMMAR.md §2). A missing name, `=` or value is reported and the rest
    // read as written, and anything after the value is skipped to the line's end.
    #[test]
    fn broken_let_and_state() {
        check_parses(&[
            (
                "let in = 3",
                "(LetDecl let in = (Literal 3))",
                &[(
                    "in",
                    "`in` is a keyword, so it can't be a name; pick another name",
                )],
            ),
            (
                "let 5 = 1",
                "(LetDecl let (BinaryExpr (Literal 5) = (Literal 1)))",
                &[("5", "expected a name after `let`, found `5`")],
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
        ]);
    }

    // GRAMMAR.md §4, `name_stmt`: with an assignment operator, the left side is a plain name.
    #[test]
    fn assignments() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §4, `name_stmt`, broken: an assignment to anything but a plain name is reported,
    // quoting its left side, and its value is read as written.
    #[test]
    fn broken_assignments() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §4, `name_stmt`: without an assignment operator, the statement ends in a call.
    #[test]
    fn calls() {
        check_parses(&[
            (
                r#"plot(r, "RSI")"#,
                r#"(ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr r)) , (Arg (Text " RSI ")) ))))"#,
                &[],
            ),
            (
                "pivots.push(high)",
                "(ExprStmt (PostfixExpr (NameExpr pivots) (FieldSuffix . push) (CallSuffix ( (Arg (NameExpr high)) ))))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, `name_stmt`, broken: a value that doesn't end in a call is reported where the
    // statement ends, quoting the whole value, operators included. A value with more after it on
    // its line is reported there instead, and the rest of the line skipped.
    #[test]
    fn broken_calls() {
        check_parses(&[
            ("x", "(ExprStmt (NameExpr x))", &[("x", VALUE_ON_ITS_OWN)]),
            (
                "x.y == 1",
                "(ExprStmt (BinaryExpr (PostfixExpr (NameExpr x) (FieldSuffix . y)) == (Literal 1)))",
                &[("x.y == 1", VALUE_ON_ITS_OWN)],
            ),
            (
                "x + 1",
                "(ExprStmt (BinaryExpr (NameExpr x) + (Literal 1)))",
                &[("x + 1", VALUE_ON_ITS_OWN)],
            ),
            (
                "f()[1]",
                "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( )) (IndexSuffix [ (Literal 1) ])))",
                &[("f()[1]", VALUE_ON_ITS_OWN)],
            ),
            (
                "f() == 1",
                "(ExprStmt (BinaryExpr (PostfixExpr (NameExpr f) (CallSuffix ( ))) == (Literal 1)))",
                &[("f() == 1", VALUE_ON_ITS_OWN)],
            ),
            (
                "(f())",
                "(ExprStmt (ParenExpr ( (PostfixExpr (NameExpr f) (CallSuffix ( ))) )))",
                &[("(f())", VALUE_ON_ITS_OWN)],
            ),
            (
                "x 5",
                "(ExprStmt (NameExpr x) (Error 5))",
                &[("5", "expected the end of the line after `x`, found `5`")],
            ),
            (
                "f() x",
                "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( ))) (Error x))",
                &[("x", "expected the end of the line after `)`, found `x`")],
            ),
        ]);
    }

    /// The message for an `else` with no `if` (GRAMMAR.md §7, "Messages").
    const ELSE_WITHOUT_IF: &str =
        "this `else` has no `if` before it; an `else` follows the `}` of an `if`";

    /// The message for an `else` after an `if`'s final `else` (GRAMMAR.md §7, "Messages").
    const ELSE_AFTER_FINAL_ELSE: &str = "an `if` has one final `else`, after its `else if` branches; remove this one, or make the one before it `else if`";

    // GRAMMAR.md §7, "Messages": `==` as a statement after a plain name is reported and read as the
    // assignment it was likely meant to be.
    #[test]
    fn comparisons_as_statements() {
        check_parses(&[(
            "x == 1",
            "(AssignStmt (NameExpr x) == (Literal 1))",
            &[("==", "`==` compares two values; write `=` to assign")],
        )]);
    }

    /// The message for a value on its own (GRAMMAR.md §7, "Messages").
    const VALUE_ON_ITS_OWN: &str = "a value on its own does nothing; assign it with `=`, or pass it to a function such as \
         `plot`";

    // GRAMMAR.md §7, "Messages": a word another language uses for a keyword, then a name, is
    // reported with the keyword to write. A declaration is read as the `let` or `state` meant, so
    // its name is still declared; any other line is skipped to its end, brackets and all. A word
    // and a name with nothing that says which keyword is the generic error.
    #[test]
    fn words_for_keywords() {
        check_parses(&[
            (
                "float x = 1.0",
                "(LetDecl (Error float) x = (Literal 1.0))",
                &[(
                    "float",
                    "write `let` instead of `float`; a name takes its type from its value",
                )],
            ),
            (
                "int x = 1 2",
                "(LetDecl (Error int) x = (Literal 1) (Error 2))",
                &[(
                    "int",
                    "write `let` instead of `int`; a name takes its type from its value",
                )],
            ),
            (
                "var x = 1",
                "(StateDecl (Error var) x = (Literal 1))",
                &[("var", "write `state` instead of `var`")],
            ),
            (
                "elif a {\n    x = 1\n}",
                "(Error elif a { x = 1 })",
                &[("elif", "write `else if` instead of `elif`")],
            ),
            (
                "if a {\n    function f() = 1\n}",
                "(IfStmt (IfBranch if (NameExpr a) (Block { (Error function f ( ) = 1) })))",
                &[("function", "write `fn` instead of `function`")],
            ),
            (
                "x y",
                "(ExprStmt (NameExpr x) (Error y))",
                &[("y", "expected the end of the line after `x`, found `y`")],
            ),
        ]);
    }

    // GRAMMAR.md §4, `if_stmt`: branches in one node; the condition ends at `{`, and `else` may
    // start the line after a `}` (GRAMMAR.md §2, rule 4).
    #[test]
    fn if_statements() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §4, `if_stmt`, broken: a missing condition or `{` is reported and the rest of the
    // branch read as written; what follows the last block on its line is skipped. `elif` is
    // reported and read as `else if`.
    #[test]
    fn broken_if_statements() {
        check_parses(&[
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
            (
                "if a { } elif b { }",
                "(IfStmt (IfBranch if (NameExpr a) (Block { })) (IfBranch (Error elif) (NameExpr b) (Block { })))",
                &[("elif", "write `else if` instead of `elif`")],
            ),
        ]);
    }

    // GRAMMAR.md §7, "Recovery", rule 5: a block's `{` at the start of the next line is reported
    // once, and the block reads as if the `{` ended the line before. With no `{` at all, the lines
    // indented deeper than the statement's are its block, and a `}` with no `{` right after them
    // ends it, so the mistake gives one error. A line indented no deeper isn't in the block.
    #[test]
    fn misplaced_braces() {
        check_parses(&[
            (
                "if a\n{\n    x = 1\n}",
                "(IfStmt (IfBranch if (NameExpr a) ; (Block { (AssignStmt (NameExpr x) = (Literal 1)) })))",
                &[("{", "put `{` at the end of the line before")],
            ),
            (
                "if a\n    x = 1\n}",
                "(IfStmt (IfBranch if (NameExpr a) (Block ; (AssignStmt (NameExpr x) = (Literal 1)) ; })))",
                &[("\n", "expected `{` after `a`, found the end of the line")],
            ),
            (
                "if a\n    x = 1\n    y = 2\nz = 3",
                "(IfStmt (IfBranch if (NameExpr a) (Block ; (AssignStmt (NameExpr x) = (Literal 1)) ; (AssignStmt (NameExpr y) = (Literal 2))))) ; (AssignStmt (NameExpr z) = (Literal 3))",
                &[("\n", "expected `{` after `a`, found the end of the line")],
            ),
            (
                "if a\n    x = 1\n    @\n}",
                "(IfStmt (IfBranch if (NameExpr a) (Block ; (AssignStmt (NameExpr x) = (Literal 1)) ; (Error @) ; })))",
                &[
                    ("\n", "expected `{` after `a`, found the end of the line"),
                    ("@", "`@` can only appear in text and comments"),
                ],
            ),
            (
                "if a\nx = 1",
                "(IfStmt (IfBranch if (NameExpr a))) ; (AssignStmt (NameExpr x) = (Literal 1))",
                &[("\n", "expected `{` after `a`, found the end of the line")],
            ),
            (
                "when a {\n    if b\n        x = 1\n}",
                "(WhenStmt when (NameExpr a) (Block { (IfStmt (IfBranch if (NameExpr b) (Block ; (AssignStmt (NameExpr x) = (Literal 1))))) }))",
                &[("\n", "expected `{` after `b`, found the end of the line")],
            ),
            (
                "for i in a\n{\n}\nwhen b\n{\n}",
                "(ForStmt for i in (NameExpr a) ; (Block { })) ; (WhenStmt when (NameExpr b) ; (Block { }))",
                &[
                    ("{", "put `{` at the end of the line before"),
                    ("{", "put `{` at the end of the line before"),
                ],
            ),
        ]);
    }

    // GRAMMAR.md §4, `when_stmt` and `when_timing`.
    #[test]
    fn when_statements() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §4, `when_stmt` and `when_timing`, broken: a word that isn't a timing is reported
    // and read as the timing meant, so the block after it reads; a missing condition is reported.
    #[test]
    fn broken_when_statements() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §4, `for_stmt`: an expression, then `..` or `..=` for a range.
    #[test]
    fn for_statements() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §4, `for_stmt`, broken: a missing name, `in`, value or bound is reported, and the
    // rest of the loop read as written, so its block still reads.
    #[test]
    fn broken_for_statements() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §4, `return_stmt`.
    #[test]
    fn return_statements() {
        check_parses(&[("return x", "(ReturnStmt return (NameExpr x))", &[])]);
    }

    // GRAMMAR.md §4, `return_stmt`, broken: a missing value is reported, and anything after the
    // value skipped to the line's end.
    #[test]
    fn broken_return_statements() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §4, `block`: a statement per line. An `input`, `group`, `fn`, `export` or `use` in a
    // block is an `Error` node with no declaration under it (ADR 0015, "Limits").
    #[test]
    fn blocks() {
        check_parses(&[(
            "if a {\n    let x = 1\n    x += 1\n    plot(x, \"X\")\n}",
            r#"(IfStmt (IfBranch if (NameExpr a) (Block { (LetDecl let x = (Literal 1)) ; (AssignStmt (NameExpr x) += (Literal 1)) ; (ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr x)) , (Arg (Text " X ")) )))) })))"#,
            &[],
        )]);
    }

    // GRAMMAR.md §4, `block`, broken: two statements on a line are reported at the second, which is
    // skipped to the `}`. An `input`, `group`, `fn`, `export` or `use` in a block is reported, and
    // its line is an `Error` node with no declaration under it (ADR 0015, "Limits"). A line that
    // starts with `{` runs to its `}`. The statements after a broken one read as usual.
    #[test]
    fn broken_blocks() {
        check_parses(&[
            (
                "when a {\n    {\n        x = 1\n    }\n    alert(\"y\")\n}",
                r#"(WhenStmt when (NameExpr a) (Block { (Error { x = 1 }) ; (ExprStmt (PostfixExpr (NameExpr alert) (CallSuffix ( (Arg (Text " y ")) )))) }))"#,
                &[("{", "expected a statement, found `{`")],
            ),
            (
                "if a { x = 1 y = 2 }",
                "(IfStmt (IfBranch if (NameExpr a) (Block { (AssignStmt (NameExpr x) = (Literal 1) (Error y = 2)) })))",
                &[("y", "expected the end of the line after `1`, found `y`")],
            ),
            (
                "if a {\n    input x = 1 \"L\"\n    y = 2\n}",
                r#"(IfStmt (IfBranch if (NameExpr a) (Block { (Error input x = 1 " L ") ; (AssignStmt (NameExpr y) = (Literal 2)) })))"#,
                &[(
                    "input",
                    "`input` only goes at the top level of a script, outside every block",
                )],
            ),
            (
                "if a {\n    group \"G\" { input x = 1 \"X\" }\n}",
                r#"(IfStmt (IfBranch if (NameExpr a) (Block { (Error group " G " { input x = 1 " X " }) })))"#,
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
                r#"(IfStmt (IfBranch if (NameExpr a) (Block { (Error use " x " 1.x as y) })))"#,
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
        ]);
    }

    // GRAMMAR.md §4: the first token picks the statement, and a line that starts with an operator
    // is an error that suggests moving the operator to the end of the line before (GRAMMAR.md §2).
    // A value on its own before such a line isn't reported as well: the line after says what's
    // wrong.
    #[test]
    fn what_starts_a_statement() {
        check_parses(&[
            (
                "- x",
                "(Error - x)",
                &[(
                    "-",
                    "a statement can't start with `-`; to continue the line before, move `-` to the end of that line",
                )],
            ),
            (
                "+ x",
                "(Error + x)",
                &[(
                    "+",
                    "a statement can't start with `+`; to continue the line before, move `+` to the end of that line",
                )],
            ),
            (
                "a\n    - b",
                "(ExprStmt (NameExpr a)) ; (Error - b)",
                &[(
                    "-",
                    "a statement can't start with `-`; to continue the line before, move `-` to the end of that line",
                )],
            ),
            (
                "..= n",
                "(Error ..= n)",
                &[(
                    "..=",
                    "a statement can't start with `..=`; to continue the line before, move `..=` to the end of that line",
                )],
            ),
            (
                "* x",
                "(Error * x)",
                &[(
                    "*",
                    "a statement can't start with `*`; to continue the line before, move `*` to the end of that line",
                )],
            ),
            (
                "mod x",
                "(Error mod x)",
                &[(
                    "mod",
                    "a statement can't start with `mod`; to continue the line before, move `mod` to the end of that line",
                )],
            ),
            (
                "== x",
                "(Error == x)",
                &[(
                    "==",
                    "a statement can't start with `==`; to continue the line before, move `==` to the end of that line",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §2: a line that starts with an operator after a line that opens or closes a block
    // can't continue that line, so the message doesn't suggest it.
    #[test]
    fn operators_next_to_braces() {
        check_parses(&[
            (
                "if a {\n    + b\n}",
                "(IfStmt (IfBranch if (NameExpr a) (Block { (Error + b) })))",
                &[(
                    "+",
                    "a statement can't start with `+`; it starts with a name or a keyword such as `let`",
                )],
            ),
            (
                "if a {\n}\n- b",
                "(IfStmt (IfBranch if (NameExpr a) (Block { }))) ; (Error - b)",
                &[(
                    "-",
                    "a statement can't start with `-`; it starts with a name or a keyword such as `let`",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §4: `not`, `,`, `then` and other tokens that start no statement are reported once,
    // and the line skipped; after the header, `then` joins its line (GRAMMAR.md §2, rule 4).
    #[test]
    fn what_else_starts_no_statement() {
        check_parses(&[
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
                "then x",
                "",
                &[(
                    "then",
                    r#"expected the end of the line after `"t"`, found `then`"#,
                )],
            ),
        ]);
    }

    // GRAMMAR.md §4: a line that starts with a character the lexer couldn't read is no statement,
    // and gives the lexer's one error.
    #[test]
    fn other_lines_that_are_no_statement() {
        check_parses(&[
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
        ]);
    }

    // GRAMMAR.md §7, "Messages": an `else` with no `if` before it, at the start of a statement or
    // after one, says so, and one after an `if`'s final `else` says that instead. The rest of the
    // line is skipped, brackets and all.
    #[test]
    fn stray_elses() {
        check_parses(&[
            ("else { }", "", &[("else", ELSE_WITHOUT_IF)]),
            (
                "x = 1 else { }",
                "(AssignStmt (NameExpr x) = (Literal 1) (Error else { }))",
                &[("else", ELSE_WITHOUT_IF)],
            ),
            (
                "if a {\n    else { }\n}",
                "(IfStmt (IfBranch if (NameExpr a) (Block { (Error else { }) })))",
                &[("else", ELSE_WITHOUT_IF)],
            ),
            (
                "if a { } else { } else { }",
                "(IfStmt (IfBranch if (NameExpr a) (Block { })) (ElseBranch else (Block { })) (Error else { }))",
                &[("else", ELSE_AFTER_FINAL_ELSE)],
            ),
            (
                "x = if a then b else c else d",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (NameExpr a) then (NameExpr b)) (ElseExprBranch else (NameExpr c))) (Error else d))",
                &[("else", ELSE_AFTER_FINAL_ELSE)],
            ),
        ]);
    }

    // GRAMMAR.md §3: a second header is reported, and its line skipped.
    #[test]
    fn extra_headers() {
        check_parses(&[
            (
                r#"indicator "again""#,
                r#"(Error indicator " again ")"#,
                &[(
                    "indicator",
                    "a script has one header, right after the version line; remove this one",
                )],
            ),
            (
                r#"strategy "s""#,
                r#"(Error strategy " s ")"#,
                &[(
                    "strategy",
                    "a script has one header, right after the version line; remove this one",
                )],
            ),
            (
                r#"library "l" version 1.0"#,
                r#"(Error library " l " version 1.0)"#,
                &[(
                    "library",
                    "a script has one header, right after the version line; remove this one",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §7, "Recovery": a broken statement ends at its line end or the `}` of its block,
    // and the next statement reads as usual, with an error of its own.
    #[test]
    fn recovery() {
        check_parses(&[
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
                r#"(ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr r)) , (Arg (Text " RSI ")) <)>))) ; (LetDecl let b = (Literal 2))"#,
                &[("(", r#"this `(` is never closed; add `)` after `"RSI"`"#)],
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
        ]);
    }
}
