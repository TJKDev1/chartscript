//! Every script of the corpus and the docs compiles, or says what's missing (docs/corpus).

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{CompileErrorKind, Settings, compile};

const PAGES: [(&str, &str); 13] = [
    (
        "higher-timeframe-average",
        include_str!("../../../../docs/corpus/higher-timeframe-average.md"),
    ),
    (
        "lorentzian-classification",
        include_str!("../../../../docs/corpus/lorentzian-classification.md"),
    ),
    (
        "ma-cross-strategy",
        include_str!("../../../../docs/corpus/ma-cross-strategy.md"),
    ),
    (
        "opening-range",
        include_str!("../../../../docs/corpus/opening-range.md"),
    ),
    (
        "qqe-mod",
        include_str!("../../../../docs/corpus/qqe-mod.md"),
    ),
    (
        "rsi-divergence",
        include_str!("../../../../docs/corpus/rsi-divergence.md"),
    ),
    (
        "smart-money-concepts",
        include_str!("../../../../docs/corpus/smart-money-concepts.md"),
    ),
    (
        "squeeze-momentum",
        include_str!("../../../../docs/corpus/squeeze-momentum.md"),
    ),
    (
        "supertrend",
        include_str!("../../../../docs/corpus/supertrend.md"),
    ),
    ("ut-bot", include_str!("../../../../docs/corpus/ut-bot.md")),
    (
        "wavetrend",
        include_str!("../../../../docs/corpus/wavetrend.md"),
    ),
    (
        "williams-vix-fix",
        include_str!("../../../../docs/corpus/williams-vix-fix.md"),
    ),
    ("zigzag", include_str!("../../../../docs/corpus/zigzag.md")),
];

/// The whole scripts in `page`: its `chartscript` blocks that start with the version line.
fn whole_scripts(page: &str) -> Vec<String> {
    page.split("```chartscript\n")
        .skip(1)
        .filter_map(|rest| rest.split("```").next())
        .filter(|block| block.starts_with("chartscript 1"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_corpus_script_compiles_or_says_what_is_missing() {
    let mut checked_scripts = 0_u32;
    for (name, page) in PAGES {
        for source in whole_scripts(page) {
            let tree = parse(&source).unwrap();
            let checked = check(&tree);
            assert!(!checked.has_errors(), "{name} has no errors");
            if let Err(error) = compile(&checked, &Settings::new()) {
                assert!(
                    matches!(error.kind, CompileErrorKind::Missing(_)),
                    "{name}: {}",
                    error.located(&source)
                );
            }
            checked_scripts = checked_scripts.strict_add(1);
        }
    }
    assert!(
        checked_scripts >= 13,
        "a script on each page: {checked_scripts}"
    );
}
