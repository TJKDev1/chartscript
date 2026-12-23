//! Expressions (GRAMMAR.md §4, "Expressions").
//!
//! Operators are read by precedence climbing: [`binary`] reads an operand, then each operator at
//! least as tight as the caller allows, with the operands after it read by a call for the next
//! tighter level. Operators of one precedence in a row are one chain, one flat `BinaryExpr`
//! (ADR 0015, "The tree"), and a chain counts as one level of nesting (GRAMMAR.md §7). A chain
//! wraps its first operand, which was read before the operator showed the chain had started, so
//! its level is counted for that operand afterwards, with [`Parser::wrap`].
//!
//! A suffix chain such as `pivots.push(high)` is one flat `PostfixExpr`, and an `if` expression
//! with its `else if` branches one flat `IfExpr`.

use super::recovery::{error_here, expected, skip_bracket, skip_to_list_end};
use super::{CompletedMarker, Parser, Stuck};
use crate::errors::{Bracket, Expected, Nesting, SyntaxError, SyntaxErrorKind};
use crate::span::Span;
use crate::token::{SyntaxKind, Token, is_keyword};

/// The precedence of `or`, the loosest operator.
const OR: u8 = 1;
/// The precedence of `and`.
const AND: u8 = 2;
/// Where `not` sits: looser than a comparison, tighter than `and`. No binary operator has it.
const NOT: u8 = 3;
/// The precedence of the comparisons and `is na`.
const COMPARISON: u8 = 4;
/// The precedence of `??`.
const COALESCE: u8 = 5;
/// The precedence of `+` and `-`.
const ADDITIVE: u8 = 6;
/// The precedence of `*`, `/` and `mod`.
const TERM: u8 = 7;
/// Tighter than every binary operator: the operand of `-`.
const UNARY: u8 = 8;

/// Reads an `expr`: an `if` expression, or operators and their operands (GRAMMAR.md §4). Returns
/// its node, or `None` if no value was there, which has been reported.
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn expr(p: &mut Parser<'_>) -> Result<Option<CompletedMarker>, Stuck> {
    if p.at(SyntaxKind::IfKw)? {
        return if_expr(p);
    }
    binary(p, OR)
}

/// The binary operators and their precedence (GRAMMAR.md §4). A `=` reads as the `==` it was
/// likely meant to be, with an error, so the rest of the expression reads as written.
const BINARY_OPERATORS: [(SyntaxKind, u8); 16] = [
    (SyntaxKind::OrKw, OR),
    (SyntaxKind::AndKw, AND),
    (SyntaxKind::EqualsEquals, COMPARISON),
    (SyntaxKind::BangEquals, COMPARISON),
    (SyntaxKind::Less, COMPARISON),
    (SyntaxKind::LessEquals, COMPARISON),
    (SyntaxKind::Greater, COMPARISON),
    (SyntaxKind::GreaterEquals, COMPARISON),
    (SyntaxKind::IsKw, COMPARISON),
    (SyntaxKind::Equals, COMPARISON),
    (SyntaxKind::QuestionQuestion, COALESCE),
    (SyntaxKind::Plus, ADDITIVE),
    (SyntaxKind::Minus, ADDITIVE),
    (SyntaxKind::Star, TERM),
    (SyntaxKind::Slash, TERM),
    (SyntaxKind::ModKw, TERM),
];

/// The symbols from other languages that the lexer reports, and the precedence of the operator
/// each was written for, so one mistake gives one error.
const MISTAKEN_OPERATORS: [(&str, u8); 3] = [("||", OR), ("&&", AND), ("%", TERM)];

/// The precedence of `token` as a binary operator, if it is one.
fn precedence(p: &Parser<'_>, token: Token) -> Option<u8> {
    if token.kind == SyntaxKind::Error {
        let written = p.text(token);
        return MISTAKEN_OPERATORS
            .iter()
            .find(|(symbol, _)| *symbol == written)
            .map(|(_, precedence)| *precedence);
    }
    BINARY_OPERATORS
        .iter()
        .find(|(kind, _)| *kind == token.kind)
        .map(|(_, precedence)| *precedence)
}

/// The precedence of the next token as a binary operator, if it is one.
fn next_precedence(p: &mut Parser<'_>) -> Result<Option<u8>, Stuck> {
    let next = p.nth_token(0)?;
    Ok(next.and_then(|token| precedence(p, token)))
}

/// Whether a line end comes next and the line after it starts with a binary operator, as if it
/// were meant to continue the value before (GRAMMAR.md §2).
///
/// # Errors
///
/// [`Stuck`], from looking at the next tokens.
pub(super) fn continues_value(p: &mut Parser<'_>) -> Result<bool, Stuck> {
    if !p.at(SyntaxKind::Newline)? {
        return Ok(false);
    }
    let next = p.nth_token(1)?;
    Ok(next.is_some_and(|token| precedence(p, token).is_some()))
}

/// Reads an operand and the operators after it of precedence `min` or tighter.
///
/// A `not` may start the operand only if `min` allows a `not_expr` there (GRAMMAR.md §4). The
/// operand is a region of its own, begun here, so each chain's level is counted for it with
/// [`Parser::wrap`].
fn binary(p: &mut Parser<'_>, min: u8) -> Result<Option<CompletedMarker>, Stuck> {
    let outer = p.begin_region()?;
    let start = p.next_span()?.start;
    let first = operand(p, min)?;
    let read = chains(p, min, start, first);
    p.end_region(outer);
    read
}

/// Reads the operators of an `expr` after its first operand, `first`, which the caller read from
/// `start` in a region of its own: a statement reads a value that may be a call that way.
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn operators_after(
    p: &mut Parser<'_>,
    start: u32,
    first: CompletedMarker,
) -> Result<Option<CompletedMarker>, Stuck> {
    chains(p, OR, start, Some(first))
}

/// Reads the operators of precedence `min` or tighter after `lhs`, an operand read from `start`,
/// and their operands. Each chain is read in a level of nesting, counted for `lhs` with
/// [`Parser::wrap`], and wraps what was read before it.
fn chains(
    p: &mut Parser<'_>,
    min: u8,
    start: u32,
    mut lhs: Option<CompletedMarker>,
) -> Result<Option<CompletedMarker>, Stuck> {
    // What a second comparison would repeat to make two, if `lhs` is a comparison.
    let mut compared: Option<Span> = None;
    while let Some(precedence) = next_precedence(p)? {
        if precedence < min || !p.wrap(Nesting::Expression) {
            break;
        }
        let at = p.next_span()?;
        let left = p.read_since(start);
        let marker = match lhs {
            Some(read) => read.precede(p)?,
            None => p.start()?,
        };
        // `wrap` made room for the level, so `nested` always reads it.
        let read = p
            .nested(at, Nesting::Expression, |inner| chain(inner, precedence))?
            .unwrap_or(Chain {
                kind: SyntaxKind::BinaryExpr,
                last_operand: None,
            });
        compared = if precedence == COMPARISON {
            note_comparison(p, at, left, compared, &read)
        } else {
            None
        };
        lhs = Some(marker.complete(p, read.kind));
    }
    Ok(lhs)
}

/// Reports a comparison `read` at `at` of a comparison before it, `left`, as in `a < b < c`:
/// comparisons don't chain (GRAMMAR.md §4). `compared` is what `left` compares last, if it's a
/// comparison: `b` in `a < b`. Returns what this comparison compares last, for the next: its last
/// operand, or for `a is na`, `a`.
fn note_comparison(
    p: &mut Parser<'_>,
    at: Span,
    left: Span,
    compared: Option<Span>,
    read: &Chain,
) -> Option<Span> {
    if let (Some(middle), Some(last)) = (compared, read.last_operand) {
        p.error(SyntaxError {
            span: at,
            kind: SyntaxErrorKind::ChainedComparison {
                left,
                middle,
                rest: Span::new(at.start, last.end),
            },
        });
    }
    if read.kind == SyntaxKind::IsNaExpr {
        Some(left)
    } else {
        read.last_operand
    }
}

/// A chain [`chain`] read: its kind, and the span of its last operand, if it had one.
struct Chain {
    kind: SyntaxKind,
    last_operand: Option<Span>,
}

/// Reads the operators of one precedence and their operands, the rest of a chain whose first
/// operand is read. A comparison takes one operator: comparisons don't chain.
fn chain(p: &mut Parser<'_>, precedence: u8) -> Result<Chain, Stuck> {
    let mut kind = SyntaxKind::BinaryExpr;
    loop {
        let operator = p.nth(0)?;
        if operator == Some(SyntaxKind::Equals) {
            error_here(p, SyntaxErrorKind::AssignInComparison)?;
        }
        p.bump();
        let start = p.next_span()?.start;
        if operator == Some(SyntaxKind::IsKw) {
            kind = SyntaxKind::IsNaExpr;
            is_na_rest(p)?;
        } else if binary(p, precedence.saturating_add(1))?.is_none() {
            return Ok(Chain {
                kind,
                last_operand: None,
            });
        }
        if precedence == COMPARISON || next_precedence(p)? != Some(precedence) {
            return Ok(Chain {
                kind,
                last_operand: Some(p.read_since(start)),
            });
        }
    }
}

/// Reads what follows `is` in a `comparison`: `not`, if it's there, and `na` (GRAMMAR.md §4).
/// Anything else is reported, and a value there is read as the operand of the comparison meant,
/// so the rest of the expression reads as written.
fn is_na_rest(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let negated = p.eat(SyntaxKind::NotKw)?;
    if p.eat(SyntaxKind::NaKw)? {
        return Ok(());
    }
    error_here(p, SyntaxErrorKind::IsWithoutNa { negated })?;
    if p.at_value()? {
        // A comparison's operand, as `==` or `!=` would read it.
        binary(p, COMPARISON.saturating_add(1))?;
    }
    Ok(())
}

/// Reads an operand: a `unary` or `not_expr`, `-` or `not` and their operand, or a `postfix`
/// (GRAMMAR.md §4).
fn operand(p: &mut Parser<'_>, min: u8) -> Result<Option<CompletedMarker>, Stuck> {
    let Some(token) = p.nth_token(0)? else {
        expected(p, Expected::Value)?;
        return Ok(None);
    };
    if token.kind == SyntaxKind::Minus {
        return unary(p, token.span, UNARY);
    }
    let is_not = token.kind == SyntaxKind::NotKw
        || (token.kind == SyntaxKind::Error && p.text(token) == "!");
    if is_not {
        if min > NOT {
            // As in `a == not b`: reported, then read as written.
            expected(p, Expected::Value)?;
        }
        return unary(p, token.span, NOT);
    }
    Ok(postfix(p)?.map(|read| read.node))
}

/// Reads `-` or `not` and its operand, whose operators are those of precedence `min` or tighter,
/// in a level of nesting (GRAMMAR.md §7). Past the limit the operator is skipped.
fn unary(p: &mut Parser<'_>, at: Span, min: u8) -> Result<Option<CompletedMarker>, Stuck> {
    let marker = p.start()?;
    let read = p.nested(at, Nesting::Expression, |inner| {
        inner.bump();
        binary(inner, min)
    })?;
    if read.is_some() {
        return Ok(Some(marker.complete(p, SyntaxKind::UnaryExpr)));
    }
    p.bump();
    Ok(Some(marker.complete(p, SyntaxKind::Error)))
}

/// A `postfix` [`postfix`] read.
pub(super) struct Postfix {
    /// Its node.
    pub(super) node: CompletedMarker,
    /// Whether its last suffix is a call: a statement without `=` must end in one
    /// (GRAMMAR.md §4).
    pub(super) ends_in_call: bool,
}

/// Reads a `postfix`: a primary value and its suffixes, `[n]`, `.name` and `(args)`, in one flat
/// node (GRAMMAR.md §4).
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn postfix(p: &mut Parser<'_>) -> Result<Option<Postfix>, Stuck> {
    let Some(base) = primary(p)? else {
        return Ok(None);
    };
    if !matches!(
        p.nth(0)?,
        Some(SyntaxKind::OpenBracket | SyntaxKind::Dot | SyntaxKind::OpenParen)
    ) {
        return Ok(Some(Postfix {
            node: base,
            ends_in_call: false,
        }));
    }
    let marker = base.precede(p)?;
    let mut last = None;
    loop {
        let suffix = match p.nth(0)? {
            Some(SyntaxKind::OpenBracket) => index(p)?,
            Some(SyntaxKind::Dot) => field(p)?,
            Some(SyntaxKind::OpenParen) => call(p)?,
            _ => break,
        };
        last = Some(suffix);
    }
    Ok(Some(Postfix {
        node: marker.complete(p, SyntaxKind::PostfixExpr),
        ends_in_call: last == Some(SyntaxKind::CallSuffix),
    }))
}

/// Reads an index suffix, `[n]`, in a level of nesting.
fn index(p: &mut Parser<'_>) -> Result<SyntaxKind, Stuck> {
    bracketed(p, SyntaxKind::IndexSuffix, |inner| {
        inner.bump();
        expr(inner)?;
        close(inner, SyntaxKind::CloseBracket)
    })
}

/// Reads a field suffix, `.name`. A field adds no level of nesting (GRAMMAR.md §7).
fn field(p: &mut Parser<'_>) -> Result<SyntaxKind, Stuck> {
    let marker = p.start()?;
    p.bump();
    if !p.eat(SyntaxKind::Ident)? {
        expected(p, Expected::Name)?;
    }
    marker.complete(p, SyntaxKind::FieldSuffix);
    Ok(SyntaxKind::FieldSuffix)
}

/// Reads a call suffix, `(args)`, in a level of nesting.
fn call(p: &mut Parser<'_>) -> Result<SyntaxKind, Stuck> {
    bracketed(p, SyntaxKind::CallSuffix, |inner| {
        inner.bump();
        list(inner, SyntaxKind::CloseParen, arg)
    })
}

/// Reads a bracket at the next token with `rule`, as a `kind` node in a level of nesting. Past the
/// limit the bracket is skipped whole, in an `Error` node. Returns the kind of node made.
pub(super) fn bracketed(
    p: &mut Parser<'_>,
    kind: SyntaxKind,
    rule: impl FnOnce(&mut Parser<'_>) -> Result<(), Stuck>,
) -> Result<SyntaxKind, Stuck> {
    let at = p.next_span()?;
    let marker = p.start()?;
    if p.nested(at, Nesting::Expression, rule)?.is_some() {
        marker.complete(p, kind);
        return Ok(kind);
    }
    marker.abandon(p);
    skip_bracket(p)?;
    Ok(SyntaxKind::Error)
}

/// Reads the items of a list after its opening bracket, separated by `,` with one allowed after
/// the last, up to and including `closing`. A broken item ends at the next `,` or at `closing`
/// (GRAMMAR.md §7, "Recovery", rule 2).
pub(super) fn list(
    p: &mut Parser<'_>,
    closing: SyntaxKind,
    mut item: impl FnMut(&mut Parser<'_>) -> Result<(), Stuck>,
) -> Result<(), Stuck> {
    loop {
        if p.at(closing)? || p.nth(0)?.is_none() {
            break;
        }
        item(p)?;
        match p.nth(0)? {
            Some(SyntaxKind::Comma) => p.bump(),
            Some(found) if found == closing => break,
            None => break,
            Some(_) => {
                expected(
                    p,
                    Expected::Separator {
                        bracket: bracket_of(closing),
                    },
                )?;
                skip_to_list_end(p)?;
                if !p.eat(SyntaxKind::Comma)? {
                    break;
                }
            }
        }
    }
    close(p, closing)
}

/// The kind of bracket `closing` closes, for an error.
fn bracket_of(closing: SyntaxKind) -> Bracket {
    if closing == SyntaxKind::CloseBracket {
        Bracket::Square
    } else {
        Bracket::Paren
    }
}

/// Takes the bracket `closing`, which the lexer guarantees, after skipping what comes before it.
fn close(p: &mut Parser<'_>, closing: SyntaxKind) -> Result<(), Stuck> {
    if !p.at(closing)? && p.nth(0)?.is_some() {
        // An interpolation's `}` has a kind of its own, with no fixed text.
        let written = closing.text().unwrap_or("}");
        expected(p, Expected::Token(written))?;
        skip_to_list_end(p)?;
    }
    p.eat(closing)?;
    Ok(())
}

/// Reads an `arg`: `name: value` or a value (GRAMMAR.md §4). It's named when a name, or a keyword
/// written as one, is followed by `:`. A name followed by `=`, as other languages write a named
/// argument, is reported and read as if `:` were there.
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn arg(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let marker = p.start()?;
    let from = p.position();
    match (p.nth(0)?, p.nth(1)?) {
        (Some(SyntaxKind::Ident), Some(SyntaxKind::Colon)) => {
            p.bump();
            p.bump();
        }
        (Some(SyntaxKind::Ident), Some(SyntaxKind::Equals)) => {
            p.bump();
            error_here(p, SyntaxErrorKind::NamedArgumentWithEquals)?;
            p.bump();
        }
        (Some(keyword), Some(SyntaxKind::Colon)) if is_keyword(keyword) => {
            error_here(p, SyntaxErrorKind::KeywordAsName { keyword })?;
            p.bump();
            p.bump();
        }
        _ => {}
    }
    expr(p)?;
    marker.complete_if_any(p, from, SyntaxKind::Arg);
    Ok(())
}

/// Reads a `primary` value (GRAMMAR.md §4): a literal, a text, a name or a value in brackets. A
/// token the lexer couldn't read stands for the value it was meant to be, in an `Error` node; the
/// lexer has reported it.
fn primary(p: &mut Parser<'_>) -> Result<Option<CompletedMarker>, Stuck> {
    let kind = match p.nth(0)? {
        Some(
            SyntaxKind::Number
            | SyntaxKind::Percent
            | SyntaxKind::Risk
            | SyntaxKind::Timeframe
            | SyntaxKind::Color
            | SyntaxKind::TrueKw
            | SyntaxKind::FalseKw
            | SyntaxKind::NaKw,
        ) => SyntaxKind::Literal,
        Some(SyntaxKind::Ident) => SyntaxKind::NameExpr,
        Some(SyntaxKind::Error) => SyntaxKind::Error,
        Some(SyntaxKind::TextStart) => return text(p).map(Some),
        Some(SyntaxKind::OpenParen) => return paren(p),
        Some(SyntaxKind::IfKw) => {
            // As in `1 + if a then b else c`: reported, then read as if in brackets.
            error_here(p, SyntaxErrorKind::IfExpressionInOperand)?;
            return if_expr(p);
        }
        _ => {
            expected(p, Expected::Value)?;
            return Ok(None);
        }
    };
    let marker = p.start()?;
    p.bump();
    Ok(Some(marker.complete(p, kind)))
}

/// Reads `(expr)`, in a level of nesting.
fn paren(p: &mut Parser<'_>) -> Result<Option<CompletedMarker>, Stuck> {
    let at = p.next_span()?;
    let marker = p.start()?;
    let read = p.nested(at, Nesting::Expression, |inner| {
        inner.bump();
        expr(inner)?;
        close(inner, SyntaxKind::CloseParen)
    })?;
    if read.is_some() {
        return Ok(Some(marker.complete(p, SyntaxKind::ParenExpr)));
    }
    marker.abandon(p);
    skip_bracket(p)?;
    Ok(None)
}

/// Reads a `TEXT` and its interpolations (GRAMMAR.md §2, "Text"). Each `{…}` is a level of
/// nesting, and holds an expression and its decimals.
///
/// # Errors
///
/// [`Stuck`], once the parser stops.
pub(super) fn text(p: &mut Parser<'_>) -> Result<CompletedMarker, Stuck> {
    let marker = p.start()?;
    p.bump();
    loop {
        match p.nth(0)? {
            Some(SyntaxKind::TextChunk) => p.bump(),
            Some(SyntaxKind::InterpolationOpen) => {
                bracketed(p, SyntaxKind::Interpolation, |inner| {
                    inner.bump();
                    expr(inner)?;
                    inner.eat(SyntaxKind::InterpolationFormat)?;
                    close(inner, SyntaxKind::InterpolationClose)
                })?;
            }
            Some(SyntaxKind::TextEnd) => {
                p.bump();
                break;
            }
            _ => break,
        }
    }
    Ok(marker.complete(p, SyntaxKind::Text))
}

/// Reads an `if` expression, `"if" expr "then" expr "else" expr`, with all its `else if`
/// branches, as one level of nesting (GRAMMAR.md §4 and §7). Past the limit nothing is read.
fn if_expr(p: &mut Parser<'_>) -> Result<Option<CompletedMarker>, Stuck> {
    let at = p.next_span()?;
    let marker = p.start()?;
    let read = p.nested(at, Nesting::Expression, if_expr_branches)?;
    if read.is_none() {
        marker.abandon(p);
        return Ok(None);
    }
    Ok(Some(marker.complete(p, SyntaxKind::IfExpr)))
}

/// Reads the branches of an `if` expression, from its `if`.
fn if_expr_branches(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let first = p.start()?;
    p.bump();
    if_expr_branch_rest(p)?;
    first.complete(p, SyntaxKind::IfExprBranch);
    loop {
        if !p.at(SyntaxKind::ElseKw)? {
            error_here(p, SyntaxErrorKind::MissingElse)?;
            return Ok(());
        }
        let branch = p.start()?;
        p.bump();
        if p.eat(SyntaxKind::IfKw)? {
            if_expr_branch_rest(p)?;
            branch.complete(p, SyntaxKind::IfExprBranch);
            continue;
        }
        expr(p)?;
        branch.complete(p, SyntaxKind::ElseExprBranch);
        p.read_final_else();
        return Ok(());
    }
}

/// Reads a branch's condition, `then` and value. A missing `then` is reported, and the value is
/// read as if it were there when one follows (GRAMMAR.md §7, "Recovery", rule 3).
fn if_expr_branch_rest(p: &mut Parser<'_>) -> Result<(), Stuck> {
    let condition = expr(p)?;
    if !p.eat(SyntaxKind::ThenKw)? {
        if condition.is_none() {
            return Ok(());
        }
        let Some(after) = p.last() else {
            return Ok(());
        };
        error_here(p, SyntaxErrorKind::MissingThen { after })?;
        if !p.at_value()? {
            return Ok(());
        }
    }
    expr(p)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::testing::check_parses;

    // GRAMMAR.md §4, "Expressions", and LANGUAGE.md §7: operators bind from `or`, the loosest, to
    // `-` and the suffixes, the tightest; operators of one precedence in a row are one flat chain.
    #[test]
    fn operators_bind_by_precedence() {
        check_parses(&[
            (
                "x = a or b and c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) or (BinaryExpr (NameExpr b) and (NameExpr c))))",
                &[],
            ),
            (
                "x = not a and b",
                "(AssignStmt (NameExpr x) = (BinaryExpr (UnaryExpr not (NameExpr a)) and (NameExpr b)))",
                &[],
            ),
            (
                "x = not a == b",
                "(AssignStmt (NameExpr x) = (UnaryExpr not (BinaryExpr (NameExpr a) == (NameExpr b))))",
                &[],
            ),
            (
                "x = a == b ?? c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) == (BinaryExpr (NameExpr b) ?? (NameExpr c))))",
                &[],
            ),
            (
                "x = a ?? b + c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) ?? (BinaryExpr (NameExpr b) + (NameExpr c))))",
                &[],
            ),
            (
                "x = a + b * c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) + (BinaryExpr (NameExpr b) * (NameExpr c))))",
                &[],
            ),
            (
                "x = a * b + c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (BinaryExpr (NameExpr a) * (NameExpr b)) + (NameExpr c)))",
                &[],
            ),
            (
                "x = -a * b",
                "(AssignStmt (NameExpr x) = (BinaryExpr (UnaryExpr - (NameExpr a)) * (NameExpr b)))",
                &[],
            ),
            (
                "x = -a[1]",
                "(AssignStmt (NameExpr x) = (UnaryExpr - (PostfixExpr (NameExpr a) (IndexSuffix [ (Literal 1) ]))))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4: `??` and the arithmetic operators group from the left, and operators of one
    // precedence in a row are one flat chain (ADR 0015, "The tree").
    #[test]
    fn chains_are_flat() {
        check_parses(&[
            (
                "x = a + b - c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) + (NameExpr b) - (NameExpr c)))",
                &[],
            ),
            (
                "x = a - b - c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) - (NameExpr b) - (NameExpr c)))",
                &[],
            ),
            (
                "x = a mod b / c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) mod (NameExpr b) / (NameExpr c)))",
                &[],
            ),
            (
                "x = a or b or c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) or (NameExpr b) or (NameExpr c)))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4: comparisons don't chain; a second one suggests `and`.
    #[test]
    fn comparisons() {
        check_parses(&[
            (
                "x = a < b",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) < (NameExpr b)))",
                &[],
            ),
            (
                "x = a <= b and a >= b and a > b and a != b",
                "(AssignStmt (NameExpr x) = (BinaryExpr (BinaryExpr (NameExpr a) <= (NameExpr b)) and (BinaryExpr (NameExpr a) >= (NameExpr b)) and (BinaryExpr (NameExpr a) > (NameExpr b)) and (BinaryExpr (NameExpr a) != (NameExpr b))))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, broken: a comparison of a comparison is reported at its operator, with the
    // two comparisons joined by `and` as the fix, and read as written.
    #[test]
    fn chained_comparisons() {
        check_parses(&[
            (
                "x = a < b < c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (BinaryExpr (NameExpr a) < (NameExpr b)) < (NameExpr c)))",
                &[("<", "comparisons don't chain; write `a < b and b < c`")],
            ),
            (
                "x = a < b is na",
                "(AssignStmt (NameExpr x) = (IsNaExpr (BinaryExpr (NameExpr a) < (NameExpr b)) is na))",
                &[("is", "comparisons don't chain; write `a < b and b is na`")],
            ),
            (
                "x = a is na == b",
                "(AssignStmt (NameExpr x) = (BinaryExpr (IsNaExpr (NameExpr a) is na) == (NameExpr b)))",
                &[("==", "comparisons don't chain; write `a is na and a == b`")],
            ),
            (
                "x = a == b == c == d",
                "(AssignStmt (NameExpr x) = (BinaryExpr (BinaryExpr (BinaryExpr (NameExpr a) == (NameExpr b)) == (NameExpr c)) == (NameExpr d)))",
                &[("==", "comparisons don't chain; write `a == b and b == c`")],
            ),
            (
                "x = a < b <",
                "(AssignStmt (NameExpr x) = (BinaryExpr (BinaryExpr (NameExpr a) < (NameExpr b)) <))",
                &[(
                    "",
                    "expected a value after `<`, found the end of the script",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §4, `comparison`: `is na` and `is not na`, and `is` before anything else.
    #[test]
    fn is_na() {
        check_parses(&[
            (
                "x = a is na",
                "(AssignStmt (NameExpr x) = (IsNaExpr (NameExpr a) is na))",
                &[],
            ),
            (
                "x = a is not na",
                "(AssignStmt (NameExpr x) = (IsNaExpr (NameExpr a) is not na))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, `comparison`, broken: `is` or `is not` before anything but `na` is reported,
    // with `==` or `!=` as the fix, and a value after it read as the operand meant, so the rest of
    // the statement reads as written.
    #[test]
    fn broken_is_na() {
        check_parses(&[
            (
                "x = a is 5",
                "(AssignStmt (NameExpr x) = (IsNaExpr (NameExpr a) is (Literal 5)))",
                &[(
                    "5",
                    "`is` only checks for `na`, as in `x is na`; write `==` to compare two values",
                )],
            ),
            (
                "x = a is not 5 + 1",
                "(AssignStmt (NameExpr x) = (IsNaExpr (NameExpr a) is not (BinaryExpr (Literal 5) + (Literal 1))))",
                &[(
                    "5",
                    "`is not` only checks for `na`, as in `x is not na`; write `!=` to compare two values",
                )],
            ),
            (
                "x = a is not",
                "(AssignStmt (NameExpr x) = (IsNaExpr (NameExpr a) is not))",
                &[(
                    "",
                    "`is not` only checks for `na`, as in `x is not na`; write `!=` to compare two values",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §4, `unary` and `not_expr`: `-` before a value, `not` before a comparison.
    #[test]
    fn unary_operators() {
        check_parses(&[
            (
                "x = -5",
                "(AssignStmt (NameExpr x) = (UnaryExpr - (Literal 5)))",
                &[],
            ),
            (
                "x = - -a",
                "(AssignStmt (NameExpr x) = (UnaryExpr - (UnaryExpr - (NameExpr a))))",
                &[],
            ),
            (
                "x = not not a",
                "(AssignStmt (NameExpr x) = (UnaryExpr not (UnaryExpr not (NameExpr a))))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, `unary` and `not_expr`, broken: a `not` where only a tighter operand goes is
    // reported and read as written, and `!` reads as `not` with the lexer's one error.
    #[test]
    fn broken_unary_operators() {
        check_parses(&[
            (
                "x = -not a",
                "(AssignStmt (NameExpr x) = (UnaryExpr - (UnaryExpr not (NameExpr a))))",
                &[("not", "expected a value after `-`, found `not`")],
            ),
            (
                "x = a == not b",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) == (UnaryExpr not (NameExpr b))))",
                &[("not", "expected a value after `==`, found `not`")],
            ),
            (
                "x = !a",
                "(AssignStmt (NameExpr x) = (UnaryExpr ! (NameExpr a)))",
                &[("!", "write `not` instead of `!`")],
            ),
        ]);
    }

    // GRAMMAR.md §4, `postfix`: fields, indexes and calls in one flat node; a word after `.` is a
    // name, keywords included.
    #[test]
    fn suffixes() {
        check_parses(&[
            (
                "x = a.b.c(1)[2].d",
                "(AssignStmt (NameExpr x) = (PostfixExpr (NameExpr a) (FieldSuffix . b) (FieldSuffix . c) (CallSuffix ( (Arg (Literal 1)) )) (IndexSuffix [ (Literal 2) ]) (FieldSuffix . d)))",
                &[],
            ),
            (
                "x = f()()",
                "(AssignStmt (NameExpr x) = (PostfixExpr (NameExpr f) (CallSuffix ( )) (CallSuffix ( ))))",
                &[],
            ),
            (
                "x = lv.select(1)",
                "(AssignStmt (NameExpr x) = (PostfixExpr (NameExpr lv) (FieldSuffix . select) (CallSuffix ( (Arg (Literal 1)) ))))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, `postfix`, broken: a missing field name or index is reported, and anything
    // else in an index skipped to its `]`.
    #[test]
    fn broken_suffixes() {
        check_parses(&[
            (
                "x = a.",
                "(AssignStmt (NameExpr x) = (PostfixExpr (NameExpr a) (FieldSuffix .)))",
                &[("", "expected a name after `.`, found the end of the script")],
            ),
            (
                "x = a[]",
                "(AssignStmt (NameExpr x) = (PostfixExpr (NameExpr a) (IndexSuffix [ ])))",
                &[("]", "expected a value after `[`, found `]`")],
            ),
            (
                "x = a[1 2]",
                "(AssignStmt (NameExpr x) = (PostfixExpr (NameExpr a) (IndexSuffix [ (Literal 1) (Error 2) ])))",
                &[("2", "expected `]` after `1`, found `2`")],
            ),
        ]);
    }

    // GRAMMAR.md §4, `args`: positional and named arguments, a `,` after the last; a broken
    // argument ends at the next `,` (GRAMMAR.md §7, "Recovery", rule 2).
    #[test]
    fn arguments() {
        check_parses(&[
            (
                r#"plot(r, "RSI", color: up, width: 2)"#,
                r#"(ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr r)) , (Arg (Text " RSI ")) , (Arg color : (NameExpr up)) , (Arg width : (Literal 2)) ))))"#,
                &[],
            ),
            (
                "f(a,)",
                "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( (Arg (NameExpr a)) , ))))",
                &[],
            ),
            (
                "f(a, b: 1,)",
                "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( (Arg (NameExpr a)) , (Arg b : (Literal 1)) , ))))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, `args`, broken: a missing value or `,` is reported and the argument skipped to
    // the next `,` or the `)` (GRAMMAR.md §7, "Recovery", rule 2). A keyword as an argument's name
    // is reported and read as the name, and `name = value` as `name: value`, so only the first
    // of several is reported.
    #[test]
    fn broken_arguments() {
        check_parses(&[
            (
                "f(,)",
                "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( , ))))",
                &[(",", "expected a value after `(`, found `,`")],
            ),
            (
                "f(a b, c)",
                "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( (Arg (NameExpr a)) (Error b) , (Arg (NameExpr c)) ))))",
                &[("b", "expected `,` or `)` after `a`, found `b`")],
            ),
            (
                "f(in: 1)",
                "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( (Arg in : (Literal 1)) ))))",
                &[(
                    "in",
                    "`in` is a keyword, so it can't be a name; pick another name",
                )],
            ),
            (
                "f(1: 2)",
                "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( (Arg (Literal 1)) (Error : 2) ))))",
                &[(":", "expected `,` or `)` after `1`, found `:`")],
            ),
            (
                "f(a: )",
                "(ExprStmt (PostfixExpr (NameExpr f) (CallSuffix ( (Arg a :) ))))",
                &[(")", "expected a value after `:`, found `)`")],
            ),
            (
                r#"plot(rsi, title="RSI", color=color.purple)"#,
                r#"(ExprStmt (PostfixExpr (NameExpr plot) (CallSuffix ( (Arg (NameExpr rsi)) , (Arg title = (Text " RSI ")) , (Arg color = (PostfixExpr (NameExpr color) (FieldSuffix . purple))) ))))"#,
                &[(
                    "=",
                    r#"a named argument is written `name: value`, as in `title: "RSI"`"#,
                )],
            ),
        ]);
    }

    // GRAMMAR.md §4: an `if` expression needs `then` and `else`; its `else if` branches are one
    // node, and its `else` reaches as far as it can.
    #[test]
    fn if_expressions() {
        check_parses(&[
            (
                "x = if a then b else c",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (NameExpr a) then (NameExpr b)) (ElseExprBranch else (NameExpr c))))",
                &[],
            ),
            (
                "x = if a then b else if c then d else e",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (NameExpr a) then (NameExpr b)) (IfExprBranch else if (NameExpr c) then (NameExpr d)) (ElseExprBranch else (NameExpr e))))",
                &[],
            ),
            (
                "x = if a then b else c + 1",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (NameExpr a) then (NameExpr b)) (ElseExprBranch else (BinaryExpr (NameExpr c) + (Literal 1)))))",
                &[],
            ),
            (
                "x = if a then if b then c else d else e",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (NameExpr a) then (IfExpr (IfExprBranch if (NameExpr b) then (NameExpr c)) (ElseExprBranch else (NameExpr d)))) (ElseExprBranch else (NameExpr e))))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, broken: a missing `then` is reported and the value after the condition read
    // as if it were there (GRAMMAR.md §7, "Recovery", rule 3); a missing `else` or condition is
    // reported. An `if` expression where an operand goes is reported and read as if in brackets.
    #[test]
    fn broken_if_expressions() {
        check_parses(&[
            (
                "x = if 1.5h b else c",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (Error 1.5h) (NameExpr b)) (ElseExprBranch else (NameExpr c))))",
                &[("1.5h", "timeframes are whole numbers; write `90m`")],
            ),
            (
                "x = if a b else c",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (NameExpr a) (NameExpr b)) (ElseExprBranch else (NameExpr c))))",
                &[("b", "an `if` expression needs `then`; add `then` after `a`")],
            ),
            (
                "x = if a then b",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (NameExpr a) then (NameExpr b))))",
                &[(
                    "",
                    "an `if` expression needs `else`, so it has a value on every bar; add `else` and a value, such as `else na`",
                )],
            ),
            (
                "x = if a then b else if c then d",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (NameExpr a) then (NameExpr b)) (IfExprBranch else if (NameExpr c) then (NameExpr d))))",
                &[(
                    "",
                    "an `if` expression needs `else`, so it has a value on every bar; add `else` and a value, such as `else na`",
                )],
            ),
            (
                "x = if a else c",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if (NameExpr a)) (ElseExprBranch else (NameExpr c))))",
                &[(
                    "else",
                    "an `if` expression needs `then`; add `then` after `a`",
                )],
            ),
            (
                "x = if then b else c",
                "(AssignStmt (NameExpr x) = (IfExpr (IfExprBranch if then (NameExpr b)) (ElseExprBranch else (NameExpr c))))",
                &[("then", "expected a value after `if`, found `then`")],
            ),
            (
                "x = 1 + if a then b else c",
                "(AssignStmt (NameExpr x) = (BinaryExpr (Literal 1) + (IfExpr (IfExprBranch if (NameExpr a) then (NameExpr b)) (ElseExprBranch else (NameExpr c)))))",
                &[(
                    "if",
                    "an `if` expression inside an operator goes in brackets, as in `1 + (if a then b else c)`",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §7, "Messages": `=` where `==` goes, and other languages' operators, each one
    // error, with the rest read as written.
    #[test]
    fn mistaken_operators() {
        check_parses(&[
            (
                "x = a = b",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) = (NameExpr b)))",
                &[("=", "`=` assigns a value; write `==` to compare")],
            ),
            (
                "x = a && b",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) && (NameExpr b)))",
                &[("&&", "write `and` instead of `&&`")],
            ),
            (
                "x = a || b",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) || (NameExpr b)))",
                &[("||", "write `or` instead of `||`")],
            ),
            (
                "x = 5 % 2",
                "(AssignStmt (NameExpr x) = (BinaryExpr (Literal 5) % (Literal 2)))",
                &[(
                    "%",
                    "`%` only makes fractions such as `25%`; write `x mod 2` for the remainder",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §4, `primary`: literals, names and brackets; anything else where a value goes is an
    // error.
    #[test]
    fn primary_values() {
        check_parses(&[
            (
                r#"x = f(14, 25%, 3R, 4h, #7c5cff, true, false, na, "t")"#,
                r#"(AssignStmt (NameExpr x) = (PostfixExpr (NameExpr f) (CallSuffix ( (Arg (Literal 14)) , (Arg (Literal 25%)) , (Arg (Literal 3R)) , (Arg (Literal 4h)) , (Arg (Literal #7c5cff)) , (Arg (Literal true)) , (Arg (Literal false)) , (Arg (Literal na)) , (Arg (Text " t ")) ))))"#,
                &[],
            ),
            (
                "x = (a)",
                "(AssignStmt (NameExpr x) = (ParenExpr ( (NameExpr a) )))",
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §4, `primary`, broken: anything else where a value goes is reported, and skipped
    // to the end of the statement; a token the lexer couldn't read stands for the value it was
    // meant to be, with the lexer's one error.
    #[test]
    fn broken_primary_values() {
        check_parses(&[
            (
                "x = (a b)",
                "(AssignStmt (NameExpr x) = (ParenExpr ( (NameExpr a) (Error b) )))",
                &[("b", "expected `)` after `a`, found `b`")],
            ),
            (
                "x = ()",
                "(AssignStmt (NameExpr x) = (ParenExpr ( )))",
                &[(")", "expected a value after `(`, found `)`")],
            ),
            (
                "x = [1, 2]",
                "(AssignStmt (NameExpr x) = (Error [ 1 , 2 ]))",
                &[("[", "expected a value after `=`, found `[`")],
            ),
            (
                "x = 1.5h",
                "(AssignStmt (NameExpr x) = (Error 1.5h))",
                &[("1.5h", "timeframes are whole numbers; write `90m`")],
            ),
            (
                "x = a +",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) +))",
                &[(
                    "",
                    "expected a value after `+`, found the end of the script",
                )],
            ),
            (
                "x = a +\n",
                "(AssignStmt (NameExpr x) = (BinaryExpr (NameExpr a) +))",
                &[(
                    "",
                    "expected a value after `+`, found the end of the script",
                )],
            ),
        ]);
    }

    // GRAMMAR.md §2, "Text": each `{…}` holds an expression and its decimals.
    #[test]
    fn interpolations() {
        check_parses(&[
            (
                r#"x = "RSI {r:1} on {tf}""#,
                r#"(AssignStmt (NameExpr x) = (Text " RSI  (Interpolation { (NameExpr r) :1 })  on  (Interpolation { (NameExpr tf) }) "))"#,
                &[],
            ),
            (
                r#"x = "{f(a: 1):2}""#,
                r#"(AssignStmt (NameExpr x) = (Text " (Interpolation { (PostfixExpr (NameExpr f) (CallSuffix ( (Arg a : (Literal 1)) ))) :2 }) "))"#,
                &[],
            ),
            (
                r#"x = "a {{b}} c""#,
                r#"(AssignStmt (NameExpr x) = (Text " a {{b}} c "))"#,
                &[],
            ),
        ]);
    }

    // GRAMMAR.md §2, "Text", broken: an empty `{}` is reported, and anything after the expression
    // skipped to its `}`.
    #[test]
    fn broken_interpolations() {
        check_parses(&[
            (
                r#"x = "a {} b""#,
                r#"(AssignStmt (NameExpr x) = (Text " a  (Interpolation { })  b "))"#,
                &[("}", "expected a value after `{`, found `}`")],
            ),
            (
                r#"x = "a {b c} d""#,
                r#"(AssignStmt (NameExpr x) = (Text " a  (Interpolation { (NameExpr b) (Error c) })  d "))"#,
                &[("c", "expected `}` after `b`, found `c`")],
            ),
        ]);
    }
}
