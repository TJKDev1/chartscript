//! `state` and history: what's kept from bar to bar, how much, and what it costs (LANGUAGE.md §5, §6
//! and §9; ADR 0014, "Memory"; ADR 0024).

use chartscript_vm::{BarField, InputValue};

use crate::listings::check_listing;
use crate::scripts::{compile_code, compile_source, error_of, error_with, script};

/// The bars each series of numbers keeps, in the order of the listing.
fn bars_kept(code: &str) -> Vec<u32> {
    let listing = compile_code(code).listing().to_string();
    listing
        .lines()
        .filter_map(|line| {
            line.strip_prefix("hn")?
                .split_once(": ")?
                .1
                .split(' ')
                .next()
        })
        .map(|bars| bars.parse().unwrap())
        .collect()
}

// ADR 0014, "Memory": `x[1]` of a `state` is in its slot, so it needs no ring. Every branch leaves the
// value for the next bar at the end.
#[test]
fn a_state_starts_from_what_the_last_bar_left() {
    let code = "\
state streak = 0
if close > open {
    streak = streak[1] + 1
} else {
    streak = 0
}";
    let expected = "\
n0 = 0
n1 = close
n2 = open
n3 = 1
hn0: 0 bars of sn0
0: charge 3
1: start n4, n0, sn0
2: less w0, n2, n1
3: jump_if_false w0, 9
4: charge 3
5: history n6, n4, hn0, n3
6: add n5, n6, n3
7: copy n4, n5
8: jump 11
9: charge 1
10: copy n4, n0
11: save sn0, n4
12: keep hn0, n4
";
    check_listing(code, expected);
}

// ADR 0014, "Memory", and LANGUAGE.md §6: after its first assignment, `peak[0]` is this bar's value.
#[test]
fn a_state_read_further_back_keeps_a_ring() {
    let code = "\
state peak = na
peak = peak[1] + peak[3]
let p = peak[0]";
    let expected = "\
n0 = na
n1 = 1
n2 = 3
n3 = 0
hn0: 3 bars of sn0
0: charge 7
1: start n4, n0, sn0
2: history n6, n4, hn0, n1
3: history n7, n4, hn0, n2
4: add n5, n6, n7
5: copy n4, n5
6: history n6, n4, hn0, n3
7: copy n5, n6
8: save sn0, n4
9: keep hn0, n4
";
    check_listing(code, expected);
}

// ADR 0014, "Memory": the bar's fields need no ring.
#[test]
fn history_of_the_bar_reads_the_inputs() {
    let code = "\
let x = close[1] + hl2[2]
let y = is_closed[1]";
    let expected = "\
n0 = close
n1 = 1
n2 = hl2
n3 = 2
w0 = is_closed
0: charge 6
1: bar_field n5, close, n1
2: bar_field n6, hl2, n3
3: add n4, n5, n6
4: bar_field w2, is_closed, n1
5: copy w1, w2
";
    check_listing(code, expected);
}

// LANGUAGE.md §9: `rate(close, 10)` keeps the 10 bars before this one, of a bar field too.
#[test]
fn a_parameter_keeps_its_own_history() {
    let code = "\
fn rate(src, length) {
    let total = 0
    for i in 0..length {
        total += src[i] - src[i + 1]
    }
    return total / length
}
let r = rate(close, 10)";
    let expected = "\
n0 = close
n1 = 10
n2 = 0
n3 = 1
hn0: 10 bars
0: charge 5
1: copy n5, n2
2: copy n7, n2
3: range_start w0, n7..n1
4: range_next n6, w0, n7, 12
5: charge 6
6: history n9, n0, hn0, n6
7: add n11, n6, n3
8: history n10, n0, hn0, n11
9: subtract n8, n9, n10
10: add n5, n5, n8
11: jump 4
12: charge 3
13: divide n4, n5, n1
14: keep hn0, n0
";
    check_listing(code, expected);
}

// ADR 0007: `p[2].price` is `p.price[2]`, and a read of the whole record is one instruction for each
// file.
#[test]
fn a_record_keeps_the_fields_that_are_read() {
    let code = "\
let p = record(price: high, up: close > open, low: low)
let q = p[2].price
let r = p.up[1]
let s = p[1]";
    let expected = "\
n0 = high
n1 = close
n2 = open
n3 = low
n4 = 2
n5 = 1
hn0: 2 bars
hn1: 2 bars
hw0: 2 bars
0: copy n7, n0
1: charge 12
2: less w0, n2, n1
3: copy n6, n3
4: history n9, n7, hn1, n4
5: copy n8, n9
6: history w2, w0, hw0, n5
7: copy w1, w2
8: history n11, n6, hn0, n5, 2
9: history w3, w0, hw0, n5
10: copy n9, n11, 2
11: copy w2, w3
12: keep hn0, n6, 2
13: keep hw0, w0
";
    check_listing(code, expected);
}

// LANGUAGE.md §9: two calls, two slots, and an early `return` leaves the value for the next bar too.
#[test]
fn each_call_keeps_its_own_state() {
    let code = "\
fn count(c) {
    state n = 0
    if c {
        n = n[1] + 1
        return n
    }
    return 0
}
let a = count(close > open) + count(close < open)";
    let expected = "\
n0 = close
n1 = open
n2 = 0
n3 = 1
hn0: 0 bars of sn0
hn1: 0 bars of sn1
0: charge 5
1: less w0, n1, n0
2: start n6, n2, sn0
3: jump_if_false w0, 10
4: charge 4
5: history n8, n6, hn0, n3
6: add n7, n8, n3
7: copy n6, n7
8: copy n5, n6
9: jump 12
10: charge 1
11: copy n5, n2
12: save sn0, n6            # both ways out leave the value
13: keep hn0, n6
14: charge 5
15: less w1, n0, n1
16: start n7, n2, sn1
17: jump_if_false w1, 24
18: charge 4
19: history n9, n7, hn1, n3
20: add n8, n9, n3
21: copy n7, n8
22: copy n6, n7
23: jump 26
24: charge 1
25: copy n6, n2
26: save sn1, n7
27: keep hn1, n7
28: charge 2
29: add n4, n5, n6
";
    check_listing(code, expected);
}

// LANGUAGE.md §9: an input is the same on every bar, and one the user picks a column for is the bar's.
#[test]
fn history_of_inputs() {
    let code = "\
input n = 3 \"N\"
input src = close \"S\"
let a = n[1] + src[n]";
    let expected = "\
n0 = 3
n1 = 1
n2 = close
hn0: 1 bars
0: charge 4
1: history n4, n0, hn0, n1
2: bar_field n5, close, n0
3: add n3, n4, n5
4: keep hn0, n0
";
    check_listing(code, expected);
}

// ADR 0024: which indexes are bounded, and how many bars they keep.
#[test]
fn a_series_keeps_what_its_indexes_reach() {
    for (index, bars) in [
        // Constants, whatever they're made with.
        ("0", 0),
        ("7", 7),
        ("n", 4),
        ("n * 3 - 1", 11),
        ("20 / n", 5),
        ("n mod 3", 1),
        ("held", 6),
        // The variables of loops.
        ("i", 9),
        ("i + 1", 10),
        ("i * 2", 18),
        ("i * -1 + 9", 9),
        ("-(i - 9)", 9),
        ("j", 12),
        ("i + j", 21),
        ("k", 11),
        ("half", 3),
        ("far", 10),
        // A most below 0 never reads an earlier bar.
        ("i - 20", 0),
        // Nothing bounds these.
        ("bar_index", 5_000),
        ("min(i, 10)", 5_000),
        ("i / 2", 5_000),
        ("changed", 5_000),
        ("if close > open then 1 else 2", 5_000),
        ("same(1)", 5_000),
        ("up_to", 5_000),
        ("1e300 * i * 1e300", 5_000),
    ] {
        let code = format!(
            "\
fn same(v) = v
input n = 4 \"N\"
let held = n + 2
let changed = 1
changed = 2
let src = close + 1
let t = 0
for i in 0..10 {{
    for j in n..=12 {{
        for k in i..12 {{
            for half in 0.5..3 {{
                for up_to in 0..changed {{
                    let far = i + 1
                    t += src[{index}]
                }}
            }}
        }}
    }}
}}"
        );
        assert_eq!(bars_kept(&code), [bars], "`src[{index}]`");
    }
}

// ADR 0024: the furthest read decides, and each copy of a function has its own arguments.
#[test]
fn the_furthest_read_decides_in_each_copy() {
    let several = "let a = close + 1\nlet b = a[3] + a[8] + a[2]";
    assert_eq!(bars_kept(several), [8], "the furthest of three");
    let further = "let a = close + 1\nlet b = a[bar_index] + a[6_000]";
    assert_eq!(bars_kept(further), [6_000], "further than the fallback");
    let copies = "\
fn back(src, count) = src[count]
let changed = 3
changed = 5
let a = back(close, 7) + back(open, 9) + back(high, changed)";
    assert_eq!(bars_kept(copies), [7, 9, 5_000], "one series for each call");
}

// LANGUAGE.md §10: a parameter used as an index needn't be a constant, and a loop's variable isn't
// one, so neither is refused. A read before the first bar gives the empty value when it runs.
#[test]
fn an_index_that_is_not_a_constant_is_not_refused() {
    let code = "\
fn back(src, count) = src[count - 3]
let changed = 1
if close > open { changed = 5 }
let a = back(close, changed)
for i in 1..=1 { a += close[i - 3] }";
    assert_eq!(bars_kept(code), [5_000], "for the call");
}

// ADR 0023, "Keeping state": 1, and 1 for every 8 values of `state` and of the series read.
#[test]
fn a_run_pays_for_what_it_keeps() {
    let states = |count: usize| {
        let lines: Vec<String> = (0..count)
            .map(|index| format!("state s{index} = 0"))
            .collect();
        compile_code(&lines.join("\n")).units_for_keeping()
    };
    assert_eq!([0, 7, 8, 15, 16].map(states), [1, 1, 2, 2, 3], "`state`s");
    let series = |count: usize| {
        let lines: Vec<String> = (0..count)
            .map(|index| {
                format!("let a{index} = close + 1\nlet b{index} = a{index}[1] + a{index}[2]")
            })
            .collect();
        compile_code(&lines.join("\n")).units_for_keeping()
    };
    assert_eq!([7, 8].map(series), [1, 2], "a series counts once");
    // Four `state`s with history count as both.
    let both: Vec<String> = (0..4)
        .map(|index| format!("state s{index} = 0\nlet a{index} = s{index}[1]"))
        .collect();
    assert_eq!(
        compile_code(&both.join("\n")).units_for_keeping(),
        2,
        "both"
    );
    let bars = compile_code(
        "let a = close[1] + open[2] + high[3] + low[4] + hl2[5] + time[6] + volume[7] + hlc3[8]",
    );
    assert_eq!(bars.units_for_keeping(), 1, "the bar's fields are free");
}

// LANGUAGE.md §8: a read costs 1, and 1 for every 8 values of a record.
#[test]
fn a_read_of_history_costs_its_copy() {
    let fields: Vec<String> = (0..8).map(|index| format!("f{index}: close")).collect();
    let before = format!("let p = record({})", fields.join(", "));
    let units = |code: &str| {
        let whole = compile_code(&format!("{before}\n{code}")).operations();
        whole.strict_sub(compile_code(&before).operations())
    };
    assert_eq!(units("let a = p[1].f0"), 2, "a field, and the `let`");
    assert_eq!(units("let a = p[1]"), 4, "8 values read, and copied");
}

// LANGUAGE.md §3 and §5: a constant index is a whole number, 0 or more, also in a copy of a
// function and with other settings.
#[test]
fn a_constant_index_is_checked_in_each_copy() {
    let code = "fn back(src, n) = src[n - 3]\nlet a = back(close, 5) + back(close, 1)";
    assert_eq!(
        error_of(code),
        "Line 3, column 23 (in back, called on line 4): `[…]` counts bars back from 0, so `n - 3` \
         would be a bar that hasn't happened yet; write `1` for the bar before",
        "below 0"
    );
    let settings = "input n = 4 \"N\"\nlet a = close[n / 2]";
    assert_eq!(
        error_with(settings, &[("n", InputValue::Number(5.0))]),
        "Line 4, column 15: `[…]` counts whole bars back, and `n / 2` isn't a whole number; write a \
         whole number, such as `1`",
        "not whole"
    );
    let column = "input src = close \"S\"\nlet a = src[1]";
    let picked = compile_source(
        &script(column),
        &[("src", InputValue::Column(BarField::Low))],
    );
    let listing = picked.unwrap().listing().to_string();
    assert!(listing.contains("bar_field n3, low, n1"), "{listing}");
}

// ADR 0014, "Limits checked before the first bar": 32 MiB, and the error at the largest part.
#[test]
fn what_is_kept_fits_in_32_mib() {
    // 8 bytes for each of 4,194,304 bars.
    let most = "let a = close + 1\nlet b = a[4_194_304]";
    assert_eq!(bars_kept(most), [4_194_304], "exactly the limit");
    let past = "let a = close + 1\nlet b = a[1] + a[4_194_305]\nlet c = (a + 1)[10]";
    assert_eq!(
        error_of(past),
        "Line 4, column 16: this script needs 33 MiB for its state, history, lists and indicators, \
         and a script may use 32 MiB; this history is the largest part",
        "at the furthest read"
    );
    // A bool counts 4 bytes, so twice as many bars fit.
    let bools = "let a = close > open\nlet b = a[8_388_608]";
    assert!(
        compile_source(&script(bools), &[]).is_ok(),
        "words are half as large"
    );
    // What a `state` keeps counts twice: 16 bytes more than the history.
    let state = "state s = 0\nlet a = close + 1\nlet b = a[4_194_304]";
    assert!(error_of(state).starts_with("Line 5, column 9: this script needs 33 MiB"));
    let huge = "let a = close + 1\nlet b = a[1e300]";
    assert!(
        error_of(huge).starts_with("Line 4, column 9: this script needs 32,768 MiB")
            || error_of(huge).starts_with("Line 4, column 9: this script needs 32768 MiB"),
        "{}",
        error_of(huge)
    );
}

// ADR 0014: a script whose `state` is the largest part says so, with the call it's in.
#[test]
fn a_state_can_be_the_largest_part() {
    let fields: Vec<String> = (0..64).map(|index| format!("f{index}: 0")).collect();
    // 64 numbers twice, 1,024 bytes, in each of 40,000 calls.
    let mut code = format!(
        "fn keep() {{\n    state s = record({})\n    return 0\n}}\nfn many() = ",
        fields.join(", ")
    );
    code.push_str(&vec!["keep()"; 20].join(" + "));
    code.push_str("\nlet x = 0\n");
    code.push_str(&"x = many()\n".repeat(2));
    let program = compile_code(&code);
    // 40 calls of 64 values: 1 and 2,560 / 8.
    assert_eq!(program.units_for_keeping(), 321, "each call's own");
}
