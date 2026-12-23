//! Every `chartscript` block in the docs and the corpus parses and passes every check `check` runs:
//! names, types, history, placement and constants (CONTRIBUTING.md, "Tests"). A block that starts
//! with the version line is a whole script, and has no error. Any other block is a fragment of
//! one: it's read after a version line and a header, an indicator's or, for a block of exported
//! functions, a library's. A fragment may use names the rest of its script declares, so it has no
//! error but unknown names, whose types are unknown too. The few blocks that show code the
//! language doesn't have yet list their errors in `EXPECTED`.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, even here.
#[cfg(test)]
mod tests {
    use chartscript_check::{CheckError, CheckErrorKind, ScriptError, check};
    use chartscript_syntax::parse;

    const DOCS: &[(&str, &str)] = &[
        ("LANGUAGE.md", include_str!("../../../docs/LANGUAGE.md")),
        ("GRAMMAR.md", include_str!("../../../docs/GRAMMAR.md")),
        ("BUILTINS.md", include_str!("../../../docs/BUILTINS.md")),
        (
            "corpus/higher-timeframe-average.md",
            include_str!("../../../docs/corpus/higher-timeframe-average.md"),
        ),
        (
            "corpus/lorentzian-classification.md",
            include_str!("../../../docs/corpus/lorentzian-classification.md"),
        ),
        (
            "corpus/ma-cross-strategy.md",
            include_str!("../../../docs/corpus/ma-cross-strategy.md"),
        ),
        (
            "corpus/opening-range.md",
            include_str!("../../../docs/corpus/opening-range.md"),
        ),
        (
            "corpus/qqe-mod.md",
            include_str!("../../../docs/corpus/qqe-mod.md"),
        ),
        (
            "corpus/rsi-divergence.md",
            include_str!("../../../docs/corpus/rsi-divergence.md"),
        ),
        (
            "corpus/smart-money-concepts.md",
            include_str!("../../../docs/corpus/smart-money-concepts.md"),
        ),
        (
            "corpus/squeeze-momentum.md",
            include_str!("../../../docs/corpus/squeeze-momentum.md"),
        ),
        (
            "corpus/supertrend.md",
            include_str!("../../../docs/corpus/supertrend.md"),
        ),
        (
            "corpus/ut-bot.md",
            include_str!("../../../docs/corpus/ut-bot.md"),
        ),
        (
            "corpus/wavetrend.md",
            include_str!("../../../docs/corpus/wavetrend.md"),
        ),
        (
            "corpus/williams-vix-fix.md",
            include_str!("../../../docs/corpus/williams-vix-fix.md"),
        ),
        (
            "corpus/zigzag.md",
            include_str!("../../../docs/corpus/zigzag.md"),
        ),
    ];

    /// The errors the examples are meant to have: the file, the block's number and the error.
    const EXPECTED: &[(&str, usize, &str)] = &[
        // The ZigZag shows how it would name each turn with a label on its own bar, which needs
        // `bar:` on `label` (#78).
        (
            "corpus/zigzag.md",
            2,
            "\"bar\": `label` has no `bar:`; it takes `(text, offset: 0, at: close, color: accent)`",
        ),
    ];

    /// The `chartscript` code blocks of a Markdown file.
    fn blocks(markdown: &str) -> Vec<String> {
        let mut blocks = Vec::new();
        let mut current: Option<String> = None;
        for line in markdown.lines() {
            match (&mut current, line.trim_end()) {
                (None, "```chartscript") => current = Some(String::new()),
                (Some(_), "```") => blocks.extend(current.take()),
                (Some(block), code) => {
                    block.push_str(code);
                    block.push('\n');
                }
                (None, _) => {}
            }
        }
        blocks
    }

    /// Every block of the docs as a whole script: the file, the block's number from 1 and the
    /// script.
    fn scripts() -> Vec<(&'static str, usize, String)> {
        let mut scripts = Vec::new();
        for (file, markdown) in DOCS {
            for (index, block) in blocks(markdown).into_iter().enumerate() {
                scripts.push((*file, index.saturating_add(1), whole_script(block)));
            }
        }
        scripts
    }

    /// `block` as a whole script, with the version line and a header before it if it has none.
    fn whole_script(block: String) -> String {
        if block.starts_with("chartscript ") {
            return block;
        }
        let first = block.split_whitespace().next().unwrap_or("");
        if ["indicator", "strategy", "library"].contains(&first) {
            format!("chartscript 1\n{block}")
        } else if first == "export" {
            format!("chartscript 1\nlibrary \"example\" version 1.0\n{block}")
        } else {
            format!("chartscript 1\nindicator \"example\"\n{block}")
        }
    }

    /// The errors of a block, syntax errors and those of every check, as its text and message,
    /// leaving out unknown names in a fragment.
    fn errors(script: &str, whole: bool) -> Vec<String> {
        let tree = parse(script).expect("examples are small");
        let checked = check(&tree);
        assert_eq!(checked.more_errors(), 0, "examples have few errors");
        checked
            .errors()
            .iter()
            .filter(|error| {
                whole
                    || !matches!(
                        error,
                        ScriptError::Check(CheckError {
                            kind: CheckErrorKind::UnknownName { .. },
                            ..
                        })
                    )
            })
            .map(|error| {
                let text = error.span().text(script);
                format!("{text:?}: {}", error.message(script))
            })
            .collect()
    }

    // LANGUAGE.md §5 to §7: every example in the docs follows the rules for names and types.
    #[test]
    fn every_example_resolves() {
        let mut whole_scripts = 0_usize;
        for (file, number, script) in scripts() {
            let block = blocks_of(file)[number - 1].clone();
            let whole = block.starts_with("chartscript ");
            whole_scripts += usize::from(whole);
            let expected: Vec<String> = EXPECTED
                .iter()
                .filter(|(in_file, in_block, _)| *in_file == file && *in_block == number)
                .map(|(_, _, error)| String::from(*error))
                .collect();
            assert_eq!(errors(&script, whole), expected, "{file}, block {number}");
            let tree = parse(&script).expect("examples are small");
            assert_eq!(check(&tree).warnings(), [], "{file}, block {number}");
        }
        assert!(whole_scripts >= 15, "found {whole_scripts} whole scripts");
    }

    fn blocks_of(file: &str) -> Vec<String> {
        let markdown = DOCS.iter().find(|(name, _)| *name == file).unwrap().1;
        blocks(markdown)
    }
}
