//! Any script the checker takes compiles or gives an error, never a panic, and always the same
//! (ADR 0001, "Hostile input").

use chartscript_check::check;
use chartscript_syntax::parse;
use chartscript_vm::{CompileErrorKind, Program, Settings, compile};

use crate::generator::Writer;

/// How many lengths of the indicator `name` cost extra, from its first on (BUILTINS.md §2, "Fuel").
fn paid_lengths(name: &str) -> usize {
    match name {
        "sma" | "wma" | "vwma" | "hma" | "cci" | "mfi" | "roc" | "stdev" | "bbands"
        | "donchian" | "highest" | "lowest" | "sum" | "change" | "linreg" | "rising"
        | "falling" => 1,
        "pivot_high" | "pivot_low" => 2,
        "stoch" | "ichimoku" => 3,
        "ema" | "rma" | "rsi" | "macd" | "atr" | "keltner" | "adx" | "supertrend"
        | "heikin_ashi" | "bars_since" | "crossover" | "crossunder" | "cross" => 0,
        _ => panic!("no price for the indicator `{name}`"),
    }
}

/// Checks that the costs of `program` add up to its operations and the lengths of its windows, which cost
/// extra (ADR 0023), and so do its charges.
fn check_prices(program: &Program, listing: &str, source: &str) {
    let last_number = |line: &str| -> u32 { line.rsplit(' ').next().unwrap().parse().unwrap() };
    let costs: u32 = program
        .costs(source)
        .to_string()
        .lines()
        .map(last_number)
        .sum();
    let charges: u32 = listing
        .lines()
        .filter(|line| line.contains(": charge "))
        .map(last_number)
        .sum();
    // `k3: stoch 14 1 3` is a kernel with its lengths.
    let kernels = listing.lines().filter(|line| line.starts_with('k'));
    let windows: u32 = kernels
        .map(|line| {
            let mut words = line.split(' ').skip(1);
            let paid = paid_lengths(words.next().unwrap());
            // `k0: bbands 20 x2` ends in its `mult`.
            let lengths = words
                .filter(|word| !word.starts_with('x'))
                .map(|length| length.parse::<u32>().unwrap());
            lengths.take(paid).sum::<u32>()
        })
        .sum();
    let expected = program.operations().strict_add(windows);
    assert_eq!(costs, expected, "the costs of\n{source}");
    assert_eq!(charges, costs, "the charges of\n{source}");
}

/// Compiles `count` scripts twice and says how many compiled and how many the checker refused.
fn compile_scripts(seed: u64, missing: usize, count: u32) -> (u32, u32) {
    let mut writer = Writer::new(seed, missing);
    let (mut compiled, mut refused) = (0_u32, 0_u32);
    for _ in 0..count {
        let source = writer.script();
        let tree = parse(&source).unwrap();
        let checked = check(&tree);
        if checked.has_errors() {
            refused = refused.strict_add(1);
            continue;
        }
        let first = compile(&checked, &Settings::new());
        let second = compile(&checked, &Settings::new());
        match (first, second) {
            (Ok(program), Ok(again)) => {
                compiled = compiled.strict_add(1);
                let listing = program.listing().to_string();
                check_prices(&program, &listing, &source);
                assert_eq!(listing, again.listing().to_string(), "twice the same");
            }
            (Err(error), Err(again)) => {
                assert_eq!(error, again, "twice the same");
                assert!(
                    matches!(
                        error.kind,
                        CompileErrorKind::Missing(_) | CompileErrorKind::TooManyOperations(_)
                    ),
                    "{}\n{source}",
                    error.located(&source)
                );
            }
            _ => panic!("the same script compiled once and not twice:\n{source}"),
        }
    }
    (compiled, refused)
}

#[test]
fn generated_scripts_compile() {
    let (compiled, refused) = compile_scripts(0x9e37_79b9_7f4a_7c15, 0, 400);
    assert_eq!(refused, 0, "the generator writes scripts the checker takes");
    assert!(compiled >= 390, "{compiled} of 400 compile");
}

#[test]
fn generated_scripts_with_missing_parts_give_an_error_or_compile() {
    let (compiled, refused) = compile_scripts(0xd1b5_4a32_d192_ed03, 20, 400);
    // An `ema` in a branch or after an early `return` keeps state where the checker refuses it.
    assert!(refused <= 200, "the checker refuses {refused} of 400");
    assert!((1..400).contains(&compiled), "{compiled} of 400 compile");
}
