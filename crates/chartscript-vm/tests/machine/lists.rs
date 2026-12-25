//! Lists: what their methods do, and what a tick leaves of a change (LANGUAGE.md §5, BUILTINS.md §12; ADR 0014,
//! "Lists"; ADR 0017).

use chartscript_vm::{Machine, Pass, RunErrorKind, UNITS_PER_RUN, Value};

use crate::runs::{check_bars, machine_of, run, script, value_of, written};

// BUILTINS.md §12: `push` adds the newest item, and a full list loses its oldest. A `state` list keeps its items.
#[test]
fn a_state_list_keeps_its_newest_items() {
    let code = "\
state xs = list(capacity: 3)
let before = xs.size()
let last = xs.at(0)
xs.push(close)
let after = xs.size()
let newest = xs.at(0)
let oldest = xs.at(2)
let gone = xs.at(3)";
    check_bars(
        code,
        &[1.0, 2.0, 3.0, 4.0, 5.0],
        &[
            ("before", "0 1 2 3 3"),
            ("last", "na 1 2 3 4"),
            ("after", "1 2 3 3 3"),
            ("newest", "1 2 3 4 5"),
            ("oldest", "na na 1 2 3"),
            ("gone", "na na na na na"),
        ],
    );
}

// BUILTINS.md §12: a list declared with `let` starts empty wherever its declaration runs, in a loop too.
#[test]
fn a_let_list_starts_empty_each_time() {
    let code = "\
let xs = list(capacity: 3)
xs.push(close)
let n = xs.size()
let most = 0
for i in 0..4 {
    let ys = list(capacity: 5)
    for j in 0..i { ys.push(j) }
    most = most * 10 + ys.size()
}";
    check_bars(code, &[1.0, 2.0], &[("n", "1 1"), ("most", "123 123")]);
}

// BUILTINS.md §12: `set` replaces, `remove` moves the older items up a place, and `clear` leaves none. Each digit is
// an item, the newest first. `close` is the place that `remove` takes.
#[test]
fn a_list_changes_in_place() {
    let code = "\
let xs = list(capacity: 5)
for i in 1..=5 { xs.push(i) }
fn digits(a, b, c, d, e) = (((a * 10 + b) * 10 + c) * 10 + d) * 10 + e
let full = digits(xs.at(0), xs.at(1), xs.at(2), xs.at(3), xs.at(4))
xs.set(1, 9)
xs.set(4, 8)
let set = digits(xs.at(0), xs.at(1), xs.at(2), xs.at(3), xs.at(4))
xs.remove(close)
let left = xs.size()
let removed = digits(xs.at(0) ?? 0, xs.at(1) ?? 0, xs.at(2) ?? 0, xs.at(3) ?? 0, xs.at(4) ?? 0)
xs.push(7)
let pushed = digits(xs.at(0), xs.at(1), xs.at(2), xs.at(3), xs.at(4) ?? 0)
xs.clear()
let none = xs.size()";
    check_bars(
        code,
        &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
        &[
            ("full", "54321 54321 54321 54321 54321 54321"),
            ("set", "59328 59328 59328 59328 59328 59328"),
            ("left", "4 4 4 4 4 5"),
            ("removed", "93280 53280 59280 59380 59320 59328"),
            ("pushed", "79328 75328 75928 75938 75932 75932"),
            ("none", "0 0 0 0 0 0"),
        ],
    );
}

// LANGUAGE.md §5: nothing is ever put in the list, so nothing but the reads says what its items are. Each field has its
// type's empty value.
#[test]
fn a_list_that_nothing_is_put_in() {
    let code = "\
let xs = list(capacity: 2)
fn both(p) = (p.a ?? 1) + (p.b.c ?? 2)
fn item() {
    state own = list(capacity: 2)
    return own.at(0)
}
let x = xs.at(0).price
let kept = value_when(close > 1, xs.at(0)).price ?? 7
let added = both(xs.at(0))
let given = item().inner.price[1] ?? 9
let branch = if xs.at(1).up then 1 else 2
let passes = 0
for y in xs { passes += y.price }";
    check_bars(
        code,
        &[1.0, 2.0],
        &[
            ("x", "na na"),
            ("kept", "7 7"),
            ("added", "3 3"),
            ("given", "9 9"),
            ("branch", "2 2"),
            ("passes", "0 0"),
        ],
    );
}

// BUILTINS.md §12: a computed place is rounded down. One that's `na`, below 0 or past the oldest item gives the
// empty value in `at`, and does nothing in `set` and `remove`.
#[test]
fn a_place_outside_the_list_does_nothing() {
    for (place, inside) in [
        ("close - 1", Some(0)),
        ("close + 0.9", Some(1)),
        ("close - 1.5", None),
        ("close / 0", None),
        ("na + close", None),
        ("close + 1", None),
        ("close * 1e300", None),
        ("close + 4_294_967_295", None),
    ] {
        let code = format!(
            "\
let xs = list(capacity: 3)
xs.push(5)
xs.push(6)
let i = {place}
let at = xs.at(i)
let empty = list(capacity: 2)
let none = empty.at(i)
empty.set(i, 1)
empty.remove(i)
xs.set(i, 7)
let after_set = xs.at(0) * 10 + xs.at(1)
xs.remove(i)
let size = xs.size()
let still_empty = empty.size()"
        );
        let expected = match inside {
            Some(0) => ["6", "75", "1"],
            Some(_) => ["5", "67", "1"],
            None => ["na", "65", "2"],
        };
        check_bars(
            &code,
            &[1.0],
            &[
                ("at", expected[0]),
                ("after_set", expected[1]),
                ("size", expected[2]),
                ("none", "na"),
                ("still_empty", "0"),
            ],
        );
    }
}

// LANGUAGE.md §5: an item past the end is empty, as each type has it, and each field of a record.
#[test]
fn an_empty_item_has_the_empty_value_of_its_type() {
    let code = "\
let sides = list(capacity: 2)
let bools = list(capacity: 2)
let colors = list(capacity: 2)
let records = list(capacity: 2)
let no_side = sides.at(0)
let no_bool = bools.at(0)
let no_color = colors.at(0)
let r = records.at(0)
let no_field = r.inner.up
let no_number = records.at(1).price
sides.push(short)
bools.push(true)
colors.push(up)
records.push(record(price: close, inner: record(up: true, by: 3)))
let a_side = sides.at(0)
let a_bool = bools.at(0)
let a_color = colors.at(0) == up
let nested = records.at(0).inner.by
let whole = records.at(0)
let a_field = whole.inner.up";
    check_bars(
        code,
        &[4.0],
        &[
            ("no_side", "Flat"),
            ("no_bool", "false"),
            ("no_color", "na"),
            ("no_field", "false"),
            ("no_number", "na"),
            ("a_side", "Short"),
            ("a_bool", "true"),
            ("a_color", "true"),
            ("nested", "3"),
            ("a_field", "true"),
        ],
    );
}

// BUILTINS.md §12: `for item in xs` goes from the newest to the oldest, and a loop inside another over the same
// list has a place of its own. LANGUAGE.md §9: a `return` leaves it. Each digit of `pairs` is `a - b + 2`.
#[test]
fn a_for_visits_the_items_newest_first() {
    let code = "\
fn first_above(level) {
    let own = list(capacity: 4)
    for i in 1..=4 { own.push(i) }
    for item in own {
        if item < level { return item }
    }
    return 0
}
let xs = list(capacity: 3)
let none = 0
for x in xs { none = 1 }
for i in 1..=4 { xs.push(record(n: i, even: i == 2 or i == 4)) }
let order = 0
let evens = 0
for x in xs {
    order = order * 10 + x.n
    if x.even { evens += 1 }
}
let pairs = 0
for a in xs { for b in xs { pairs = pairs * 10 + a.n - b.n + 2 } }
let below = first_above(3) * 10 + first_above(0)";
    check_bars(
        code,
        &[1.0],
        &[
            ("none", "0"),
            ("order", "432"),
            ("evens", "2"),
            ("pairs", "234123012"),
            ("below", "20"),
        ],
    );
}

// LANGUAGE.md §9: each call of a function has lists of its own, and so has each pass of a loop that keeps state.
#[test]
fn each_copy_of_the_code_has_its_own_lists() {
    let code = "\
fn seen(x) {
    state xs = list(capacity: 5)
    if x > 2 { xs.push(x) }
    return xs.size()
}
let a = seen(close)
let b = seen(close + 1)
let c = 0
for i in 0..3 { c = c * 10 + seen(close + i) }";
    check_bars(
        code,
        &[1.0, 2.0, 3.0],
        &[("a", "0 0 1"), ("b", "0 1 2"), ("c", "1 12 123")],
    );
}

// LANGUAGE.md §5: an item that was read has a history, as any value.
#[test]
fn what_a_list_gives_has_a_history() {
    let code = "\
state xs = list(capacity: 2)
xs.push(record(price: close, twice: close * 2))
let before = xs.at(0).price[1]
let older = xs.at(0)[2].twice
let n = xs.size()[1]";
    check_bars(
        code,
        &[1.0, 2.0, 3.0],
        &[("before", "na 1 2"), ("older", "na na 2"), ("n", "na 1 2")],
    );
}

/// What a bar of [`changing`] does to its list: `close` picks it.
#[derive(Clone, Copy, Debug)]
enum Change {
    Push(f64),
    Set(u32),
    Remove(u32),
    Clear,
    /// Clears it and pushes twice.
    Refill,
    /// Changes it, and then runs out of fuel.
    Fail,
    None,
}

impl Change {
    /// The one that `number` picks, of a list of `capacity`.
    fn picked(number: u32, capacity: u32) -> Self {
        let place = number.strict_div(16).strict_rem(capacity.strict_add(1));
        match number.strict_rem(16) {
            0..=6 => Self::Push(f64::from(number.strict_rem(97))),
            7 | 8 => Self::Set(place),
            9..=11 => Self::Remove(place),
            12 => Self::Clear,
            13 => Self::Refill,
            // It runs through all of its fuel, so there are few.
            14 if number.strict_rem(5) == 0 => Self::Fail,
            _ => Self::None,
        }
    }

    /// The close that makes the script do it.
    fn close(self) -> f64 {
        match self {
            Self::Push(item) => item,
            Self::Set(place) => 100.0 + f64::from(place),
            Self::Remove(place) => 200.0 + f64::from(place),
            Self::Clear => 300.0,
            Self::Refill => 301.0,
            Self::Fail => 302.0,
            Self::None => 303.0,
        }
    }

    /// Does it to `items`, the newest first, of a list that holds `capacity`.
    fn make(self, items: &mut Vec<f64>, capacity: u32) {
        let index = |place: u32| usize::try_from(place).unwrap();
        match self {
            Self::Push(item) => items.insert(0, item),
            Self::Set(place) => {
                if let Some(item) = items.get_mut(index(place)) {
                    *item = -1.0;
                }
            }
            Self::Remove(place) => {
                if index(place) < items.len() {
                    items.remove(index(place));
                }
            }
            Self::Clear => items.clear(),
            Self::Refill => *items = vec![-3.0, -2.0],
            Self::Fail => panic!("it leaves nothing"),
            Self::None => {}
        }
        items.truncate(index(capacity));
    }
}

/// A script that does to a list of `capacity` what the close says, with records so that both files have items.
/// [`Change::close`] has the same numbers. `set` writes -1, and a refill pushes -2 and then -3.
fn changing(capacity: u32) -> String {
    let reads: Vec<String> = (0..=capacity)
        .map(|place| {
            format!("let at{place} = xs.at({place}).a\nlet flag{place} = xs.at({place}).b\n")
        })
        .collect();
    script(&format!(
        "\
state xs = list(capacity: {capacity})
fn item(a) = record(a: a, b: a < 50)
if close < 100 {{ xs.push(item(close)) }}
else if close < 200 {{ xs.set(close - 100, item(-1)) }}
else if close < 300 {{ xs.remove(close - 200) }}
else if close == 300 {{ xs.clear() }}
else if close == 301 {{
    xs.clear()
    xs.push(item(-2))
    xs.push(item(-3))
}} else if close == 302 {{
    xs.remove(0)
    xs.push(item(9))
    for i in 0..2_000_000 {{ xs.set(0, item(i)) }}
}}
let size = xs.size()
{}",
        reads.concat()
    ))
}

/// Checks that the list of `machine`, which ran [`changing`], has `items`.
fn check_items(machine: &Machine, source: &str, items: &[f64], capacity: u32) {
    let read = |name: &str| written(value_of(machine, source, name));
    assert_eq!(read("size"), items.len().to_string(), "{items:?}");
    for place in 0..=capacity {
        let item = items.get(usize::try_from(place).unwrap());
        let expected = item.map_or_else(|| String::from("na"), f64::to_string);
        assert_eq!(
            read(&format!("at{place}")),
            expected,
            "{place} of {items:?}"
        );
        let flag = item.is_some_and(|value| *value < 50.0);
        assert_eq!(
            read(&format!("flag{place}")),
            flag.to_string(),
            "{place} of {items:?}"
        );
    }
}

// LANGUAGE.md §12: ticks leave nothing behind, also one that fails, and a reload gives the same. The items are
// compared with a plain list, over changes at every place while the list goes round (ADR 0014, "Lists").
#[test]
fn a_list_does_what_a_plain_one_does_and_ticks_leave_nothing() {
    for capacity in [1, 2, 3, 5] {
        let source = changing(capacity);
        let mut live = machine_of(&source);
        let mut reloaded = machine_of(&source);
        let mut items: Vec<f64> = Vec::new();
        let mut seed = 7_u32;
        let mut next = || {
            // The upper bits of a linear generator (Knuth, "The Art of Computer Programming", 3.2.1).
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            seed.wrapping_shr(12)
        };
        for bar in 0..200 {
            for _ in 0..next().strict_rem(4) {
                let change = Change::picked(next(), capacity);
                let result = run(&mut live, change.close(), Pass::Tick);
                if matches!(change, Change::Fail) {
                    assert_eq!(result.unwrap_err().kind, RunErrorKind::OutOfFuel);
                    assert_eq!(live.units_spent(), UNITS_PER_RUN);
                    continue;
                }
                result.unwrap();
                let mut on_tick = items.clone();
                change.make(&mut on_tick, capacity);
                check_items(&live, &source, &on_tick, capacity);
            }
            let mut change = Change::picked(next(), capacity);
            if matches!(change, Change::Fail) {
                change = Change::None;
            }
            change.make(&mut items, capacity);
            run(&mut live, change.close(), Pass::Close).unwrap();
            run(&mut reloaded, change.close(), Pass::Close).unwrap();
            check_items(&live, &source, &items, capacity);
            check_items(&reloaded, &source, &items, capacity);
            assert_eq!(
                live.units_spent(),
                reloaded.units_spent(),
                "the ticks of bar {bar} cost its last run nothing (ADR 0023)"
            );
        }
        live.restart();
        run(&mut live, Change::None.close(), Pass::Tick).unwrap();
        check_items(&live, &source, &[], capacity);
        run(&mut live, 5.0, Pass::Close).unwrap();
        check_items(&live, &source, &[5.0], capacity);
    }
}

// LANGUAGE.md §12: a closing run that fails stops the script, and a restart starts with an empty list again.
#[test]
fn a_restart_empties_a_list_after_a_failed_close() {
    let source = changing(3);
    let mut machine = machine_of(&source);
    run(&mut machine, 4.0, Pass::Close).unwrap();
    run(&mut machine, Change::Fail.close(), Pass::Close).unwrap_err();
    machine.restart();
    run(&mut machine, Change::None.close(), Pass::Close).unwrap();
    check_items(&machine, &source, &[], 3);
}

// BUILTINS.md §12: the most items a list holds. It has gone round here, so its oldest item is in the middle of the
// ring when items go from both ends and from between.
#[test]
fn the_longest_list_goes_round() {
    let code = "\
state xs = list(capacity: 10_000)
for i in 0..4_000 { xs.push(bar_index * 4_000 + i) }
let size = xs.size()
let newest = xs.at(0)
let oldest = xs.at(9_999)
let gone = xs.at(10_000)
if close == 2 {
    xs.remove(0)
    xs.remove(xs.size() - 1)
    xs.remove(5_000)
}
let left = xs.size()
let first = xs.at(0)
let before = xs.at(4_999)
let after = xs.at(5_000)
let last = xs.at(xs.size() - 1)";
    check_bars(
        code,
        &[1.0, 1.0, 1.0, 2.0, 1.0],
        &[
            ("size", "4000 8000 10000 10000 10000"),
            ("newest", "3999 7999 11999 15999 19999"),
            ("oldest", "na na 2000 6000 9998"),
            ("gone", "na na na na na"),
            ("left", "4000 8000 10000 9997 10000"),
            ("first", "3999 7999 11999 15998 19999"),
            // On the fourth bar the `remove` took 10,998, between these two.
            ("before", "na 3000 7000 10999 14999"),
            ("after", "na 2999 6999 10997 14998"),
            ("last", "0 0 2000 6001 9998"),
        ],
    );
}

/// The units of a run at `close` that closes its bar.
fn units(machine: &mut Machine, close: f64) -> u32 {
    run(machine, close, Pass::Close).unwrap();
    machine.units_spent()
}

// LANGUAGE.md §8 and ADR 0023: the first change that a run makes to a `state` list adds 1 for every 8 values it
// held when the last bar closed.
#[test]
fn the_first_change_of_a_state_list_pays_for_its_copy() {
    // Each item has 2 values. A bar that changes nothing costs `none`. The others add their call: 1, and 1 for each
    // argument.
    let source = script(
        "\
state xs = list(capacity: 100)
let item = record(a: close, b: close)
if close == 1 { for i in 0..15 { xs.push(item) } }
if close == 2 { xs.clear() }
if close == 3 { xs.clear()\nxs.clear() }
if close == 4 { xs.set(500, item) }
if close == 5 { xs.remove(-1 * close) }
if close == 6 { xs.push(item)\nlet n = xs.size() }
let ys = list(capacity: 100)
if close == 7 { for i in 0..40 { ys.push(item) }\nys.remove(3) }",
    );
    let mut machine = machine_of(&source);
    let none = units(&mut machine, 0.0);
    // The loop costs 1, and each pass 1 and the call 2. The list was empty.
    assert_eq!(units(&mut machine, 1.0), none + 1 + 15 * 3);
    assert_eq!(units(&mut machine, 0.0), none, "no change costs nothing");
    // 15 items of 2 values.
    let copy = 30_u32.strict_div(8);
    for (close, calls) in [(4.0, 3), (5.0, 2 + 2), (6.0, 2 + 1 + 1)] {
        let mut same = machine.clone();
        assert_eq!(units(&mut same, close), none + calls + copy, "{close}");
    }
    assert_eq!(units(&mut machine.clone(), 2.0), none + 1 + copy);
    assert_eq!(
        units(&mut machine.clone(), 3.0),
        none + 2 + copy,
        "once a run"
    );
    assert_eq!(units(&mut machine, 2.0), none + 1 + copy);
    assert_eq!(units(&mut machine, 2.0), none + 1, "it held nothing");
    // A `let` list pays only for the 36 items it moves.
    let filled = 1 + 40 * 3;
    assert_eq!(units(&mut machine, 7.0), none + filled + 2 + 9);
}

// ADR 0023: a run that runs out pays for a list's items before it touches them, and says where, in a function too.
#[test]
fn a_run_can_run_out_in_a_change() {
    let source = script(
        "\
fn drop_all(count) {
    let xs = list(capacity: 10_000)
    for i in 0..count { xs.push(record(a: i, b: i, c: i, d: i, e: i, f: i, g: i, h: i)) }
    for i in 0..count { xs.remove(0) }
    return xs.size()
}
let left = drop_all(close)",
    );
    let mut machine = machine_of(&source);
    run(&mut machine, 1_000.0, Pass::Close).unwrap();
    assert_eq!(value_of(&machine, &source, "left"), Value::Number(0.0));
    let error = run(&mut machine, 2_000.0, Pass::Tick).unwrap_err();
    assert_eq!(
        error.located(&source).to_string(),
        "Line 6, column 25 (in drop_all, called on line 9): the script ran out of fuel on bar 1; each run of a \
         bar gets 1,000,000 units"
    );
    assert_eq!(machine.units_spent(), UNITS_PER_RUN);
}

/// Functions that the tests below share: one writes the items of a list as digits, the newest first, and one gives one
/// of two lists.
const LIST_FUNCTIONS: &str = "\
fn digits(xs) {
    let written = 0
    for x in xs { written = written * 10 + x }
    return written
}
fn pick(p, a, b) {
    if p { return a }
    return b
}
";

// LANGUAGE.md §5, BUILTINS.md §12: `let copy = xs` copies the items into a list of its own with the same capacity. The
// list has gone round here, so its items don't start in the first row.
#[test]
fn a_copy_is_a_list_of_its_own() {
    let code = format!(
        "{LIST_FUNCTIONS}\
let xs = list(capacity: 3)
for i in 1..=5 {{ xs.push(i) }}
let copy = xs
let same = digits(copy)
copy.push(6)
copy.push(7)
xs.remove(1)
xs.set(0, 9)
let changed = digits(copy)
let original = digits(xs)
let empty = list(capacity: 2)
let none = empty
let size = none.size()
none.push(1)
none.push(2)
none.push(3)
let filled = digits(none)"
    );
    check_bars(
        &code,
        &[1.0, 2.0],
        &[
            ("same", "543 543"),
            ("changed", "765 765"),
            ("original", "93 93"),
            ("size", "0 0"),
            ("filled", "32 32"),
        ],
    );
}

// BUILTINS.md §12: a copy has the capacity of the list it copies, also where that's known only when the script runs.
#[test]
fn a_copy_of_one_of_two_lists_has_its_capacity() {
    let code = format!(
        "{LIST_FUNCTIONS}\
let small = list(capacity: 2)
let large = list(capacity: 4)
for i in 1..=4 {{
    small.push(i)
    large.push(i)
}}
let copy = if close > 1 then small else large
let same = digits(copy)
copy.push(5)
copy.push(6)
let pushed = digits(copy)
copy.remove(1)
let removed = digits(copy)
copy.push(7)
copy.push(8)
let full = digits(copy)
let again = copy
again.push(9)
let of_copy = digits(again)
state kept = pick(close > 1, small, large)
kept.push(bar_index)
let of_state = digits(kept)"
    );
    check_bars(
        &code,
        &[1.0, 2.0],
        &[
            ("same", "4321 43"),
            ("pushed", "6543 65"),
            ("removed", "643 6"),
            ("full", "8764 87"),
            ("of_copy", "9876 98"),
            // It keeps the capacity it got on the first bar, whose newest item is 0, which doesn't show in 432.
            ("of_state", "432 1043"),
        ],
    );
}

// LANGUAGE.md §5: a `state` gets its first value on the first bar, and a tick of that bar leaves nothing (§12).
#[test]
fn a_state_copies_a_list_on_the_first_bar_only() {
    let source = script(&format!(
        "{LIST_FUNCTIONS}\
let now = list(capacity: 3)
now.push(close)
now.push(close + 4)
state kept = now
let before = digits(kept)
kept.push(close)
let after = digits(kept)"
    ));
    let mut live = machine_of(&source);
    let mut reloaded = machine_of(&source);
    for (close, before, after) in [(1.0, "51", "151"), (2.0, "151", "215"), (3.0, "215", "321")] {
        for tick in [4.0, 3.0] {
            run(&mut live, tick, Pass::Tick).unwrap();
        }
        for machine in [&mut live, &mut reloaded] {
            run(machine, close, Pass::Close).unwrap();
            let read = |name: &str| written(value_of(machine, &source, name));
            assert_eq!([read("before"), read("after")], [before, after], "{close}");
        }
        assert_eq!(live.units_spent(), reloaded.units_spent(), "at {close}");
    }
}

// LANGUAGE.md §5: a list is a value. A function takes and gives one, an `if` expression chooses one, and `list(…)` needs
// no name.
#[test]
fn functions_and_choices_give_lists() {
    let code = format!(
        "{LIST_FUNCTIONS}\
fn first(count) {{
    let own = list(capacity: 3)
    for i in 1..=count {{ own.push(i) }}
    return own
}}
fn same(xs) = xs
let xs = list(capacity: 3)
let ys = list(capacity: 3)
for i in 1..=3 {{
    xs.push(i)
    ys.push(i + 3)
}}
let picked = digits(pick(close > 1, xs, ys))
let item = pick(close > 1, xs, ys).at(0)
let made = first(close).size()
let two = first(2).at(1) * 10 + first(3).at(0)
let nested = digits(pick(true, same(same(first(2))), first(3)))
let chosen = digits(if close == 1 then xs else if close == 2 then ys else first(1))
let place = (if close > 1 then xs else ys).at(close)
let unnamed = list(capacity: 3).size()
let nothing = list(capacity: 3).at(0)
let passed = digits(list(capacity: 3))
let earlier = same(xs).at(0)[1]"
    );
    check_bars(
        &code,
        &[1.0, 2.0, 3.0],
        &[
            ("picked", "654 321 321"),
            ("item", "6 3 3"),
            ("made", "1 2 3"),
            ("two", "13 13 13"),
            ("nested", "21 21 21"),
            ("chosen", "321 654 1"),
            ("place", "5 1 na"),
            ("unnamed", "0 0 0"),
            ("nothing", "na na na"),
            ("passed", "0 0 0"),
            ("earlier", "na 3 3"),
        ],
    );
}

// ADR 0014, "Lists": items with values in both files go with a list, and one field of an item is read alone.
#[test]
fn a_list_of_records_is_a_value() {
    let code = "\
fn same(xs) = xs
state xs = list(capacity: 2)
xs.push(record(price: close, inner: record(up: close > 1, by: close * 2)))
let copy = xs
copy.push(record(price: 0, inner: record(up: false, by: 0)))
let price = copy.at(1).price
let up = same(copy).at(1).inner.up
let by = (if close > 0 then copy else xs).at(1).inner.by
let before = same(xs).at(0).price[1]";
    check_bars(
        code,
        &[1.0, 2.0],
        &[
            ("price", "1 2"),
            ("up", "false true"),
            ("by", "2 4"),
            ("before", "na 1"),
        ],
    );
}

// BUILTINS.md §12: a `for` over an `if` expression or a call of the script's function goes over the items there were when
// it started, whatever its body does to the list.
#[test]
fn a_for_over_a_choice_goes_over_a_copy() {
    let code = format!(
        "{LIST_FUNCTIONS}\
let xs = list(capacity: 3)
let ys = list(capacity: 3)
for i in 1..=3 {{ xs.push(i) }}
let seen = 0
for x in if close > 0 then xs else ys {{
    seen = seen * 10 + x
    xs.push(x + 3)
}}
let left = digits(xs)
let passes = 0
for x in (pick(close > 0, xs, ys)) {{
    xs.clear()
    passes += 1
}}
let none = xs.size()"
    );
    check_bars(
        &code,
        &[1.0],
        &[
            ("seen", "321"),
            ("left", "456"),
            ("passes", "3"),
            ("none", "0"),
        ],
    );
}

// ADR 0023: a copy adds 1 for every 8 values the list holds, a `state` on every run. So does a `for` directly over a
// call or an `if`. Passing a list on, choosing one and a `return` copy nothing.
#[test]
fn a_copy_pays_for_the_items_there_are() {
    // `xs` has 15 records of two numbers, so 30 values. `same(xs)` costs 2 for the call and 1 for its `= …`.
    let copied = 30_u32.strict_div(8);
    for (code, units) in [
        ("let copy = xs", 1 + copied),
        ("state copy = xs", 1 + copied),
        ("let copy = same(xs)", 2 + 1 + 1 + copied),
        ("let n = same(xs).size()", 2 + 1 + 1 + 1),
        ("let n = (if close > 1 then xs else xs).size()", 2 + 1 + 1),
        ("for x in xs { }", 1 + 15),
        ("for x in same(xs) { }", 2 + 1 + 1 + copied + 15),
        (
            "for x in (if close > 1 then xs else xs) { }",
            2 + 1 + copied + 15,
        ),
    ] {
        let units_of = |added: &str| {
            let source = script(&format!(
                "\
fn same(a) = a
let xs = list(capacity: 100)
for i in 0..15 {{ xs.push(record(a: close, b: close)) }}
{added}"
            ));
            let mut machine = machine_of(&source);
            let first = self::units(&mut machine, 2.0);
            assert_eq!(self::units(&mut machine, 2.0), first, "`{added}` again");
            first
        };
        assert_eq!(units_of(code) - units_of(""), units, "`{code}`");
    }
}

// ADR 0023: a run that runs out in a copy says so at the copy, and leaves nothing of it. Each bar pushes 5,000 records
// of 8 values. A copy costs 5,000 units on the first bar and 10,000 on the second, where 200 copies pass 1,000,000.
#[test]
fn a_run_can_run_out_in_a_copy() {
    let source = script(
        "\
state xs = list(capacity: 10_000)
let r = record(a: 1, b: 1, c: 1, d: 1, e: 1, f: 1, g: 1, h: 1)
for i in 0..5_000 { xs.push(r) }
let size = 0
for i in 0..close {
    let copy = xs
    size += copy.size()
}",
    );
    let mut machine = machine_of(&source);
    run(&mut machine, 10.0, Pass::Close).unwrap();
    assert_eq!(value_of(&machine, &source, "size"), Value::Number(50_000.0));
    let error = run(&mut machine, 200.0, Pass::Tick).unwrap_err();
    assert_eq!(
        error.located(&source).to_string(),
        "Line 8, column 5: the script ran out of fuel on bar 1; each run of a bar gets 1,000,000 units"
    );
    assert_eq!(machine.units_spent(), UNITS_PER_RUN);
    run(&mut machine, 1.0, Pass::Close).unwrap();
    assert_eq!(value_of(&machine, &source, "size"), Value::Number(10_000.0));
}
