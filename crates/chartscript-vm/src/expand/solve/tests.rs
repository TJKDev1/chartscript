//! [`solve`] against a slow and simple reading of ADR 0027, and what it takes on the worst scripts.

use alloc::string::{String, ToString as _};
use alloc::vec::Vec;
use alloc::{format, vec};
use core::fmt::Write as _;

use chartscript_check::check;
use chartscript_syntax::{Span, parse};

use super::super::Expander;
use super::super::colors::{ColorValue, Colors, Made, NOTHING};
use super::{most_asks, solve};
use crate::colors::{Color, ColorId, ColorSet, ColorTable, Paint, WrittenColor};
use crate::error::CompileErrorKind;
use crate::lower::lower;
use crate::program::Origin;
use crate::{MAX_OPERATIONS, Settings};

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

/// `count` values that get colours from each other in any way. As in a script, only a name gets them from
/// later values, and with `feeds_back` false it doesn't either. `mixes` of 8 are mixes.
fn any_colors(numbers: &mut Numbers, (count, mixes): (usize, usize), feeds_back: bool) -> Colors {
    let mut colors = Colors::new(&[], &[]);
    let mut names = Vec::new();
    for place in 1..count {
        let (a, b) = (numbers.place(place), numbers.place(place));
        let amount = [0.25, 0.5, 1.0][numbers.below(3)];
        let made = if numbers.below(8) < mixes {
            let share = amount;
            Made::Mix { a, b, share }
        } else {
            match numbers.below(8) {
                0..=2 => {
                    let paint = Paint::Rgb([0, 0, u8::try_from(numbers.below(4)).unwrap()]);
                    let opacity = amount;
                    Made::Written(WrittenColor { paint, opacity })
                }
                3 | 4 => Made::Fade {
                    x: a,
                    opacity: amount,
                },
                5 => {
                    colors.add(ColorValue::Either(a, b));
                    continue;
                }
                _ => {
                    names.push(colors.add(ColorValue::NAME));
                    continue;
                }
            }
        };
        colors.make(made, origin_of(colors.makers.len()));
    }
    for name in names {
        for _ in 0..numbers.below(6) {
            let end = if feeds_back {
                count
            } else {
                usize::try_from(name).unwrap()
            };
            colors.add_link(name, numbers.place(end));
        }
    }
    colors
}

/// Every input of the value at `place`.
fn inputs(colors: &Colors, place: usize) -> Vec<usize> {
    let value = colors.values[place];
    let mut found = Vec::new();
    let mut cursor = Colors::first_input(value);
    // No value has more, so a mistake ends too.
    for _ in 0..colors.links.len().strict_add(3) {
        let Some(input) = colors.input(value, cursor) else {
            break;
        };
        found.push(usize::try_from(input.value).unwrap());
        cursor = input.next;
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

/// What makes the colours of `value`, if an operation does, and its place among the makers.
fn maker_of(colors: &Colors, value: ColorValue) -> Option<(usize, Made)> {
    let ColorValue::Made(maker) = value else {
        return None;
    };
    let place = usize::try_from(maker).unwrap();
    Some((place, colors.makers[place].made))
}

/// The first `mix` that takes its own colour.
fn first_feeding_back(colors: &Colors) -> Option<usize> {
    let reaches = reached(colors);
    let mut own = Vec::new();
    for (place, value) in colors.values.iter().enumerate() {
        if let Some((maker, Made::Mix { .. })) = maker_of(colors, *value)
            && reaches[place][place]
        {
            own.push(maker);
        }
    }
    own.into_iter().min()
}

/// The colours of the value at `place`, for the sets the others have so far. `None` if the table is full.
fn colors_so_far(
    colors: &Colors,
    place: usize,
    sets: &[ColorSet],
    table: &mut ColorTable,
) -> Option<ColorSet> {
    let from = inputs(colors, place);
    let mut set = ColorSet::default();
    match maker_of(colors, colors.values[place]) {
        None => {
            for input in from {
                set.add_all(sets[input]);
            }
        }
        Some((_, Made::Written(color))) => set.insert(table.place(Color::Written(color))?),
        Some((_, Made::Fade { opacity, .. })) => {
            for color in sets[from[0]].iter() {
                let faded = table.faded(color, opacity).unwrap();
                set.insert(table.place(faded)?);
            }
        }
        Some((_, Made::Mix { share, .. })) => {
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
    Some(set)
}

/// Applies every rule to every value until nothing changes. `None` if the table is too small.
fn slowly(colors: &Colors) -> Option<(ColorTable, Vec<ColorSet>)> {
    let mut table = ColorTable::default();
    let mut sets = vec![ColorSet::default(); colors.values.len()];
    let mut changes = true;
    while changes {
        changes = false;
        for place in 0..colors.values.len() {
            let set = colors_so_far(colors, place, &sets, &mut table)?;
            changes |= set != sets[place];
            sets[place] = set;
        }
    }
    Some((table, sets))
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

// A value that gets nothing new, or from two sides the same, is no new one, so it takes no room.
#[test]
fn either_of_a_value_and_nothing_is_that_value() {
    let mut colors = Colors::new(&[], &[]);
    let [a, b] = [0.25, 0.5].map(|opacity| {
        let paint = Paint::Rgb([1, 2, 3]);
        colors.make(Made::Written(WrittenColor { paint, opacity }), origin_of(0))
    });
    let known = colors.values.len();
    for (first, second, expected) in [
        (a, a, a),
        (a, NOTHING, a),
        (NOTHING, b, b),
        (NOTHING, NOTHING, NOTHING),
    ] {
        assert_eq!(colors.either(first, second), expected);
    }
    assert_eq!(colors.values.len(), known, "no new value");
    let both = colors.either(a, b);
    assert_ne!(both, a);
    assert_ne!(both, b);
}

// A name gets nothing from `na` or from itself, so those take no link.
#[test]
fn a_name_links_only_to_what_gives_it_colours() {
    let mut colors = Colors::new(&[], &[]);
    let name = colors.add(ColorValue::NAME);
    let other = colors.add(ColorValue::NAME);
    colors.add_link(name, NOTHING);
    colors.add_link(name, name);
    assert_eq!(colors.links.len(), 0);
    colors.add_link(name, other);
    assert_eq!(colors.links.len(), 1);
}

// Only names, choices and results that can hold a colour take room.
#[test]
fn a_value_without_a_colour_takes_no_room() {
    let (colors, _) = expanded(
        "fn f(a) {\nif a { return a }\nreturn not a\n}\nlet b = close > open\nb = f(b)\n\
         let r = record(x: b, y: 1)\nr = if b then r else record(x: true, y: 2)",
    );
    assert_eq!(colors.values.len(), 1, "nothing");
    let (one, _) = expanded("let c = up\nlet d = c");
    assert_eq!(one.values.len(), 2, "and `up`, which each name has");
    let (some, _) = expanded("let c = up\nc = down");
    assert_eq!(some.values.len(), 4, "nothing, `up`, `down` and `c`");
}

/// How often each end came up in [`check_against_slowly`].
#[derive(Debug, Default)]
struct Ends {
    solved: u32,
    with_own_fades: u32,
    fed_back: u32,
    too_many: u32,
}

fn check_against_slowly(colors: &Colors, ends: &mut Ends) {
    let found = solve(colors);
    if let Some(maker) = first_feeding_back(colors) {
        let refused = found.unwrap_err();
        assert_eq!(refused.kind, CompileErrorKind::MixFeedsBack, "{colors:?}");
        assert_eq!(refused.origin, origin_of(maker), "{colors:?}");
        ends.fed_back = ends.fed_back.strict_add(1);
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
    let values = colors.values.iter().enumerate();
    let own = values.filter(|(place, value)| {
        let made = maker_of(colors, **value);
        matches!(made, Some((_, Made::Fade { .. }))) && reaches[*place][*place]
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
    for _ in 0..200 {
        let colors = any_colors(&mut numbers, (60, 0), true);
        check_against_slowly(&colors, &mut ends);
        let mixing = any_colors(&mut numbers, (250, 3), false);
        check_against_slowly(&mixing, &mut ends);
    }
    assert!(ends.solved > 2_000, "{ends:?}");
    assert!(ends.with_own_fades > 100, "{ends:?}");
    assert!(ends.fed_back > 200, "{ends:?}");
    assert!(ends.too_many > 10, "{ends:?}");
}

/// Expands `code`, and gives its colour values and its operations. It has to compile.
fn expanded(code: &str) -> (Colors, usize) {
    let source = format!("chartscript 1\nindicator \"t\"\n{code}\n");
    let tree = parse(&source).unwrap();
    let checked = check(&tree);
    assert!(!checked.has_errors(), "the checker takes it");
    let script = lower(&checked).unwrap();
    let inputs = Settings::new().values_of(&script.inputs).unwrap();
    let mut expander = Expander::new(&script, &inputs).unwrap();
    expander.run().unwrap();
    let operations = usize::try_from(expander.operations).unwrap();
    (expander.colors, operations)
}

/// Checks that solving `colors` asks for each input a fixed number of times.
fn check_visits(colors: &Colors) {
    colors.asked.set(0);
    solve(colors).unwrap();
    let (asked, most) = (colors.asked.get(), most_asks(colors));
    assert!(asked <= most, "{asked} of at most {most}");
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
        let (colors, _) = expanded(&states_in_a_ring(4_000, backwards));
        assert!(colors.values.len() > 8_000, "{}", colors.values.len());
        check_visits(&colors);
    }
}

/// `r` and `s`, records of `fields` colours each, a function of both, and one that gives either of two lists.
fn with_records(fields: usize, body: &str, calls: usize) -> String {
    let record = |color: &str| {
        let written: Vec<String> = (0..fields)
            .map(|index| format!("f{index}: {color}"))
            .collect();
        format!("record({})", written.join(", "))
    };
    let (r, s) = (record("up"), record("down"));
    let mut code = format!(
        "fn either(p, a, b) {{\nif p {{ return a }}\nreturn b\n}}\nfn f(p, r, s) {{\n{body}\nreturn r\n}}\nlet p = close > open\nlet r = {r}\nlet s = {s}\n"
    );
    for call in 0..calls {
        writeln!(code, "let y{call} = f(p, r, s)").unwrap();
    }
    code
}

// ADR 0027, "The work": a colour value comes from an operation that copies it, and copying 8 costs 1. So
// each unit makes fewer than 8 values and 8 links, and 250,000 make fewer than 2,000,000.
#[test]
fn an_operation_makes_fewer_than_8_values_a_unit() {
    let choice = "let x# = if p then r else s";
    let chain = "let x# = if p then r else if p then s else if p then r else s";
    let unnamed = "let x# = (if p then r else s).f0";
    let assigned = "let x# = r\nx# = s\nif p { x# = r }\nfor i in 0..2 { x# = s }";
    let state = "state x# = r\nif p { x# = s }";
    let returns = "if p { return s }\nif p { return r }";
    let read = "let x# = list(capacity: 1)\nx#.push(r)\nlet y# = x#.at(0)";
    let written = "let x# = list(capacity: 1)\nx#.push(r)\nx#.set(0, s)";
    let visited = "let x# = list(capacity: 1)\nx#.push(r)\nfor y# in x# { }";
    let copied = "let x# = list(capacity: 1)\nx#.push(r)\nlet y# = x#\nlet z# = y#";
    let chosen = "let x# = list(capacity: 1)\nx#.push(r)\nlet y# = list(capacity: 1)\ny#.push(s)\n\
                  let n# = (if p then x# else y#).size()";
    let given = "let x# = list(capacity: 1)\nx#.push(r)\nlet y# = list(capacity: 1)\ny#.push(s)\n\
                 let n# = either(p, x#, y#).size()";
    for fields in [1, 7, 8, 63, 64] {
        let mut most = 0_usize;
        for statement in [
            choice, chain, unnamed, assigned, state, returns, read, written, visited, copied,
            chosen, given,
        ] {
            // A `state` can't come after a `return` (LANGUAGE.md §9), and nothing else is mixed here.
            let body: Vec<String> = (0..50)
                .map(|index| statement.replace('#', &index.to_string()))
                .collect();
            let (colors, operations) = expanded(&with_records(fields, &body.join("\n"), 20));
            let most_of_each = operations.strict_mul(8);
            let (values, links) = (colors.values.len(), colors.links.len());
            assert!(
                values < most_of_each,
                "{values} for {operations}: {statement}"
            );
            assert!(
                links < most_of_each,
                "{links} for {operations}: {statement}"
            );
            most = most.max(values.strict_mul(10).strict_div(operations));
            check_visits(&colors);
        }
        // So the bound is close to what a script can reach.
        assert!(
            fields != 63 || most > 60,
            "{most} tenths for each operation"
        );
    }
}

/// `calls` calls of a function that gives its record of 63 colours to 300 names, which a loop without passes
/// assigns again, so that they cost nothing for that. The record goes from call to call and back through a
/// `state`, with its fields moved by one. So every value leads back to every other.
fn one_large_group(calls: usize) -> String {
    let mut code = String::from("fn kept(x) = (x + 0)[1]\nfn f(r) {\nlet x0 = r\n");
    for name in 1..300_usize {
        writeln!(code, "let x{name} = x{}", name.strict_sub(1)).unwrap();
    }
    code.push_str("let t = 0\nfor i in 0..0 {\nt = kept(t)\n");
    for name in 0..300_usize {
        writeln!(code, "x{name} = r").unwrap();
    }
    code.push_str("}\nreturn x299\n}\n");
    let record = |of: &str, moved: usize| {
        let fields: Vec<String> = (0..63_usize)
            .map(|field| {
                let from = field.strict_add(moved).strict_rem(63);
                format!("f{field}: {}", of.replace('#', &from.to_string()))
            })
            .collect();
        format!("record({})", fields.join(", "))
    };
    writeln!(code, "state s = {}\nlet y0 = f(s[1])", record("up", 0)).unwrap();
    for call in 1..calls {
        writeln!(code, "let y{call} = f(y{})", call.strict_sub(1)).unwrap();
    }
    let last = calls.strict_sub(1);
    writeln!(code, "s = {}", record(&format!("y{last}.f#"), 1)).unwrap();
    code
}

// ADR 0027, "The work": what fewer than 2,000,000 values and links take, with the room that each list really
// has. That's the lists of `Colors` and those of the solver.
#[test]
fn the_values_take_at_most_170_mb() {
    let (colors, operations) = expanded(&one_large_group(100));
    let limit = usize::try_from(MAX_OPERATIONS).unwrap();
    assert!(
        operations > limit.strict_mul(9).strict_div(10),
        "{operations} operations"
    );
    let count = colors.values.len();
    assert!(count > 1_800_000, "{count} values");
    let solved = solve(&colors).unwrap();
    assert_eq!(solved.table.colors().len(), 1, "one group, with `up`");
    let all = solved.bytes_kept.strict_add(colors.bytes());
    assert!(all < 170_000_000, "{all} bytes");
    let sets = limit.strict_mul(8).strict_mul(size_of::<ColorSet>());
    assert_eq!(sets, 64_000_000, "the sets");
}
