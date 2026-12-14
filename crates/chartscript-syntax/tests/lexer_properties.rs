//! Properties the lexer keeps for every input, checked on generated scripts (ADR 0001, ADR 0015).
//!
//! The generator glues together fragments chosen to hit the lexer's edge cases: brackets that
//! don't match, unclosed text and interpolations, units, versions, lone CRs and non-ASCII
//! characters. The fuzz target (#13) explores further; this keeps the properties in the test suite.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_syntax::{Lexed, SyntaxKind, Token, lex};

    /// GRAMMAR.md §2, rule 3: tokens that can't end a statement.
    const CANNOT_END: &[SyntaxKind] = &[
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

    /// GRAMMAR.md §2, rule 4: tokens that can't start a statement.
    const CANNOT_START: &[SyntaxKind] = &[
        SyntaxKind::CloseBrace,
        SyntaxKind::ThenKw,
        SyntaxKind::ElseKw,
        SyntaxKind::AndKw,
        SyntaxKind::OrKw,
    ];

    /// Fragments for scripts that are mostly brackets, nested and crossed every way.
    const BRACKET_FRAGMENTS: &[&str] = &[
        "(", ")", "[", "]", "{", "}", "\"{", "}\"", "\"", "\n", "let ", "x", ",", "&&", "\n||",
    ];

    const FRAGMENTS: &[&str] = &[
        "chartscript 1\n",
        "Chartscript 2.0 ",
        "chartscript ",
        "\u{feff}",
        " ",
        "\t",
        "\n",
        "\r\n",
        "\r",
        "// c\n",
        "let ",
        "state ",
        "use ",
        "version ",
        "if ",
        "then ",
        "else ",
        "and ",
        "or ",
        "not ",
        "x",
        "lv.",
        "select",
        "_a",
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        ",",
        ":",
        ".",
        "..",
        "..=",
        "=",
        "==",
        "!=",
        "!",
        "&&",
        "||",
        "+",
        "-",
        "*",
        "/",
        "%",
        "??",
        "?",
        "'",
        "'q'",
        "#7c5cff",
        "#fff",
        "\"",
        "\"RSI\"",
        "\"a {r:1} b\"",
        "\"{f(a: 1):2}\"",
        "\"{x:21}\"",
        "\"{\"",
        "\"}\"",
        "\"\\q\"",
        "\"\\u{D800}\"",
        "\"\\u{1F600}\"",
        "\"{{}}\"",
        "{",
        "0",
        "14",
        "1.5",
        "1_000",
        "1__0",
        "1_",
        "1e3",
        "1e",
        "1e309",
        "25%",
        "3R",
        "4h",
        "1.5h",
        "1mo",
        "5mod",
        "5x",
        "1.0",
        "1.x",
        "1.2.3",
        "é",
        "😀",
        "@",
        "\u{a0}",
    ];

    /// A small xorshift generator, so every run checks the same scripts.
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0.wrapping_shl(13);
            self.0 ^= self.0.wrapping_shr(7);
            self.0 ^= self.0.wrapping_shl(17);
            self.0
        }

        fn below(&mut self, bound: usize) -> usize {
            let divisor = u64::try_from(bound).unwrap();
            usize::try_from(self.next().checked_rem(divisor).unwrap()).unwrap()
        }

        fn script(&mut self, fragments: &[&str], most: usize) -> String {
            let length = self.below(most);
            (0..length)
                .map(|_| fragments[self.below(fragments.len())])
                .collect()
        }

        /// Arbitrary bytes, read as UTF-8 with invalid sequences replaced.
        fn bytes(&mut self) -> String {
            let length = self.below(64);
            let bytes: Vec<u8> = (0..length).map(|_| self.next().to_le_bytes()[0]).collect();
            String::from_utf8_lossy(&bytes).into_owned()
        }
    }

    fn check(source: &str) {
        let lexed = lex(source).unwrap_or_else(|error| panic!("{source:?} is small: {error:?}"));
        assert_eq!(
            lex(source).as_ref(),
            Ok(&lexed),
            "the same tokens every time: {source:?}"
        );
        covers_the_source(source, &lexed);
        error_tokens_have_errors(source, &lexed);
        brackets_match(source, &lexed);
        newlines_follow_the_rules(source, &lexed);
    }

    /// ADR 0015: every byte is in exactly one token, so printing the tokens gives the source back.
    fn covers_the_source(source: &str, lexed: &Lexed) {
        let mut end = 0;
        for token in &lexed.tokens {
            assert_eq!(
                token.span.start, end,
                "tokens follow each other: {source:?}"
            );
            let text = source.get(
                usize::try_from(token.span.start).unwrap()
                    ..usize::try_from(token.span.end).unwrap(),
            );
            assert!(
                text.is_some(),
                "{token:?} covers whole characters of {source:?}"
            );
            let may_be_empty =
                token.kind.opening_bracket().is_some() || token.kind == SyntaxKind::TextEnd;
            assert!(
                may_be_empty || !token.span.is_empty(),
                "{token:?} is empty in {source:?}"
            );
            end = token.span.end;
        }
        assert_eq!(
            usize::try_from(end).unwrap(),
            source.len(),
            "the tokens reach the end of {source:?}"
        );
        let bound = source.len().max(1).saturating_mul(2);
        assert!(
            lexed.tokens.len() <= bound,
            "at most two tokens per byte: {source:?}"
        );
    }

    /// ADR 0015: the lexer never fails silently. Each `Error` token has an error that points at it,
    /// there's at most one error per byte, and they come in source order.
    fn error_tokens_have_errors(source: &str, lexed: &Lexed) {
        let starts: Vec<u32> = lexed.errors.iter().map(|error| error.span.start).collect();
        assert!(starts.is_sorted(), "errors in source order: {source:?}");
        for token in lexed
            .tokens
            .iter()
            .filter(|token| token.kind == SyntaxKind::Error)
        {
            let first = starts.partition_point(|start| *start < token.span.start);
            let explained = lexed.errors[first..]
                .iter()
                .take_while(|error| error.span.start == token.span.start)
                .any(|error| error.span == token.span);
            assert!(explained, "{token:?} has an error in {source:?}");
        }
        assert!(
            lexed.errors.len() <= source.len().saturating_add(1),
            "at most one error per byte: {source:?}"
        );
        for error in &lexed.errors {
            let message = error.message(source).to_string();
            assert!(!message.is_empty(), "{error:?} has a message");
        }
    }

    /// GRAMMAR.md §7: after the lexer closes brackets, every opening one has its closing one, and
    /// so does every text.
    fn brackets_match(source: &str, lexed: &Lexed) {
        let closing = |kind: SyntaxKind| {
            if kind == SyntaxKind::TextStart {
                Some(SyntaxKind::TextEnd)
            } else {
                kind.closing_bracket()
            }
        };
        let mut open = Vec::new();
        for token in &lexed.tokens {
            if let Some(close) = closing(token.kind) {
                open.push(close);
            } else if token.kind.opening_bracket().is_some() || token.kind == SyntaxKind::TextEnd {
                assert_eq!(
                    open.pop(),
                    Some(token.kind),
                    "{token:?} closes the innermost one in {source:?}"
                );
            }
        }
        assert_eq!(open, [], "everything is closed in {source:?}");
    }

    /// GRAMMAR.md §2: each run of line ends, with the blank and comment-only lines in it, has an
    /// `NL` exactly where none of the four rules drops it, and the `NL` is its first line end.
    fn newlines_follow_the_rules(source: &str, lexed: &Lexed) {
        let mut open: Vec<SyntaxKind> = Vec::new();
        let mut previous: Option<SyntaxKind> = None;
        // The current run's line ends, and the bracket open where it started.
        let mut run: Vec<SyntaxKind> = Vec::new();
        let mut innermost = None;
        for token in &lexed.tokens {
            if matches!(token.kind, SyntaxKind::LineEnd | SyntaxKind::Newline) {
                if run.is_empty() {
                    innermost = open.last().copied();
                }
                run.push(token.kind);
                continue;
            }
            if token.kind.is_trivia() {
                continue;
            }
            let kind = as_keyword(source, token);
            if !run.is_empty() {
                let ends = ends_statement(previous, innermost) && !CANNOT_START.contains(&kind);
                check_run(source, &run, ends);
                run.clear();
            }
            previous = Some(kind);
            if kind.closing_bracket().is_some() {
                open.push(kind);
            } else if kind.opening_bracket().is_some() {
                open.pop();
            }
        }
        check_run(source, &run, ends_statement(previous, innermost));
    }

    /// Rules 1 to 3: whether a line end after `previous`, inside `innermost`, may end a statement.
    fn ends_statement(previous: Option<SyntaxKind>, innermost: Option<SyntaxKind>) -> bool {
        let in_brackets = matches!(
            innermost,
            Some(SyntaxKind::OpenParen | SyntaxKind::OpenBracket)
        );
        previous.is_some_and(|kind| !CANNOT_END.contains(&kind)) && !in_brackets
    }

    /// The token's kind, or the keyword an `&&`, `||` or `!` stands for (GRAMMAR.md §2).
    fn as_keyword(source: &str, token: &Token) -> SyntaxKind {
        match (token.kind, token.span.text(source)) {
            (SyntaxKind::Error, "&&") => SyntaxKind::AndKw,
            (SyntaxKind::Error, "||") => SyntaxKind::OrKw,
            (SyntaxKind::Error, "!") => SyntaxKind::NotKw,
            (kind, _) => kind,
        }
    }

    fn check_run(source: &str, run: &[SyntaxKind], ends: bool) {
        let expected: Vec<SyntaxKind> = (0..run.len())
            .map(|index| {
                if index == 0 && ends {
                    SyntaxKind::Newline
                } else {
                    SyntaxKind::LineEnd
                }
            })
            .collect();
        assert_eq!(run, expected, "the run's NL in {source:?}");
    }

    #[test]
    fn generated_scripts_keep_the_properties() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        for _ in 0..4_000 {
            check(&random.script(FRAGMENTS, 40));
        }
    }

    // GRAMMAR.md §7, "Recovery": brackets of every kind, nested and crossed.
    #[test]
    fn bracket_scripts_keep_the_properties() {
        let mut random = Random(0x0123_4567_89ab_cdef);
        for _ in 0..4_000 {
            check(&random.script(BRACKET_FRAGMENTS, 80));
        }
    }

    #[test]
    fn arbitrary_bytes_keep_the_properties() {
        let mut random = Random(0x2545_f491_4f6c_dd1d);
        for _ in 0..4_000 {
            check(&random.bytes());
        }
    }

    #[test]
    fn edge_cases_keep_the_properties() {
        for source in [
            "",
            "\u{feff}",
            "\r",
            "\"",
            "{",
            "(",
            ")",
            "\"{",
            "\"{(",
            "chartscript",
            "1",
            "#",
            "\\",
        ] {
            check(source);
        }
    }

    // ADR 0001, "Hostile input": deep nesting is the parser's limit (GRAMMAR.md §7), so the lexer
    // reads it in one pass, whatever kinds of bracket it mixes.
    #[test]
    fn deep_and_crossed_brackets_keep_the_properties() {
        let count: usize = 100_000;
        for (open, close) in [
            ("(", ""),
            ("{", ""),
            ("\"{(", ""),
            ("([{", ""),
            ("{(", ")}"),
            ("[", ")"),
            ("(", "}"),
            ("{", "]"),
            ("([", "}"),
        ] {
            let mut source = open.repeat(count.checked_div(open.len()).unwrap());
            source.push_str(&close.repeat(count.checked_div(open.len()).unwrap()));
            check(&source);
        }
    }
}
