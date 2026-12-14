//! Decides which line ends end a statement (GRAMMAR.md §2, "Spaces, comments and line ends").
//!
//! A run of line ends, with the blank and comment-only lines between them, ends a statement unless
//! one of four rules drops it. Where it does end one, its first `LineEnd` becomes a `Newline`, the
//! grammar's `NL`, and the others stay trivia. Brackets are already closed (GRAMMAR.md §7), so the
//! line end before a `let` that closed a `(` is outside the brackets.

use alloc::vec::Vec;

use crate::token::{SyntaxKind, Token};

/// Rule 3: tokens that can't end a statement, so a line end after one continues it.
const CANNOT_END: [SyntaxKind; 30] = [
    SyntaxKind::Comma,
    SyntaxKind::OpenParen,
    SyntaxKind::OpenBracket,
    SyntaxKind::OpenBrace,
    SyntaxKind::Equals,
    SyntaxKind::PlusEquals,
    SyntaxKind::MinusEquals,
    SyntaxKind::StarEquals,
    SyntaxKind::SlashEquals,
    SyntaxKind::Colon,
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
    SyntaxKind::AndKw,
    SyntaxKind::OrKw,
    SyntaxKind::NotKw,
    SyntaxKind::ThenKw,
    SyntaxKind::ElseKw,
    SyntaxKind::DotDot,
    SyntaxKind::DotDotEquals,
];

/// Rule 4: tokens that can't start a statement, so a line end before one continues the statement.
const CANNOT_START: [SyntaxKind; 5] = [
    SyntaxKind::CloseBrace,
    SyntaxKind::ThenKw,
    SyntaxKind::ElseKw,
    SyntaxKind::AndKw,
    SyntaxKind::OrKw,
];

/// Turns the first line end of each run that ends a statement into a `Newline`.
pub(super) fn mark_statement_ends(tokens: &mut [Token]) {
    // Every bracket is matched by now, so this stack mirrors the tokens' nesting exactly.
    let mut open: Vec<SyntaxKind> = Vec::new();
    let mut previous: Option<SyntaxKind> = None;
    // The first line end of the current run, if rules 1 to 3 keep it. Rule 4 needs the token
    // after the run, so the decision waits for it.
    let mut candidate: Option<usize> = None;
    let mut run_started = false;
    for index in 0..tokens.len() {
        let Some(&Token { kind, .. }) = tokens.get(index) else {
            break;
        };
        if kind == SyntaxKind::LineEnd && !run_started {
            run_started = true;
            candidate = ends_statement(previous, open.last().copied()).then_some(index);
        }
        if kind.is_trivia() {
            continue;
        }
        if CANNOT_START.contains(&kind) {
            candidate = None;
        }
        mark(tokens, candidate.take());
        run_started = false;
        previous = Some(kind);
        track_brackets(&mut open, kind);
    }
    mark(tokens, candidate);
}

/// Rules 1 to 3: whether a line end after `previous`, inside the innermost bracket `innermost`,
/// may end a statement.
fn ends_statement(previous: Option<SyntaxKind>, innermost: Option<SyntaxKind>) -> bool {
    let Some(previous_kind) = previous else {
        // Rule 1: at the start of the file.
        return false;
    };
    // Rule 2: inside `( )` and `[ ]`, at any depth. Inside a block, statements end as usual.
    let in_brackets = matches!(
        innermost,
        Some(SyntaxKind::OpenParen | SyntaxKind::OpenBracket)
    );
    !in_brackets && !CANNOT_END.contains(&previous_kind)
}

fn mark(tokens: &mut [Token], line_end: Option<usize>) {
    if let Some(token) = line_end.and_then(|index| tokens.get_mut(index)) {
        token.kind = SyntaxKind::Newline;
    }
}

fn track_brackets(open: &mut Vec<SyntaxKind>, kind: SyntaxKind) {
    const OPENING: [SyntaxKind; 4] = [
        SyntaxKind::OpenParen,
        SyntaxKind::OpenBracket,
        SyntaxKind::OpenBrace,
        SyntaxKind::InterpolationOpen,
    ];
    const CLOSING: [SyntaxKind; 4] = [
        SyntaxKind::CloseParen,
        SyntaxKind::CloseBracket,
        SyntaxKind::CloseBrace,
        SyntaxKind::InterpolationClose,
    ];
    if OPENING.contains(&kind) {
        open.push(kind);
    } else if CLOSING.contains(&kind) {
        open.pop();
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec::Vec;

    use crate::lexer::lex;
    use crate::token::SyntaxKind as K;

    /// The significant tokens of `code` after the version line, with each `NL` shown as `;`.
    fn statements(code: &str) -> String {
        let source = alloc::format!("chartscript 1\n{code}");
        let lexed = lex(&source).unwrap();
        let texts: Vec<&str> = lexed
            .tokens
            .iter()
            .filter(|token| !token.kind.is_trivia())
            .skip(3)
            .map(|token| {
                if token.kind == K::Newline {
                    ";"
                } else {
                    token.span.text(&source)
                }
            })
            .collect();
        texts.join(" ")
    }

    // GRAMMAR.md §2: a line end ends a statement, and a run of them, with blank and comment-only
    // lines, is one `NL`.
    #[test]
    fn a_run_of_line_ends_is_one_newline() {
        assert_eq!(statements("a = 1\nb = 2"), "a = 1 ; b = 2", "one line end");
        assert_eq!(
            statements("a = 1\n\n  // c\r\n\nb = 2\n"),
            "a = 1 ; b = 2 ;",
            "a run"
        );
        let source = "chartscript 1\na\n\nb";
        let lexed = lex(source).unwrap();
        let line_ends: Vec<(K, u32)> = lexed
            .tokens
            .iter()
            .filter(|token| matches!(token.kind, K::Newline | K::LineEnd))
            .map(|token| (token.kind, token.span.start))
            .collect();
        assert_eq!(
            line_ends,
            [(K::Newline, 13), (K::Newline, 15), (K::LineEnd, 16)],
            "the first of the run"
        );
    }

    // GRAMMAR.md §2, rule 1: the lexer drops an `NL` at the start of the file.
    #[test]
    fn no_newline_at_the_start() {
        let lexed = lex("\n\n// top\nchartscript 1").unwrap();
        assert!(
            lexed.tokens.iter().all(|token| token.kind != K::Newline),
            "no NL before the first token"
        );
    }

    // GRAMMAR.md §2, rule 2: inside `( )` and `[ ]`, at any depth, but not inside a block.
    #[test]
    fn no_newline_inside_brackets() {
        assert_eq!(statements("f(a\n, b\n)"), "f ( a , b )", "inside ( )");
        assert_eq!(statements("x[\n1\n]"), "x [ 1 ]", "inside [ ]");
        assert_eq!(statements("f(g(\na\n))"), "f ( g ( a ) )", "nested");
        assert_eq!(
            statements("if a {\nx = 1\ny = 2\n}"),
            "if a { x = 1 ; y = 2 }",
            "a block is not brackets"
        );
        assert_eq!(
            statements("f(a)\nb"),
            "f ( a ) ; b",
            "after the brackets close"
        );
    }

    // GRAMMAR.md §2, rule 3: after a token that can't end a statement.
    #[test]
    fn no_newline_after_a_token_that_cannot_end_a_statement() {
        let continuing = [
            ",", "(", "[", "{", "=", "+=", "-=", "*=", "/=", ":", "+", "-", "*", "/", "mod", "??",
            "==", "!=", "<", "<=", ">", ">=", "is", "and", "or", "not", "then", "else", "..",
            "..=",
        ];
        for token in continuing {
            let code = alloc::format!("a {token}\nb");
            let found = statements(&code);
            assert!(!found.contains(';'), "{token} continues the line: {found}");
        }
        for token in ["a", "1", ")", "]", "}", "\"t\"", "na", "true", "x.if"] {
            let code = alloc::format!("{token}\nb");
            let found = statements(&code);
            assert!(found.contains(';'), "{token} can end a statement: {found}");
        }
    }

    // GRAMMAR.md §2, rule 4: before a token that can't start a statement.
    #[test]
    fn no_newline_before_a_token_that_cannot_start_a_statement() {
        for token in ["}", "then", "else", "and", "or"] {
            let code = alloc::format!("if x {{ a\n\n  // c\n{token}");
            let found = statements(&code);
            assert!(
                !found.contains(';'),
                "{token} continues the line before: {found}"
            );
        }
        assert_eq!(
            statements("a\n-b"),
            "a ; - b",
            "a line that starts with `-` is a new statement"
        );
        assert_eq!(
            statements("a\nnot b"),
            "a ; not b",
            "and so is one that starts with `not`"
        );
    }

    // GRAMMAR.md §6: the awkward spots from the examples.
    #[test]
    fn the_grammar_examples() {
        let code = "plot(r, \"RSI\",\n     color: if r > upper then down\n            else if r < lower then up\n            else muted)\n\nif close > open {\n    streak = streak[1] + 1\n}\nelse {\n    streak = 0\n}";
        let expected = "plot ( r , \" RSI \" , color : if r > upper then down else if r < lower then up else muted ) ; if close > open { streak = streak [ 1 ] + 1 } else { streak = 0 }";
        assert_eq!(statements(code), expected, "GRAMMAR.md §6");
    }

    // GRAMMAR.md §2 and §7: the line end after a bracket the lexer closed ends the statement.
    #[test]
    fn a_closed_bracket_ends_the_statement() {
        assert_eq!(
            statements("plot(r,\nlet x = 1"),
            "plot ( r ,  ; let x = 1",
            "after the empty `)`"
        );
        let version_line = lex("chartscript 1\nx").unwrap();
        assert_eq!(
            version_line.tokens[3].kind,
            K::Newline,
            "the version line ends with NL"
        );
    }
}
