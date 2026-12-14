//! Every `chartscript` block in the docs and the corpus lexes without an error (CONTRIBUTING.md,
//! "Tests"). A block that starts with the version line is a whole script, and any other block is
//! a fragment, read after one. #13 goes further and parses them.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, even here.
#[cfg(test)]
mod tests {
    use chartscript_syntax::lex;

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

    #[test]
    fn every_example_lexes() {
        let mut count = 0_usize;
        for (file, markdown) in DOCS {
            for (index, block) in blocks(markdown).iter().enumerate() {
                let script = if block.starts_with("chartscript ") {
                    block.clone()
                } else {
                    format!("chartscript 1\n{block}")
                };
                let lexed = lex(&script).expect("examples are small");
                let errors: Vec<String> = lexed
                    .errors
                    .iter()
                    .map(|error| {
                        let text = error.span.text(&script);
                        format!("{text:?}: {}", error.message(&script))
                    })
                    .collect();
                assert_eq!(
                    errors,
                    Vec::<String>::new(),
                    "{file}, block {}",
                    index.saturating_add(1)
                );
                count = count.saturating_add(1);
            }
        }
        assert!(count >= 30, "found {count} blocks");
    }
}
