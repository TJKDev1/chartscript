//! Closes brackets left open, so a missing `)` ends its own statement instead of swallowing the
//! rest of the script (GRAMMAR.md §7, "Recovery").
//!
//! An open `(` or `[` is closed before a `}` that closes a `{` outside it, before a line that
//! starts with a word that can't appear inside brackets, and at the end of the `{…}` in text it was
//! opened in. Every bracket still open at the end of the script is closed there, `{` included.
//! A closing bracket is added as an empty token right after the last token before that place, and
//! an error points at the opening one. A closing bracket with nothing to close becomes an `Error`
//! token.
//!
//! Each token costs a fixed number of steps, plus one for each bracket it closes, so a script of
//! many brackets that close nothing can't make this quadratic.

use alloc::vec::Vec;

use crate::errors::{Bracket, SyntaxError, SyntaxErrorKind};
use crate::span::Span;
use crate::token::{SyntaxKind, Token};
use crate::work::count_steps;

/// The first words of a line that close the `(` and `[` still open: none of them can appear
/// inside brackets in a valid script, so valid scripts are unaffected.
const STATEMENT_WORDS: [SyntaxKind; 10] = [
    SyntaxKind::LetKw,
    SyntaxKind::StateKw,
    SyntaxKind::InputKw,
    SyntaxKind::GroupKw,
    SyntaxKind::FnKw,
    SyntaxKind::ExportKw,
    SyntaxKind::UseKw,
    SyntaxKind::WhenKw,
    SyntaxKind::ForKw,
    SyntaxKind::ReturnKw,
];

/// The brackets that have a [`Bracket`] for their errors. An interpolation's `{` has none: the
/// lexer always closes it itself.
const BRACKETS: [(SyntaxKind, Bracket); 3] = [
    (SyntaxKind::OpenParen, Bracket::Paren),
    (SyntaxKind::OpenBracket, Bracket::Square),
    (SyntaxKind::OpenBrace, Bracket::Brace),
];

/// Returns the tokens with the missing closing brackets added, and adds an error for each.
pub(super) fn close_brackets(tokens: Vec<Token>, errors: &mut Vec<SyntaxError>) -> Vec<Token> {
    let mut closer = Closer::new(tokens.len(), errors);
    for token in tokens {
        closer.take(token);
    }
    closer.finish()
}

/// A bracket that's open, and how many `(` and `[` are open in the `{…}` it's in, counting itself.
#[derive(Clone, Copy, Debug)]
struct Open {
    /// The opening token's kind: `(`, `[`, `{` or an interpolation's `{`.
    kind: SyntaxKind,
    span: Span,
    /// The `(` open in the innermost `{` or `{…}` in text, up to and including this one.
    parens: usize,
    /// The `[` open there, likewise.
    squares: usize,
}

/// The brackets open at some point, innermost last.
///
/// A `)` or `]` closes only within the innermost `{` or `{…}` in text, and a `}` closes that one,
/// so it's enough to know which that is and how many of each bracket are open inside it. Every
/// entry carries those counts for its own `{…}`, so each answer reads only the innermost entry.
/// `steps` counts every entry read or written, for the tests' bound on the work.
#[derive(Default)]
struct OpenBrackets {
    stack: Vec<Open>,
    steps: usize,
}

impl OpenBrackets {
    fn push(&mut self, kind: SyntaxKind, span: Span) {
        // A block starts its own counts. A bracket adds to those of the block it's in, which the
        // innermost entry carries, unless that entry is the block's own opener.
        let (parens, squares) = match self.innermost() {
            Some(inner) if !starts_block(kind) && !starts_block(inner.kind) => {
                (inner.parens, inner.squares)
            }
            Some(_) | None => (0, 0),
        };
        let one_if = |wanted| usize::from(kind == wanted);
        self.step();
        self.stack.push(Open {
            kind,
            span,
            parens: parens.saturating_add(one_if(SyntaxKind::OpenParen)),
            squares: squares.saturating_add(one_if(SyntaxKind::OpenBracket)),
        });
    }

    fn pop(&mut self) -> Option<Open> {
        self.step();
        self.stack.pop()
    }

    fn innermost(&mut self) -> Option<Open> {
        self.step();
        self.stack.last().copied()
    }

    /// Whether a closing token for an opening `kind` has one to close: for a `)` or `]`, one of
    /// its kind in the innermost `{…}`, and for a `}`, that `{…}` itself.
    fn can_close(&mut self, kind: SyntaxKind) -> bool {
        let Some(inner) = self.innermost() else {
            return false;
        };
        if kind == SyntaxKind::OpenParen {
            return inner.parens > 0;
        }
        if kind == SyntaxKind::OpenBracket {
            return inner.squares > 0;
        }
        // The `{` or `{…}` that holds the innermost `(` and `[` sits just below them.
        let inside = inner.parens.saturating_add(inner.squares);
        let below = self.stack.len().saturating_sub(1).checked_sub(inside);
        self.step();
        below
            .and_then(|index| self.stack.get(index))
            .map(|open| open.kind)
            == Some(kind)
    }

    fn step(&mut self) {
        count_steps(1);
        self.steps = self.steps.saturating_add(1);
    }
}

/// Whether a bracket of this kind starts a block of its own, inside which a `)` or `]` doesn't
/// look outside: a `{`, or a `{…}` in text.
fn starts_block(kind: SyntaxKind) -> bool {
    kind == SyntaxKind::OpenBrace || kind == SyntaxKind::InterpolationOpen
}

struct Closer<'a> {
    tokens: Vec<Token>,
    /// Trivia after the last significant token, held back so closing brackets go before it.
    trivia: Vec<Token>,
    open: OpenBrackets,
    /// The last significant token, which closing brackets go after.
    last: Option<Token>,
    /// Where the last text started, so a message can show the whole text.
    text_start: u32,
    /// Whether a line end came after the last significant token.
    at_line_start: bool,
    errors: &'a mut Vec<SyntaxError>,
}

impl<'a> Closer<'a> {
    fn new(tokens: usize, errors: &'a mut Vec<SyntaxError>) -> Self {
        Self {
            // Most scripts close every bracket, and those that don't need a few more tokens.
            tokens: Vec::with_capacity(tokens),
            trivia: Vec::new(),
            open: OpenBrackets::default(),
            last: None,
            text_start: 0,
            at_line_start: false,
            errors,
        }
    }

    fn take(&mut self, token: Token) {
        count_steps(1);
        if token.kind.is_trivia() {
            self.at_line_start |= token.kind == SyntaxKind::LineEnd;
            self.trivia.push(token);
            return;
        }
        if self.at_line_start && STATEMENT_WORDS.contains(&token.kind) {
            self.close_while(|kind| !starts_block(kind));
        }
        self.at_line_start = false;
        let kept = if token.kind.closing_bracket().is_some() {
            self.open.push(token.kind, token.span);
            token
        } else if let Some(opening) = token.kind.opening_bracket() {
            self.close(opening, token)
        } else {
            token
        };
        if kept.kind == SyntaxKind::TextStart {
            self.text_start = kept.span.start;
        }
        self.tokens.append(&mut self.trivia);
        self.tokens.push(kept);
        self.last = Some(kept);
    }

    /// Closes the bracket `token` closes, which opened with `opening`, after closing what's open
    /// inside it. With none to close, `token` becomes an `Error` token.
    fn close(&mut self, opening: SyntaxKind, token: Token) -> Token {
        if !self.open.can_close(opening) {
            // The lexer adds every interpolation's `}` itself, so that one always has its `{`.
            if let Some(bracket) = bracket(opening) {
                self.errors.push(SyntaxError {
                    span: token.span,
                    kind: SyntaxErrorKind::BracketNotOpened { bracket },
                });
                return Token {
                    kind: SyntaxKind::Error,
                    span: token.span,
                };
            }
            return token;
        }
        self.close_while(|kind| kind != opening);
        self.open.pop();
        token
    }

    /// Closes the innermost open brackets while `inside` accepts their kind. It never closes an
    /// interpolation's `{`, which the lexer closes itself.
    fn close_while(&mut self, inside: impl Fn(SyntaxKind) -> bool) {
        while let Some(innermost) = self.open.innermost() {
            if bracket(innermost.kind).is_none() || !inside(innermost.kind) {
                return;
            }
            // Close what `pop` returns, so the loop ends with the stack.
            let Some(open) = self.open.pop() else {
                return;
            };
            if let Some(bracket) = bracket(open.kind) {
                self.add_closing(open.kind, bracket, open.span);
            }
        }
    }

    /// Adds the closing bracket for the opening one of `kind` at `span`, right after the last
    /// significant token.
    fn add_closing(&mut self, kind: SyntaxKind, bracket: Bracket, span: Span) {
        let at = self.last.map_or(0, |last| last.span.end);
        self.tokens.push(Token {
            kind: kind.closing_bracket().unwrap_or(SyntaxKind::Error),
            span: Span::new(at, at),
        });
        self.errors.push(SyntaxError {
            span,
            kind: SyntaxErrorKind::BracketNotClosed {
                bracket,
                after: self.last_span(),
            },
        });
    }

    /// The last significant token, or the whole text if it ends one, as in "add `)` after
    /// `\"RSI\"`".
    fn last_span(&self) -> Span {
        let Some(last) = self.last else {
            return Span::new(0, 0);
        };
        let start = if last.kind == SyntaxKind::TextEnd {
            self.text_start
        } else {
            last.span.start
        };
        Span::new(start, last.span.end)
    }

    fn finish(mut self) -> Vec<Token> {
        self.close_while(|_| true);
        self.tokens.append(&mut self.trivia);
        self.tokens
    }
}

/// The [`Bracket`] that names an opening bracket of `kind` in errors.
fn bracket(kind: SyntaxKind) -> Option<Bracket> {
    BRACKETS
        .iter()
        .find(|(open, _)| *open == kind)
        .map(|(_, bracket)| *bracket)
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec::Vec;

    use super::Closer;
    use crate::errors::{SyntaxError, SyntaxErrorKind};
    use crate::lexer::{Lexer, lex};
    use crate::span::Span;
    use crate::testing::{failures, owned, script, shape, tokens_after_version_line};
    use crate::token::SyntaxKind as K;

    // GRAMMAR.md §7, "Messages": a `(` that a line starting with `let` closes.
    #[test]
    fn a_line_starting_with_let_closes_a_paren() {
        let code = "plot(r, \"RSI\"\nlet x = 1";
        assert_eq!(
            failures(code),
            owned(&[("(", "this `(` is never closed; add `)` after `\"RSI\"`")]),
            "the message"
        );
        assert_eq!(
            shape(code),
            "plot ( r , \" RSI \" <)> ; let x = 1",
            "the `)` goes after the text"
        );
    }

    // GRAMMAR.md §7, "Recovery": each word that starts a line closes brackets, and other words
    // don't.
    #[test]
    fn statement_words_close_brackets() {
        for word in [
            "let", "state", "input", "group", "fn", "export", "use", "when", "for", "return",
        ] {
            let code = alloc::format!("f(a,\n  // a comment\n  {word}");
            assert_eq!(
                shape(&code),
                alloc::format!("f ( a , <)> ; {word}"),
                "{word}"
            );
        }
        for word in ["if", "x", "plot", "not", "then"] {
            let code = alloc::format!("f(a,\n{word}");
            assert_eq!(
                shape(&code),
                alloc::format!("f ( a , {word} <)>"),
                "{word} doesn't close"
            );
            assert_eq!(failures(&code).len(), 1, "{word}: one error, at the end");
        }
        assert_eq!(
            shape("f(a, let"),
            "f ( a , let <)>",
            "only at the start of a line"
        );
    }

    // GRAMMAR.md §7, "Recovery": a valid script is unaffected.
    #[test]
    fn closed_brackets_are_left_alone() {
        let code = "plot(r, \"RSI\",\n     color: if r > 1 then x[1] else y)\nlet z = 2";
        assert_eq!(failures(code), [], "no errors");
        assert!(
            !shape(code).contains('<'),
            "no added brackets: {}",
            shape(code)
        );
    }

    // GRAMMAR.md §7, "Recovery": a `}` closes the `(` and `[` open inside its `{`.
    #[test]
    fn a_closing_brace_closes_brackets_inside() {
        let code = "if a {\n  f(x[1\n}";
        assert_eq!(
            shape(code),
            "if a { f ( x [ 1 <]> <)> }",
            "both closed after `1`"
        );
        let expected = [
            ("(", "this `(` is never closed; add `)` after `1`"),
            ("[", "this `[` is never closed; add `]` after `1`"),
        ];
        assert_eq!(failures(code), owned(&expected), "an error at each");
    }

    // GRAMMAR.md §7, "Recovery": a `)` or `]` closes the nearest bracket of its kind in its `{…}`,
    // closing those inside it first.
    #[test]
    fn closing_brackets_close_their_own_kind() {
        assert_eq!(
            shape("f(x[1)"),
            "f ( x [ 1 <]> )",
            "a `)` closes the `[` inside it"
        );
        assert_eq!(
            shape("x[f(1]"),
            "x [ f ( 1 <)> ]",
            "a `]` closes the `(` inside it"
        );
        assert_eq!(
            shape("f([(1)"),
            "f ( [ ( 1 ) <]> <)>",
            "a `)` closes the nearest `(`"
        );
        assert_eq!(
            shape("f(x[g(1]"),
            "f ( x [ g ( 1 <)> ] <)>",
            "a `]` reaches past a `(`"
        );
    }

    // GRAMMAR.md §7, "Messages": a closing bracket with nothing to close.
    #[test]
    fn a_closing_bracket_with_nothing_to_close() {
        assert_eq!(
            failures("x = 2)"),
            owned(&[(")", "this `)` has no `(` to close; remove it")]),
            "x = 2)"
        );
        assert_eq!(
            tokens_after_version_line("x = 2)")[3],
            (K::Error, ")".into()),
            "an Error token"
        );
        let expected = [
            ("]", "this `]` has no `[` to close; remove it"),
            ("}", "this `}` has no `{` to close; remove it"),
        ];
        assert_eq!(
            failures("x = 2]\n}"),
            owned(&expected),
            "a bracket and a brace"
        );
    }

    // GRAMMAR.md §7, "Recovery": a `)` doesn't reach a `(` outside its `{…}`, and a `}` closes the
    // `(` inside it.
    #[test]
    fn a_closing_bracket_stays_in_its_block() {
        assert_eq!(shape("f( { ) }"), "f ( { ) } <)>", "the `)` closes nothing");
        let expected = [
            ("(", "this `(` is never closed; add `)` after `}`"),
            (")", "this `)` has no `(` to close; remove it"),
        ];
        assert_eq!(failures("f( { ) }"), owned(&expected), "the errors");
        assert_eq!(
            shape("f( { [ }"),
            "f ( { [ <]> } <)>",
            "a `}}` inside a `(` closes the `[` in its block"
        );
    }

    // GRAMMAR.md §7, "Recovery": brackets still open at the end of the script are closed there.
    #[test]
    fn brackets_open_at_the_end_are_closed() {
        assert_eq!(shape("x = f(a\n\n"), "x = f ( a <)> ;", "a paren");
        assert_eq!(
            failures("if a {\n  x = 1"),
            owned(&[(
                "{",
                "this `{` is never closed; add `}` where its block ends"
            )]),
            "a block"
        );
        assert_eq!(
            shape("if a {\n  x = 1"),
            "if a { x = 1 <}>",
            "the brace at the end"
        );
    }

    // GRAMMAR.md §7, "Recovery": a `{…}` in text isn't a bracket, and brackets opened in it close
    // at its end.
    #[test]
    fn interpolations_are_not_brackets() {
        assert_eq!(
            shape("\"{f(a}\")"),
            "\" { f ( a <)> } \" )",
            "closed where the interpolation ends"
        );
        let expected = [
            ("(", "this `(` is never closed; add `)` after `a`"),
            (")", "this `)` has no `(` to close; remove it"),
        ];
        assert_eq!(
            failures("\"{f(a}\")"),
            owned(&expected),
            "the `)` after the text closes nothing"
        );
        assert_eq!(
            shape("f(\"{x}\""),
            "f ( \" { x } \" <)>",
            "a text inside a paren"
        );
        assert_eq!(
            shape("{\"{x}\"}"),
            "{ \" { x } \" }",
            "a text inside a block"
        );
    }

    /// The steps the closer takes for `source`'s tokens, and the number of tokens.
    fn steps(source: &str) -> (usize, usize) {
        let mut lexer = Lexer::new(source);
        lexer.lex_to_end();
        let count = lexer.tokens.len();
        let mut errors = Vec::new();
        let mut closer = Closer::new(count, &mut errors);
        for token in lexer.tokens {
            closer.take(token);
        }
        (closer.open.steps, count)
    }

    // ADR 0001, "Hostile input": closing brackets that close nothing cost a fixed number of steps
    // each, however many brackets of another kind are open.
    #[test]
    fn unmatched_closing_brackets_take_linear_steps() {
        let count = 200_000;
        for (open, close) in [("[", ")"), ("(", "}"), ("{", "]"), ("([", "}")] {
            let mut source = String::new();
            source.extend(core::iter::repeat_n(open, count));
            source.extend(core::iter::repeat_n(close, count));
            let (taken, tokens) = steps(&source);
            assert!(taken >= count, "{open}{close}: every bracket is a step");
            assert!(
                taken <= tokens.saturating_mul(6),
                "{open}{close}: {taken} steps for {tokens} tokens"
            );
        }
    }

    // ADR 0001, "Hostile input": many brackets left open before a long token don't each copy it.
    #[test]
    fn unclosed_brackets_point_at_the_token_after_them() {
        let long = "x".repeat(40_000);
        for code in [
            alloc::format!("{}{long}", "(".repeat(40_000)),
            alloc::format!("\"{{{}{long}}}\"", "(".repeat(40_000)),
        ] {
            let source = script(&code);
            let lexed = lex(&source).unwrap();
            assert_eq!(lexed.errors.len(), 40_000, "one error per bracket");
            let token = Span::new(
                u32::try_from(source.find(&long).unwrap()).unwrap(),
                u32::try_from(source.find(&long).unwrap() + long.len()).unwrap(),
            );
            for error in &lexed.errors {
                assert!(
                    matches!(error.kind, SyntaxErrorKind::BracketNotClosed { after, .. } if after == token),
                    "{error:?}"
                );
            }
            // A span is the whole cost: the errors hold nothing on the heap.
            let bytes = lexed.errors.len() * size_of::<SyntaxError>();
            assert!(bytes <= 64 * source.len(), "{bytes} bytes of errors");
        }
    }
}
