//! Every script of the corpus compiles, or says what's missing (docs/corpus).

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{CompileError, CompileErrorKind, Settings, compile};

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

/// What each script needs first that's missing. A part that starts to compile moves its scripts to
/// the next one, and a script that compiles leaves the list.
const MISSING: &[(&str, &str)] = &[
    ("higher-timeframe-average", "`bars`"),
    ("lorentzian-classification", "libraries"),
    ("lorentzian-classification", "`lowest`"),
    ("ma-cross-strategy", "text"),
    ("opening-range", "`bars`"),
    ("qqe-mod", "`bbands`"),
    ("rsi-divergence", "`pivot_low`"),
    ("smart-money-concepts", "`pivot_high`"),
    ("squeeze-momentum", "`bbands`"),
    ("supertrend", "`label`"),
    ("ut-bot", "`heikin_ashi`"),
    ("wavetrend", "`cross`"),
    ("williams-vix-fix", "`highest`"),
    ("zigzag", "lists"),
];

#[test]
fn every_corpus_script_says_what_it_misses_first() {
    let mut found = Vec::new();
    for (name, page) in PAGES {
        for source in whole_scripts(page) {
            let tree = parse(&source).unwrap();
            let checked = check(&tree);
            assert!(!checked.has_errors(), "{name} has no errors");
            match compile(&checked, &Settings::new()) {
                Ok(_) => {}
                Err(CompileError {
                    kind: CompileErrorKind::Missing(missing),
                    ..
                }) => {
                    found.push((name, missing.to_string()));
                }
                Err(error) => panic!("{name}: {}", error.located(&source)),
            }
        }
    }
    let expected: Vec<(&str, String)> = MISSING
        .iter()
        .map(|(name, missing)| (*name, (*missing).to_owned()))
        .collect();
    assert_eq!(found, expected, "what each script misses");
}
