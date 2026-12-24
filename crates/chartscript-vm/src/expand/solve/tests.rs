//! [`solve`] against a slow and simple reading of ADR 0027, and what it takes on the worst scripts.

use alloc::borrow::ToOwned as _;
use alloc::string::{String, ToString as _};
use alloc::vec::Vec;
use alloc::{format, vec};
use core::fmt::Write as _;

use chartscript_check::check;
use chartscript_syntax::{Span, parse};

use super::super::Expander;
use super::super::colors::{ColorValue, Colors, MOST_VALUES, Made, Maker, NOTHING};
use super::{Visit, solve};
use crate::colors::{Color, ColorId, ColorSet, ColorTable, Paint, WrittenColor};
use crate::error::{CompileError, CompileErrorKind};
use crate::lower::lower;
use crate::program::Origin;

/// Numbers that look random and are the same every time (xorshift64).
struct Numbers(u64);

impl Numbers {
    /// The next one below `end`.
    fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13_u32;
        self.0 ^= self.0 >> 7_u32;
        self.0 ^= self.0 << 17_u32;
        let end_wide = u64::try_from(end).unwrap();
        usize::try_from(self.0.strict_rem(end_wide)).unwrap()
    }

    fn place(&mut self, end: usize) -> u32 {
        u32::try_from(self.below(end)).unwrap()
    }
}

/// A place in the source that says which maker it's of.
fn origin_of(maker: usize) -> Origin {
    let at = u32::try_from(maker).unwrap();
    Origin {
        span: Span::new(at, at),
        call: None,
    }
}

/// `count` values that get colours from each other in any way. As in a script, only a name's colours from
/// bar to bar or from pass to pass come from later values. `mixes` of 8 are mixes, and without
/// `feeds_back` no value comes from a later one.
fn any_colors(numbers: &mut Numbers, (count, mixes): (usize, usize), feeds_back: bool) -> Colors {
    let mut colors = Colors::new(&[], &[]);
    let mut open = Vec::new();
    for place in 1..count {
        let from = u32::try_from(colors.makers.len()).unwrap();
        let (a, b) = (numbers.place(place), numbers.place(place));
        let amount = [0.25, 0.5, 1.0][numbers.below(3)];
        let (value, made) = if numbers.below(8) < mixes {
            (ColorValue::Mix { a, b, from }, Made::With(amount))
        } else {
            match numbers.below(8) {
                0..=2 => {
                    let paint = Paint::Rgb([0, 0, u8::try_from(numbers.below(4)).unwrap()]);
                    let color = WrittenColor {
                        paint,
                        opacity: amount,
                    };
                    (ColorValue::Written { from }, Made::Written(color))
                }
                3 | 4 => (ColorValue::Fade { x: a, from }, Made::With(amount)),
                5 => (ColorValue::Either(a, b), Made::ByLoop),
                6 => (ColorValue::kept(), Made::ByLoop),
                _ => (ColorValue::repeated(from), Made::ByLoop),
            }
        };
        if matches!(value, ColorValue::Kept { .. } | ColorValue::Repeated { .. }) {
            open.push(u32::try_from(place).unwrap());
        }
        let origin = origin_of(colors.makers.len());
        colors.values.push(value);
        colors.makers.push(Maker { origin, made });
    }
    for value in open {
        for _ in 0..numbers.below(8) {
            let end = if feeds_back {
                count
            } else {
                usize::try_from(value).unwrap()
            };
            colors.add_way(value, numbers.place(end));
        }
    }
    colors
}

/// Every input of the value at `place`.
fn inputs(colors: &Colors, place: usize) -> Vec<usize> {
    let value = colors.values[place];
    let mut found = Vec::new();
    let mut after = Colors::first_input(value);
    while let Some((input, next)) = colors.input(value, after) {
        found.push(usize::try_from(input).unwrap());
        after = next;
    }
    found
}

/// For each value, the ones it gets colours from, over any number of steps.
fn reached(colors: &Colors) -> Vec<Vec<bool>> {
    let count = colors.values.len();
    let mut reaches = vec![vec![false; count]; count];
    for (place, row) in reaches.iter_mut().enumerate() {
        for input in inputs(colors, place) {
            row[input] = true;
        }
    }
    for middle in 0..count {
        let onward = reaches[middle].clone();
        for row in reaches.iter_mut().filter(|row| row[middle]) {
            for (known, more) in row.iter_mut().zip(&onward) {
                *known |= *more;
            }
        }
    }
    reaches
}

/// The first `mix` that takes its own colour, and whether only loops lead back to it.
fn first_feeding_back(colors: &Colors) -> Option<(usize, bool)> {
    let reaches = reached(colors);
    let mut own = Vec::new();
    for (place, value) in colors.values.iter().enumerate() {
        if let ColorValue::Mix { from, .. } = value
            && reaches[place][place]
        {
            own.push((*from, place));
        }
    }
    let (maker, place) = own.into_iter().min()?;
    let is_history = colors.values.iter().enumerate().any(|(other, value)| {
        matches!(value, ColorValue::Kept { .. }) && reaches[place][other] && reaches[other][place]
    });
    Some((usize::try_from(maker).unwrap(), !is_history))
}

/// Applies every rule to every value until nothing changes. `None` if the table is too small.
fn slowly(colors: &Colors) -> Option<(ColorTable, Vec<ColorSet>)> {
    let mut table = ColorTable::default();
    let mut sets = vec![ColorSet::default(); colors.values.len()];
    let mut changes = true;
    while changes {
        changes = false;
        for (place, value) in colors.values.iter().enumerate() {
            let from = inputs(colors, place);
            let made = |maker: u32| colors.makers[usize::try_from(maker).unwrap()].made;
            let mut set = sets[place];
            match *value {
                ColorValue::Nothing => {}
                ColorValue::Written { from: maker } => {
                    let Made::Written(color) = made(maker) else {
                        panic!("a written colour");
                    };
                    set.insert(table.place(Color::Written(color))?);
                }
                ColorValue::Either(..) | ColorValue::Kept { .. } | ColorValue::Repeated { .. } => {
                    for input in from {
                        set.add_all(sets[input]);
                    }
                }
                ColorValue::Fade { from: maker, .. } => {
                    for color in sets[from[0]].iter() {
                        let faded = table.faded(color, amount_of(made(maker))).unwrap();
                        set.insert(table.place(faded)?);
                    }
                }
                ColorValue::Mix { from: maker, .. } => {
                    let share = amount_of(made(maker));
                    let (first, second) = (sets[from[0]], sets[from[1]]);
                    let pairs = first
                        .iter()
                        .flat_map(|a| second.iter().map(move |b| (a, b)));
                    for (a, b) in pairs {
                        let opacity = None;
                        set.insert(table.place(Color::Mix {
                            a,
                            b,
                            share,
                            opacity,
                        })?);
                    }
                }
            }
            changes |= set != sets[place];
            sets[place] = set;
        }
    }
    Some((table, sets))
}

fn amount_of(made: Made) -> f64 {
    match made {
        Made::With(amount) => amount,
        Made::Written(_) | Made::ByLoop => panic!("a `fade` or a `mix`"),
    }
}

/// The colours of `other` in `table`, by their place in `other`, which has each after those it's
/// mixed from.
fn places_in(table: &mut ColorTable, other: &ColorTable) -> Vec<ColorId> {
    let mut places: Vec<ColorId> = Vec::new();
    let known = table.colors().len();
    for color in other.colors() {
        let place_of = |id: ColorId| places[usize::try_from(id.index()).unwrap()];
        let same = match *color {
            Color::Mix {
                a,
                b,
                share,
                opacity,
            } => Color::Mix {
                a: place_of(a),
                b: place_of(b),
                share,
                opacity,
            },
            written @ Color::Written(_) => written,
        };
        places.push(table.place(same).unwrap());
    }
    assert_eq!(table.colors().len(), known, "both have the same colours");
    places
}

/// How often each end came up in [`check_against_slowly`].
#[derive(Debug, Default)]
struct Ends {
    solved: u32,
    with_own_fades: u32,
    by_history: u32,
    by_loop: u32,
    too_many: u32,
}

fn check_against_slowly(colors: &Colors, ends: &mut Ends) {
    let found = solve(colors);
    if let Some((maker, only_loops)) = first_feeding_back(colors) {
        let refused = found.unwrap_err();
        assert_eq!(refused.origin, origin_of(maker), "{colors:?}");
        let CompileErrorKind::MixFeedsBack { repeated_by } = refused.kind else {
            panic!("{refused:?} of {colors:?}");
        };
        assert_eq!(repeated_by.is_some(), only_loops, "{colors:?}");
        let end = if only_loops {
            &mut ends.by_loop
        } else {
            &mut ends.by_history
        };
        *end = end.strict_add(1);
        return;
    }
    let Some((table, sets)) = slowly(colors) else {
        assert_eq!(found.unwrap_err().kind, CompileErrorKind::TooManyColors);
        ends.too_many = ends.too_many.strict_add(1);
        return;
    };
    let mut solved = found.unwrap();
    assert_eq!(solved.table.colors().len(), table.colors().len());
    let places = places_in(&mut solved.table, &table);
    for (place, set) in sets.iter().enumerate() {
        let mut expected = ColorSet::default();
        for color in set.iter() {
            expected.insert(places[usize::try_from(color.index()).unwrap()]);
        }
        assert_eq!(solved.sets[place], expected, "value {place} of {colors:?}");
    }
    ends.solved = ends.solved.strict_add(1);
    let reaches = reached(colors);
    let fades = colors.values.iter().enumerate();
    let own = fades.filter(|(place, value)| {
        matches!(value, ColorValue::Fade { .. }) && reaches[*place][*place]
    });
    if own.count() > 1 {
        ends.with_own_fades = ends.with_own_fades.strict_add(1);
    }
}

// ADR 0027, "Which colours count": the sets are the smallest that meet the rules.
#[test]
fn any_values_have_the_smallest_sets_that_meet_the_rules() {
    let mut numbers = Numbers(0x2745_1c0d_9f3a_6b81);
    let mut ends = Ends::default();
    for round in 0..15_000_usize {
        let count = numbers.below(24).strict_add(2);
        let colors = any_colors(&mut numbers, (count, round.strict_rem(4)), true);
        check_against_slowly(&colors, &mut ends);
    }
    // Some with many more values, so with larger groups or more colours.
    for _ in 0..150 {
        let colors = any_colors(&mut numbers, (60, 0), true);
        check_against_slowly(&colors, &mut ends);
        let mixing = any_colors(&mut numbers, (250, 3), false);
        check_against_slowly(&mixing, &mut ends);
    }
    assert!(ends.solved > 2_000, "{ends:?}");
    assert!(ends.with_own_fades > 100, "{ends:?}");
    assert!(ends.by_history > 200, "{ends:?}");
    assert!(ends.by_loop > 50, "{ends:?}");
    assert!(ends.too_many > 20, "{ends:?}");
}

/// Expands `code`, and gives the colours it has got to, and how that ended.
fn expanded(code: &str) -> (Colors, Result<(), String>) {
    let source = format!("chartscript 1\nindicator \"t\"\n{code}\n");
    let tree = parse(&source).unwrap();
    let checked = check(&tree);
    assert!(!checked.has_errors(), "the checker takes it");
    let script = lower(&checked).unwrap();
    let mut expander = Expander::new(&script, &[]).unwrap();
    let end = expander.run();
    let told = |error: CompileError| error.located(&source).to_string();
    (expander.colors, end.map_err(told))
}

/// Checks that solving `colors` asks for each input a fixed number of times. An `Either` or a `mix` has
/// two inputs that [`Colors::size`] doesn't count, and each list of inputs has an end to ask for.
fn check_visits(colors: &Colors) {
    colors.asked.set(0);
    solve(colors).unwrap();
    let inputs_and_ends = colors.size().strict_mul(3);
    let asked = colors.asked.get();
    assert!(
        asked <= inputs_and_ends.strict_mul(5),
        "{asked} for {} values and ways",
        colors.size()
    );
}

/// `count` `state`s that each fade the history of the next one, and the last one that of the first. With
/// `backwards`, that of the one before.
fn states_in_a_ring(count: usize, backwards: bool) -> String {
    let mut code = String::new();
    for index in 0..count {
        writeln!(code, "state s{index} = #{:06x}", index.strict_rem(100)).unwrap();
    }
    for index in 0..count {
        let step = if backwards { count.strict_sub(1) } else { 1 };
        let other = index.strict_add(step).strict_rem(count);
        writeln!(code, "s{index} = fade(s{other}[1], 40%)").unwrap();
    }
    code
}

// ADR 0027, "The work": thousands of `state`s that lead back to each other are visited once each.
#[test]
fn states_that_fade_each_other_are_one_visit() {
    for backwards in [false, true] {
        let (colors, end) = expanded(&states_in_a_ring(4_000, backwards));
        assert_eq!(end, Ok(()));
        assert!(colors.size() > 12_000, "{}", colors.size());
        check_visits(&colors);
    }
}

/// `r` and `s`, records of 64 colours each.
fn two_records() -> String {
    let record = |first: u32| {
        let fields: Vec<String> = (0..64_u32)
            .map(|index| format!("f{index}: #{:06x}", index.strict_add(first)))
            .collect();
        format!("record({})", fields.join(", "))
    };
    format!(
        "let p = close > open\nlet r = {}\nlet s = {}\n",
        record(0),
        record(64)
    )
}

const TOO_MANY_VALUES: &str = "this script's colours take more ways through its code than the \
                               compiler can follow; it passes the limit here; choose colours in \
                               fewer places";

/// Expands `repeated` after [`two_records`], often enough to pass a limit, and gives the colours and the
/// error. A `#` in it is the number of the copy.
fn filled_with(repeated: &str) -> (Colors, String) {
    let copies = 600_000_usize.div_ceil(repeated.len());
    let mut code = two_records();
    for index in 0..copies {
        code.push_str(&repeated.replace('#', &index.to_string()));
    }
    let (colors, end) = expanded(&code);
    (colors, end.unwrap_err())
}

/// A function that assigns records of `fields` colours to 50 names, all read further back, wherever ways
/// through the code meet: in an `if`, in a loop and at a `return`.
fn meeting_ways(fields: usize) -> String {
    let record = |color: &str| {
        let written: Vec<String> = (0..fields)
            .map(|index| format!("f{index}: {color}"))
            .collect();
        format!("record({})", written.join(", "))
    };
    let mut code = "fn f(p, r, s) {\n".to_owned();
    for name in 0..50 {
        writeln!(code, "let r{name} = r\nlet h{name} = r{name}[1]").unwrap();
    }
    for _ in 0..20 {
        code.push_str("for i in 0..2 {\nif p {\n");
        for name in 0..50 {
            writeln!(code, "r{name} = s").unwrap();
        }
        code.push_str("}\nif p { return 1 }\n}\n");
    }
    writeln!(code, "return 2\n}}\nlet p = close > open").unwrap();
    for call in 0..200 {
        let (r, s) = (record("up"), record("down"));
        writeln!(code, "let y{call} = f(p, {r}, {s})").unwrap();
    }
    code
}

// ADR 0027, "The work": the scripts that make the most colour values for their operations stop at the
// limit, so the memory they take is bounded.
#[test]
fn the_worst_scripts_stop_at_the_limit() {
    // Copying 7 fields costs 1, and 64 cost 8.
    for (fields, place) in [
        (7, "Line 104, column 1 (in f, called on line 1235)"),
        (64, "Line 159, column 1 (in f, called on line 1210)"),
    ] {
        let (colors, end) = expanded(&meeting_ways(fields));
        let error = end.unwrap_err();
        assert_eq!(
            error,
            format!("{place}: {TOO_MANY_VALUES}"),
            "{fields} fields"
        );
        // A step adds at most a value and two ways for each of the 64 fields.
        assert!(colors.size() > MOST_VALUES, "{fields} fields");
        assert!(
            colors.size() <= MOST_VALUES.strict_add(192),
            "{fields} fields"
        );
        check_visits(&colors);
    }
}

// ADR 0027, "The work": a script that only chooses between records reaches the 250,000 operations first.
#[test]
fn choices_stay_below_the_limit() {
    let (colors, error) = filled_with("let x# = if p then r else s\n");
    assert!(error.contains("250,000 operations"), "{error}");
    assert!(colors.size() > 800_000, "{}", colors.size());
    check_visits(&colors);
}

// ADR 0027, "The work": what the limit is in bytes. The compiler keeps a value or a way, a set, whether
// it's done, and for each of two searches the lowest number, the open values and the way there.
#[test]
fn a_colour_value_takes_at_most_104_bytes() {
    let searches = 2 * (2 * size_of::<u32>() + size_of::<Visit>());
    let value = size_of::<ColorValue>() + size_of::<ColorSet>() + size_of::<bool>();
    assert_eq!(size_of::<ColorSet>(), 32);
    assert!(value + searches <= 104, "{}", value + searches);
    assert_eq!(NOTHING, 0, "one value for everything without a colour");
}
