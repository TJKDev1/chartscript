//! Properties the lexer keeps for every input, checked on generated scripts (ADR 0001, ADR 0015).
//!
//! The generator glues together fragments chosen to hit the lexer's edge cases: brackets that
//! don't match, unclosed text and interpolations, units, versions, lone CRs and non-ASCII
//! characters. The fuzz target (#13) explores further; this keeps the properties in the test suite.

#[cfg(test)]
mod tests {
    use chartscript_syntax::{Lexed, SyntaxKind, lex};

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

        fn script(&mut self) -> String {
            let length = self.below(40);
            (0..length)
                .map(|_| FRAGMENTS[self.below(FRAGMENTS.len())])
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
        let lexed = lex(source).unwrap_or_else(|error| panic!("{source:?} is small: {error}"));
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
            let may_be_empty = matches!(
                token.kind,
                SyntaxKind::CloseParen
                    | SyntaxKind::CloseBracket
                    | SyntaxKind::CloseBrace
                    | SyntaxKind::TextEnd
            );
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
        for token in lexed
            .tokens
            .iter()
            .filter(|token| token.kind == SyntaxKind::Error)
        {
            let explained = lexed.errors.iter().any(|error| error.span == token.span);
            assert!(
                explained,
                "{token:?} has an error in {source:?}: {:?}",
                lexed.errors
            );
        }
        assert!(
            lexed.errors.len() <= source.len().saturating_add(1),
            "at most one error per byte: {source:?}"
        );
        let starts: Vec<u32> = lexed.errors.iter().map(|error| error.span.start).collect();
        assert!(starts.is_sorted(), "errors in source order: {source:?}");
        for error in &lexed.errors {
            assert!(!error.to_string().is_empty(), "{error:?} has a message");
        }
    }

    /// GRAMMAR.md §7: after the lexer closes brackets, every opening one has its closing one.
    fn brackets_match(source: &str, lexed: &Lexed) {
        let pairs = [
            (SyntaxKind::OpenParen, SyntaxKind::CloseParen),
            (SyntaxKind::OpenBracket, SyntaxKind::CloseBracket),
            (SyntaxKind::OpenBrace, SyntaxKind::CloseBrace),
            (
                SyntaxKind::InterpolationOpen,
                SyntaxKind::InterpolationClose,
            ),
            (SyntaxKind::TextStart, SyntaxKind::TextEnd),
        ];
        let mut open = Vec::new();
        for token in &lexed.tokens {
            if let Some((_, close)) = pairs.iter().find(|(opening, _)| *opening == token.kind) {
                open.push(*close);
            } else if pairs.iter().any(|(_, close)| *close == token.kind) {
                assert_eq!(
                    open.pop(),
                    Some(token.kind),
                    "{token:?} closes the innermost one in {source:?}"
                );
            }
        }
        assert_eq!(open, [], "everything is closed in {source:?}");
    }

    /// GRAMMAR.md §2: no `NL` at the start, inside `( )` or `[ ]` (unless a block inside them is
    /// nearer), or twice in a run of line ends.
    fn newlines_follow_the_rules(source: &str, lexed: &Lexed) {
        let mut seen_code = false;
        let mut since_code = 0_u32;
        let mut open = Vec::new();
        for token in &lexed.tokens {
            let opening = [
                SyntaxKind::OpenParen,
                SyntaxKind::OpenBracket,
                SyntaxKind::OpenBrace,
            ];
            let closing = [
                SyntaxKind::CloseParen,
                SyntaxKind::CloseBracket,
                SyntaxKind::CloseBrace,
            ];
            if opening.contains(&token.kind) {
                open.push(token.kind);
            } else if closing.contains(&token.kind) {
                open.pop();
            }
            if token.kind == SyntaxKind::Newline {
                assert!(seen_code, "no NL before the first token: {source:?}");
                let in_brackets = matches!(
                    open.last(),
                    Some(SyntaxKind::OpenParen | SyntaxKind::OpenBracket)
                );
                assert!(!in_brackets, "no NL inside brackets: {source:?}");
                since_code = since_code.saturating_add(1);
                assert_eq!(since_code, 1, "one NL per run: {source:?}");
            } else if !token.kind.is_trivia() {
                seen_code = true;
                since_code = 0;
            }
        }
    }

    #[test]
    fn generated_scripts_keep_the_properties() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        for _ in 0..4_000 {
            check(&random.script());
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
        // Deep nesting is the parser's limit (GRAMMAR.md §7), so the lexer reads it in one pass.
        check(&"(".repeat(100_000));
        check(&"{".repeat(100_000));
        check(&"\"{(".repeat(10_000));
    }
}
