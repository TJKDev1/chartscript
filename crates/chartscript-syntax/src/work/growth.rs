//! Scripts at three sizes, where the work must grow about in step with the script (ADR 0001, "Hostile
//! input"): those that once took far longer than their size, and scripts made at random from what nests
//! and what repeats.
//!
//! `chartscript-check` includes this file too (`#[path]` in its `work.rs`). Each crate's `work` module has
//! a `tree_and_steps`, which does that crate's work on a script and counts it.
//!
//! It counts steps instead of taking the time, so the result is the same on every machine.

// A file included with `#[path]` looks for its modules beside it, not in `growth/`, so these say where they
// are.
#[path = "growth/checker_cases.rs"]
mod checker_cases;
#[path = "growth/random.rs"]
pub(super) mod random;

use alloc::format;
use alloc::string::{String, ToString as _};
use alloc::vec::Vec;

use super::steps::Steps;

/// How often the parts of a script repeat at each size. The smallest is already past the largest
/// limit on the work: the 500 declarations a suggestion of the checker looks at.
pub(super) const SIZES: [usize; 3] = [510, 600, 1_200];

/// Checks the growth of the work on the script of `pieces`, whose only syntax errors are those of
/// [`BROKEN`].
pub(super) fn check_growth(name: &str, pieces: &[Piece]) {
    let runs = SIZES.map(|size| measured(pieces, size));
    for (size, run) in SIZES.iter().zip(&runs) {
        let planned = script(pieces, *size).matches(BROKEN).count();
        assert_eq!(
            run.errors, planned,
            "{name}: the script has {} syntax errors, but {planned} were planned. The first is {:?}, in \
             {pieces:#?}",
            run.errors, run.first_error
        );
    }
    check_steps(name, pieces, &runs);
}

/// Checks that at every place in the code, the steps of the work on the script of `pieces` grow about
/// as fast from the second size to the third as from the first to the second. `runs` has the steps at
/// each size.
///
/// For work in step with the script the two are the same, and where the work grows with the square
/// of the script, the second is 1.6 times the first. A quarter more is allowed.
pub(super) fn check_steps(name: &str, pieces: &[Piece], runs: &[Run; 3]) {
    let [first, second, third] = runs;
    let total: u64 = first.steps.values().sum();
    let rounds = u64::try_from(SIZES[0]).unwrap();
    assert!(
        total > rounds,
        "{name}: only {total} steps for {rounds} rounds, so a loop isn't counted"
    );
    let more = third.steps.values().sum::<u64>().saturating_sub(total);
    let more_rounds = u64::try_from(SIZES[2].strict_sub(SIZES[0])).unwrap();
    assert!(
        more > more_rounds,
        "{name}: only {more} more steps for {more_rounds} more rounds, so what repeats does no work"
    );
    let mut grew: Vec<(u64, String)> = Vec::new();
    for ((line, file), most) in &third.steps {
        let at = |run: &Run| run.steps.get(&(*line, *file)).copied().unwrap_or(0);
        let before = at(second).saturating_sub(at(first));
        let after = most.saturating_sub(at(second));
        let in_step = before
            .strict_mul(third.bytes.strict_sub(second.bytes))
            .strict_div(second.bytes.strict_sub(first.bytes));
        // Places with a few steps for each round, which may only start past the first size.
        let few = 1_500;
        let allowed = in_step.strict_mul(5).strict_div(4).strict_add(few);
        if after > allowed {
            let counts = runs.each_ref().map(at);
            let text =
                format!("  {file}:{line}: {counts:?} steps, where {allowed} more were allowed");
            grew.push((after, text));
        }
    }
    grew.sort_by(|a, b| b.cmp(a));
    let places: Vec<String> = grew.into_iter().map(|(_, text)| text).collect();
    assert!(
        places.is_empty(),
        "{name}: the work grows faster than the script. At {SIZES:?} repeats, which are {:?} \
         bytes:\n{}\nThe script with its parts repeated 3 times:\n{}",
        runs.each_ref().map(|run| run.bytes),
        places.join("\n"),
        script(pieces, 3)
    );
}

/// The size of a script, the steps that the work on it takes, and its syntax errors.
pub(super) struct Run {
    bytes: u64,
    pub(super) steps: Steps,
    pub(super) errors: usize,
    first_error: Option<String>,
}

/// Does the work on the script of `pieces` at `size`.
pub(super) fn measured(pieces: &[Piece], size: usize) -> Run {
    let source = script(pieces, size);
    let (tree, steps) = super::tree_and_steps(&source);
    let first_error = tree.errors().first();
    Run {
        bytes: u64::try_from(source.len()).unwrap(),
        steps,
        errors: tree.errors().len().strict_add(tree.more_errors()),
        first_error: first_error.map(|error| error.message(&source).to_string()),
    }
}

/// The end of a statement with a syntax error, which the checker's passes skip.
pub(super) const BROKEN: &str = "= 1_\n";

/// The script of `pieces` at `size`.
pub(super) fn script(pieces: &[Piece], size: usize) -> String {
    let body: String = pieces.iter().map(|piece| written(piece, size)).collect();
    if body.starts_with("strategy") {
        return format!("chartscript 1\n{body}");
    }
    format!("chartscript 1\nindicator \"x\"\n{body}")
}

/// A piece of a script, written out at any size. A capital letter in its text stands for something
/// that depends on the size or on the round:
///
/// - `N` is the round's number, and `M` the one before. `B` is the one before too, but `base` in
///   round 0, for a chain that starts at a declaration of its own.
/// - `I` is the round's number modulo 64, and `O` is the number divided by 64, rounded down.
///   `p.aO.bI` reads 64 fields of each of several values.
/// - `L` is a name and `Z` a run of zeros, which are longer the larger the size. They never go in
///   what repeats, because the script would then grow with the square of the size.
#[derive(Clone, Debug)]
pub(super) enum Piece {
    Once(String),
    /// Repeated, from round 0 up.
    Up(String),
    /// Repeated, from the last round down to 0.
    Down(String),
    /// One long line: `start`, then each of `links` repeated, one after the other, then `end`.
    Chain {
        start: String,
        links: Vec<String>,
        end: String,
    },
}

pub(super) fn once(text: &str) -> Piece {
    Piece::Once(String::from(text))
}

pub(super) fn up(text: &str) -> Piece {
    Piece::Up(String::from(text))
}

fn down(text: &str) -> Piece {
    Piece::Down(String::from(text))
}

pub(super) fn chain(start: &str, links: &[&str], end: &str) -> Piece {
    Piece::Chain {
        start: String::from(start),
        links: links.iter().copied().map(String::from).collect(),
        end: String::from(end),
    }
}

/// `piece` at `size`.
fn written(piece: &Piece, size: usize) -> String {
    let single = |text: &str| {
        let long = size.strict_mul(8);
        text.replace('L', &"n".repeat(long))
            .replace('Z', &"0".repeat(long))
    };
    let rounds = |text: &str| -> String { (0..size).map(|at| in_round(text, at)).collect() };
    match piece {
        Piece::Once(text) => single(text),
        Piece::Up(text) => rounds(text),
        Piece::Down(text) => (0..size).rev().map(|at| in_round(text, at)).collect(),
        Piece::Chain { start, links, end } => {
            let repeated: String = links.iter().map(|link| rounds(link)).collect();
            [single(start), repeated, single(end)].concat()
        }
    }
}

/// `text` in round `round`.
fn in_round(text: &str, round: usize) -> String {
    let before = round.checked_sub(1).map(|number| number.to_string());
    text.replace('N', &round.to_string())
        .replace('M', before.as_deref().unwrap_or("0"))
        .replace('B', before.as_deref().unwrap_or("base"))
        .replace('I', &round.strict_rem(64).to_string())
        .replace('O', &round.strict_div(64).to_string())
}

/// A record of 64 fields, `a0` to `a63`, each `value`.
pub(super) fn wide(value: &str) -> String {
    let fields: Vec<String> = (0..64).map(|at| format!("a{at}: {value}")).collect();
    format!("record({})", fields.join(", "))
}
