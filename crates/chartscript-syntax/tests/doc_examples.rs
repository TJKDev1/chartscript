//! Every `chartscript` block in the docs and the corpus lexes and parses without an error,
//! printing its tree gives it back, and parsing that again gives the same tree
//! (CONTRIBUTING.md, "Tests"). A block that starts with the
//! version line is a whole script, and any other block is a fragment of one: it's read after a
//! version line and a header, an indicator's or, for a block of exported functions, a library's.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, even here.
#[cfg(test)]
mod tests {
    use chartscript_syntax::{lex, parse};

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

    #[test]
    fn every_example_lexes() {
        let mut count = 0_usize;
        for (file, number, script) in scripts() {
            let lexed = lex(&script).expect("examples are small");
            let errors: Vec<String> = lexed
                .errors
                .iter()
                .map(|error| {
                    let text = error.span.text(&script);
                    format!("{text:?}: {}", error.message(&script))
                })
                .collect();
            assert_eq!(errors, Vec::<String>::new(), "{file}, block {number}");
            count = count.saturating_add(1);
        }
        assert!(count >= 30, "found {count} blocks");
    }

    // GRAMMAR.md §3 and §4: every example in the docs follows the grammar, printing its tree
    // gives it back, and parsing that again gives the same tree (ADR 0015, #13).
    #[test]
    fn every_example_parses() {
        for (file, number, script) in scripts() {
            let tree = parse(&script).expect("examples are small");
            let errors: Vec<String> = tree
                .errors()
                .iter()
                .map(|error| {
                    let text = error.span.text(&script);
                    format!("{text:?}: {}", error.message(&script))
                })
                .collect();
            assert_eq!(errors, Vec::<String>::new(), "{file}, block {number}");
            let printed = tree.to_string();
            assert_eq!(printed, script, "{file}, block {number} prints back");
            assert_eq!(
                parse(&printed).expect("the same size"),
                tree,
                "{file}, block {number} parses back to the same tree"
            );
        }
    }
}
