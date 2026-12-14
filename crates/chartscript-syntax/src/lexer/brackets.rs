//! Closes brackets left open, so a missing `)` ends its own statement instead of swallowing the
//! rest of the script (GRAMMAR.md §7, "Recovery").
//!
//! An open `(` or `[` is closed before a `}` that closes a `{` outside it, before a line that
//! starts with a word that can't appear inside brackets, and at the end of the `{…}` in text it was
//! opened in. Every bracket still open at the end of the script is closed there, `{` included.
//! A closing bracket is added as an empty token right after the last token before that place, and
//! an error points at the opening one. A closing bracket with nothing to close becomes an `Error`
//! token.

use alloc::string::String;
use alloc::vec::Vec;

use crate::errors::{Bracket, SyntaxError, SyntaxErrorKind};
use crate::span::Span;
use crate::token::{SyntaxKind, Token};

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

/// Returns the tokens with the missing closing brackets added, and adds an error for each.
pub(super) fn close_brackets(
    source: &str,
    tokens: Vec<Token>,
    errors: &mut Vec<SyntaxError>,
) -> Vec<Token> {
    let mut closer = Closer {
        source,
        // Most scripts close every bracket, and those that don't need a few more tokens.
        tokens: Vec::with_capacity(tokens.len()),
        trivia: Vec::new(),
        open: Vec::new(),
        last: None,
        text_start: 0,
        at_line_start: false,
        errors,
    };
    for token in tokens {
        closer.take(token);
    }
    closer.finish()
}

/// What a closing token closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opener {
    Bracket(Bracket),
    /// The `{` of an interpolation in text, which the lexer always closes itself.
    Interpolation,
}

impl Opener {
    fn of(kind: SyntaxKind) -> Option<Self> {
        [
            (SyntaxKind::OpenParen, Self::Bracket(Bracket::Paren)),
            (SyntaxKind::OpenBracket, Self::Bracket(Bracket::Square)),
            (SyntaxKind::OpenBrace, Self::Bracket(Bracket::Brace)),
            (SyntaxKind::InterpolationOpen, Self::Interpolation),
        ]
        .into_iter()
        .find_map(|(open, opener)| (open == kind).then_some(opener))
    }

    fn closed_by(kind: SyntaxKind) -> Option<Self> {
        [
            (SyntaxKind::CloseParen, Self::Bracket(Bracket::Paren)),
            (SyntaxKind::CloseBracket, Self::Bracket(Bracket::Square)),
            (SyntaxKind::CloseBrace, Self::Bracket(Bracket::Brace)),
            (SyntaxKind::InterpolationClose, Self::Interpolation),
        ]
        .into_iter()
        .find_map(|(close, opener)| (close == kind).then_some(opener))
    }

    /// Whether a closing bracket that looks for `target` stops looking at this opener: a `)` or
    /// `]` doesn't close anything outside the `{…}` it's in, and nothing inside a text's `{…}`
    /// closes anything outside it.
    fn encloses(self, target: Self) -> bool {
        match self {
            Self::Bracket(Bracket::Brace) => target != Self::Bracket(Bracket::Brace),
            Self::Bracket(Bracket::Paren | Bracket::Square) => false,
            Self::Interpolation => true,
        }
    }
}

struct Closer<'a> {
    source: &'a str,
    tokens: Vec<Token>,
    /// Trivia after the last significant token, held back so closing brackets go before it.
    trivia: Vec<Token>,
    /// The brackets open at this point, innermost last, with their spans.
    open: Vec<(Opener, Span)>,
    /// The last significant token, which closing brackets go after.
    last: Option<Token>,
    /// Where the last text started, so a message can show the whole text.
    text_start: u32,
    /// Whether a line end came after the last significant token.
    at_line_start: bool,
    errors: &'a mut Vec<SyntaxError>,
}

impl Closer<'_> {
    fn take(&mut self, token: Token) {
        if token.kind.is_trivia() {
            self.at_line_start |= token.kind == SyntaxKind::LineEnd;
            self.trivia.push(token);
            return;
        }
        if self.at_line_start && STATEMENT_WORDS.contains(&token.kind) {
            self.close_while(|opener| {
                matches!(opener, Opener::Bracket(Bracket::Paren | Bracket::Square))
            });
        }
        self.at_line_start = false;
        let kept = if let Some(opener) = Opener::of(token.kind) {
            self.open.push((opener, token.span));
            token
        } else if let Some(target) = Opener::closed_by(token.kind) {
            self.close(target, token)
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

    /// Closes the opener `token` closes, after closing what's open inside it. With none to close,
    /// `token` becomes an `Error` token.
    fn close(&mut self, target: Opener, token: Token) -> Token {
        let found = self
            .open
            .iter()
            .rev()
            .position(|(opener, _)| *opener == target || opener.encloses(target));
        let matches = found
            .and_then(|depth| self.open.iter().rev().nth(depth))
            .is_some_and(|(opener, _)| *opener == target);
        if !matches {
            let bracket = match target {
                Opener::Bracket(bracket) => bracket,
                // The lexer adds every interpolation's `}` itself, so this can't happen.
                Opener::Interpolation => return token,
            };
            self.errors.push(SyntaxError {
                span: token.span,
                kind: SyntaxErrorKind::BracketNotOpened { bracket },
            });
            return Token {
                kind: SyntaxKind::Error,
                span: token.span,
            };
        }
        self.close_while(|opener| opener != target);
        self.open.pop();
        token
    }

    /// Closes the innermost open brackets while `inside` accepts them.
    fn close_while(&mut self, inside: impl Fn(Opener) -> bool) {
        while let Some(&(opener, span)) = self.open.last() {
            let Opener::Bracket(bracket) = opener else {
                return;
            };
            if !inside(opener) {
                return;
            }
            self.open.pop();
            self.add_closing(bracket, span);
        }
    }

    /// Adds the closing `bracket` for the opening one at `span`, right after the last
    /// significant token.
    fn add_closing(&mut self, bracket: Bracket, span: Span) {
        let at = self.last.map_or(0, |last| last.span.end);
        let kind = match bracket {
            Bracket::Paren => SyntaxKind::CloseParen,
            Bracket::Square => SyntaxKind::CloseBracket,
            Bracket::Brace => SyntaxKind::CloseBrace,
        };
        self.tokens.push(Token {
            kind,
            span: Span::new(at, at),
        });
        let after = String::from(self.last_text());
        self.errors.push(SyntaxError {
            span,
            kind: SyntaxErrorKind::BracketNotClosed { bracket, after },
        });
    }

    /// The text of the last significant token, or of the whole text if it ends one, as in
    /// "add `)` after `\"RSI\"`".
    fn last_text(&self) -> &str {
        let Some(last) = self.last else {
            return "";
        };
        let start = if last.kind == SyntaxKind::TextEnd {
            self.text_start
        } else {
            last.span.start
        };
        Span::new(start, last.span.end).text(self.source)
    }

    fn finish(mut self) -> Vec<Token> {
        self.close_while(|_| true);
        self.tokens.append(&mut self.trivia);
        self.tokens
    }
}

#[cfg(test)]
mod tests {
    use alloc::borrow::ToOwned;
    use alloc::string::String;
    use alloc::vec::Vec;

    use crate::lexer::lex;
    use crate::testing::{errors, significant};
    use crate::token::SyntaxKind as K;

    fn failures(code: &str) -> Vec<(String, String)> {
        let source = alloc::format!("chartscript 1\n{code}");
        errors(&source)
            .into_iter()
            .map(|(text, message)| (text.to_owned(), message))
            .collect()
    }

    /// The significant tokens of `code`, with an empty closing bracket shown as `<)>`.
    fn shape(code: &str) -> String {
        let source = alloc::format!("chartscript 1\n{code}");
        let lexed = lex(&source).unwrap();
        let mut shape = Vec::new();
        for token in lexed
            .tokens
            .iter()
            .filter(|token| !token.kind.is_trivia())
            .skip(3)
        {
            let text = token.span.text(&source);
            if token.kind == K::Newline {
                shape.push("NL".to_owned());
            } else if text.is_empty() {
                shape.push(alloc::format!("<{}>", token.kind.text().unwrap_or("?")));
            } else {
                shape.push(text.to_owned());
            }
        }
        shape.join(" ")
    }

    // GRAMMAR.md §7, "Messages": a `(` that a line starting with `let` closes.
    #[test]
    fn a_line_starting_with_let_closes_a_paren() {
        let code = "plot(r, \"RSI\"\nlet x = 1";
        assert_eq!(
            failures(code),
            [(
                "(".to_owned(),
                "this `(` is never closed; add `)` after `\"RSI\"`".to_owned()
            )],
            "the message"
        );
        assert_eq!(
            shape(code),
            "plot ( r , \" RSI \" <)> NL let x = 1",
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
                alloc::format!("f ( a , <)> NL {word}"),
                "{word}"
            );
        }
        for word in ["if", "x", "plot", "not", "then"] {
            let code = alloc::format!("f(a,\n{word}");
            assert!(
                shape(&code).ends_with("<)>"),
                "{word} doesn't close: {}",
                shape(&code)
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
        assert_eq!(
            failures(code),
            [
                (
                    "(".to_owned(),
                    "this `(` is never closed; add `)` after `1`".to_owned()
                ),
                (
                    "[".to_owned(),
                    "this `[` is never closed; add `]` after `1`".to_owned()
                ),
            ],
            "an error at each"
        );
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
    }

    // GRAMMAR.md §7, "Messages": a closing bracket with nothing to close.
    #[test]
    fn a_closing_bracket_with_nothing_to_close() {
        assert_eq!(
            failures("x = 2)"),
            [(
                ")".to_owned(),
                "this `)` has no `(` to close; remove it".to_owned()
            )],
            "x = 2)"
        );
        assert_eq!(
            significant("chartscript 1\nx = 2)")[6],
            (K::Error, ")"),
            "an Error token"
        );
        assert_eq!(
            failures("x = 2]\n}"),
            [
                (
                    "]".to_owned(),
                    "this `]` has no `[` to close; remove it".to_owned()
                ),
                (
                    "}".to_owned(),
                    "this `}` has no `{` to close; remove it".to_owned()
                ),
            ],
            "a bracket and a brace"
        );
        let crossing = failures("f( { ) }");
        assert_eq!(
            crossing[1].0, ")",
            "a `)` doesn't reach a `(` outside its block: {crossing:?}"
        );
    }

    // GRAMMAR.md §7, "Recovery": brackets still open at the end of the script are closed there.
    #[test]
    fn brackets_open_at_the_end_are_closed() {
        assert_eq!(shape("x = f(a\n\n"), "x = f ( a <)> NL", "a paren");
        assert_eq!(
            failures("if a {\n  x = 1"),
            [(
                "{".to_owned(),
                "this `{` is never closed; add `}` where its block ends".to_owned()
            )],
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
        assert_eq!(
            failures("\"{f(a}\")"),
            [
                (
                    "(".to_owned(),
                    "this `(` is never closed; add `)` after `a`".to_owned()
                ),
                (
                    ")".to_owned(),
                    "this `)` has no `(` to close; remove it".to_owned()
                ),
            ],
            "the `)` after the text closes nothing"
        );
        assert_eq!(
            shape("f(\"{x}\""),
            "f ( \" { x } \" <)>",
            "a text inside a paren"
        );
    }
}
