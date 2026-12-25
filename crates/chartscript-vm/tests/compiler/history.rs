//! `state` and history: what's kept from bar to bar, how much, and what it costs (LANGUAGE.md §5, §6
//! and §9; ADR 0014, "Memory"; ADR 0024).

use chartscript_vm::{BarField, InputValue};

use crate::listings::check_listing;
use crate::scripts::{compile_code, compile_source, error_of, error_with, script};

/// The bars each ring of numbers has, in the order of the listing.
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
8: keep hn0, n4             # the ring's initial value is in the slot until the save
9: save sn0, n4
";
    check_listing(code, expected);
}

// ADR 0014, "Memory": this bar's value is in its register and the bar before's in its slot.
#[test]
fn a_state_needs_a_ring_from_two_bars_back() {
    for (back, bars) in [(0, 0), (1, 0), (2, 2), (3, 3)] {
        let code = format!("state s = 0\nlet a = s[{back}]");
        assert_eq!(bars_kept(&code), [bars], "`s[{back}]`");
    }
}

// ADR 0014, "Memory": the bar's fields need no ring.
#[test]
fn history_of_the_bar_reads_the_inputs() {
    let code = "\
let x = close[1] + hl2[2]
let y = is_closed[1]";
    let expected = "\
n0 = 1
n1 = 2
0: charge 6
1: bar_field n3, close, n0
2: bar_field n4, hl2, n1
3: add n2, n3, n4
4: bar_field w1, is_closed, n0
5: copy w0, w1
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
hn0: 2 bars, 2 values
hw0: 2 bars
0: copy n7, n0
1: charge 12
2: less w0, n2, n1
3: copy n6, n3
4: history n9, n7, hn0+1, n4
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
13: charge 5
14: less w1, n0, n1
15: start n7, n2, sn1
16: jump_if_false w1, 23
17: charge 4
18: history n9, n7, hn1, n3
19: add n8, n9, n3
20: copy n7, n8
21: copy n6, n7
22: jump 25
23: charge 1
24: copy n6, n2
25: save sn1, n7
26: charge 2
27: add n4, n5, n6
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
hn0: 1 bars
0: charge 4
1: history n3, n0, hn0, n1
2: bar_field n4, close, n0
3: add n2, n3, n4
4: keep hn0, n0
";
    check_listing(code, expected);
}

// ADR 0014, "Memory": a computed value is worked out for its read, which keeps it too. Nothing else
// could.
#[test]
fn a_computed_value_is_kept_by_its_read() {
    let code = "let a = (close - open)[2] + close[1][3]";
    let expected = "\
n0 = close
n1 = open
n2 = 2
n3 = 1
n4 = 3
hn0: 2 bars
hn1: 3 bars
0: charge 6
1: subtract n6, n0, n1
2: history_kept n7, n6, hn0, n2
3: bar_field n8, close, n3
4: history_kept n9, n8, hn1, n4
5: add n5, n7, n9
";
    check_listing(code, expected);
}

// LANGUAGE.md §9: each pass of a loop with a stateful call keeps its own history and `state`.
#[test]
fn each_pass_of_an_unrolled_loop_keeps_its_own() {
    let code = "\
let t = 0
for i in 1..=2 { t += (close + i)[i] }";
    let expected = "\
n0 = 0
n1 = 1
n2 = close
hn0: 1 bars
hn1: 2 bars
0: charge 10
1: copy n3, n0
2: copy n5, n1
3: set n4, 1
4: add n6, n2, n4
5: history_kept n7, n6, hn0, n4
6: add n3, n3, n7
7: set n4, 2
8: add n6, n2, n4
9: history_kept n7, n6, hn1, n4
10: add n3, n3, n7
";
    check_listing(code, expected);
}

// ADR 0014, "Memory": a `state` of any type has slots of each file, and a field read with history
// has the slots of that field.
#[test]
fn a_state_can_be_a_bool_or_a_record() {
    let code = "\
state up = close > open
state p = record(a: high, b: low, c: up)
let x = up[1]
let y = p[3].b
let z = p[1].c";
    let expected = "\
n0 = close
n1 = open
n2 = high
n3 = low
n4 = 1
n5 = 3
hn0: 3 bars of sn1           # `b`, the second number of `p`
hw0: 0 bars of sw0
hw1: 3 bars of sw1           # as many as `b`
0: charge 13
1: less w1, n1, n0
2: start w0, w1, sw0
3: copy n8, n2
4: copy n9, n3
5: copy w2, w0
6: start n6, n8, sn0, 2
7: start w1, w2, sw1
8: history w3, w0, hw0, n4
9: copy w2, w3
10: history n9, n7, hn0, n5
11: copy n8, n9
12: history w4, w1, hw1, n4
13: copy w3, w4
14: keep hn0, n7
15: keep hw1, w1
16: save sw0, w0
17: save sn0, n6, 2
18: save sw1, w1
";
    check_listing(code, expected);
}

// LANGUAGE.md §5 and §9: a constant is the same on every bar and empty before the first, so nothing is
// kept for it, and it can be read after an early `return`.
#[test]
fn history_of_a_constant_keeps_nothing() {
    let code = "\
fn f(c) {
    if c { return flat }
    return long[1]
}
let a = f(is_closed)";
    let expected = "\
n0 = 1
w0 = is_closed
w1 = 0
w2 = 1
0: charge 3
1: jump_if_false w0, 5
2: charge 1
3: copy w3, w1
4: jump 13
5: charge 1
6: bar_field n1, bar_index, n0
7: is_na w5, n1
8: copy w4, w1
9: jump_if_true w5, 11
10: copy w4, w2
11: charge 1
12: copy w3, w4
13: charge 1
";
    check_listing(code, expected);
    assert_eq!(compile_code(code).units_for_keeping(), 1, "nothing to keep");
    for constant in ["long", "short", "flat"] {
        let each = code.replace("long", constant);
        assert_eq!(bars_kept(&each), Vec::<u32>::new(), "{constant}");
    }
}

// LANGUAGE.md §9: a `return` in no block is where its function ends. What's after it is never compiled,
// so it keeps nothing, counts nothing (ADR 0023) and may use what the compiler doesn't have yet.
#[test]
fn nothing_after_a_plain_return_is_compiled() {
    let ends = "fn other(x) = x[1]\nfn f(x, c) {\nlet y = x + 1\nreturn y\nREST\n}\nlet a = f(close, true)";
    let without = compile_code(&ends.replace("REST", ""));
    for rest in [
        "state s = 0",
        "let a = other(x)",
        "let a = (x + 1)[1]",
        "let a = x + 1\nlet b = a[1]",
        "let a = x[1] + y[2]",
        "state s = 0\ns = 1\nif c { return 0 }",
        "return intrabar_delta(1m) + x",
    ] {
        let program = compile_code(&ends.replace("REST", rest));
        assert_eq!(
            program.listing().to_string(),
            without.listing().to_string(),
            "{rest}"
        );
        assert_eq!(program.operations(), without.operations(), "{rest}");
    }
    let in_a_block = "\
fn f(x, c) {
    if c {
        return x
        return intrabar_delta(1m) + x
    }
    return x + 1
}
let a = f(close, close > open)";
    // The `>`, the call and its two arguments, the `if`, two `return`s, the `+` and the `let`.
    assert_eq!(compile_code(in_a_block).operations(), 9, "in a block too");
}

// LANGUAGE.md §9: what keeps something runs on every bar if it's above the early `return`. The
// checker refuses it below.
#[test]
fn what_runs_before_an_early_return_keeps() {
    // A parameter is kept at the end of the call, which every way out passes.
    let before = "\
fn f(x, c) {
    state s = x
    let y = x[1]
    if c { return y }
    s = x[2] + s[1]
    return s
}
let a = f(close, close > open)";
    assert_eq!(bars_kept(before), [2, 0], "what runs on every bar compiles");
}

// ADR 0024: only the reads that are expanded count. A loop that makes no pass expands none.
#[test]
fn a_read_that_is_never_expanded_keeps_nothing() {
    let code = "\
fn other(x) = x[1]
fn f(src, p) {
    let t = src[0]
    for i in 0..0 { t += src[8] + p.b[3] + other(src) }
    return t
}
let r = record(a: 1, b: close)
let a = f(close, r) + f(open, r) + f(high, r) + f(low, r)
let b = f(close, r) + f(open, r) + f(high, r) + f(low, r)";
    let program = compile_code(code);
    assert_eq!(bars_kept(code), [0; 8], "one read of this bar in each call");
    assert_eq!(program.units_for_keeping(), 2, "and 8 values to keep");
}

/// Loops around one read, `src[INDEX]`, whose index can be any of the names in them.
const LOOPS: &str = "\
fn same(v) = v
input n = 4 \"N\"
let held = n + 2
let changed = 1
changed = 2
let made = record(length: 3)
let src = close + 1
let t = 0
for i in 0..10 {
    for j in n..=12 {
        for k in i..12 {
            for half in 0.5..3 {
                for up_to in 0..changed {
                    for late in i * 0.5..3 {
                        for whole in -i * 2 + j - 1..3 {
                            for backwards in 9..2 {
                                for up_to_na in 0..0 / 0 {
                                    let far = i + 1
                                    t += src[INDEX]
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}";

// ADR 0024: which indexes are bounded, and how many bars they keep.
#[test]
fn a_history_keeps_what_its_indexes_reach() {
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
        // A `..` leaves out its end, but a loop that may start between whole numbers can end closer
        // to it than 1.
        ("late * 2", 6),
        ("whole", 2),
        // A loop whose end is before its start makes no pass, and keeps what its start gives.
        ("backwards", 9),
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
        ("up_to_na", 5_000),
        ("made.length", 5_000),
        ("1e300 * i * 1e300", 5_000),
        ("i * -1e300 * 1e300", 5_000),
        ("i + 0 / 0", 5_000),
    ] {
        let code = LOOPS.replace("INDEX", index);
        assert_eq!(bars_kept(&code), [bars], "`src[{index}]`");
    }
}

// ADR 0024: a statement that comes after a read assigns the index the next pass reads with, so
// nothing bounds it.
#[test]
fn an_index_that_is_assigned_after_its_read_is_not_bounded() {
    let code = |assigned| {
        format!(
            "let src = close + 1\nlet back = 1\nlet t = 0\nfor i in 0..3 {{\n    \
             t += src[back]\n    {assigned} = 2\n}}"
        )
    };
    assert_eq!(bars_kept(&code("back")), [5_000], "the index itself");
    assert_eq!(bars_kept(&code("t")), [1], "another name");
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
    assert_eq!(
        bars_kept(copies),
        [7, 9, 5_000],
        "one history for each call"
    );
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

// ADR 0023, "Keeping state": 1, and 1 for every 8 values of `state` and of the histories read.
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
    assert_eq!([7, 8].map(series), [1, 2], "a history counts once");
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
    assert!(listing.contains("bar_field n2, low, n0"), "{listing}");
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
    let twice = "let a = close + 1\nlet b = a[4_194_305] + a[4_194_305]";
    assert!(
        error_of(twice).starts_with("Line 4, column 9: "),
        "at the first of the furthest reads"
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
    assert!(error_of(huge).starts_with("Line 4, column 9: this script needs 32,768 MiB"));
}

// ADR 0014, "Limits checked before the first bar": a script whose `state` is the largest part says
// so, with the call it's in. What a `state` keeps counts twice.
#[test]
fn a_state_can_be_the_largest_part() {
    let fields: Vec<String> = (0..64).map(|index| format!("f{index}: 0")).collect();
    let back = vec!["back(close)"; 100].join(" + ");
    // The `state` takes 1,024 bytes, and so does each of the 33,100 histories. It's the first of the
    // largest.
    let code = format!(
        "\
fn kept() {{
    state s = record({})
    return s.f0
}}
fn back(x) = x[128]
let t = kept()
for i in 0..331 {{ t += {back} }}",
        fields.join(", ")
    );
    assert_eq!(
        error_of(&code),
        "Line 4, column 5 (in kept, called on line 8): this script needs 33 MiB for its state, \
         history, lists and indicators, and a script may use 32 MiB; this `state` is the largest \
         part"
    );
}

// ADR 0014, "Limits checked before the first bar": a list counts its capacity times the size of its item, and a
// `state` list twice. A colour, a bool and a side count 4 bytes, and a number 8.
#[test]
fn lists_count_towards_the_storage() {
    let record = |fields: usize, value: &str| {
        let written: Vec<String> = (0..fields)
            .map(|index| format!("f{index}: {value}"))
            .collect();
        format!("record({})", written.join(", "))
    };
    // Each capacity is for two lists, `l` and `m`, which take 1 KiB for each item together. The history takes 1 KiB,
    // so 32,767 items fit.
    let lists = |keyword: &str, capacities: [u32; 4]| {
        // 512 bytes for each item of a `let`, and twice 256 for one of a `state`.
        let pushed = record(if keyword == "let" { 64 } else { 32 }, "close");
        let list = |name: String, capacity: u32| {
            format!("{keyword} {name} = list(capacity: {capacity})\n{name}.push({pushed})\n")
        };
        let pairs: Vec<String> = (0..)
            .zip(capacities)
            .map(|(index, capacity)| {
                ["l", "m"]
                    .map(|name| list(format!("{name}{index}"), capacity))
                    .concat()
            })
            .collect();
        format!("let a = (close + 1)[128]\n{}", pairs.concat())
    };
    for (keyword, column) in [("let", 10), ("state", 12)] {
        compile_code(&lists(keyword, [10_000, 10_000, 10_000, 2_767]));
        // The first list isn't among the largest here, so the error has to find a later one.
        assert_eq!(
            error_of(&lists(keyword, [9_999, 10_000, 10_000, 2_769])),
            format!(
                "Line 8, column {column}: this script needs 33 MiB for its state, history, lists and indicators, and a \
                 script may use 32 MiB; this list is the largest part"
            ),
            "at the first of the largest {keyword} lists"
        );
    }
    // Half as much for words, so twice as many items.
    let words = |capacity: u32| {
        let lines: Vec<String> = (0..13)
            .map(|index| {
                format!(
                    "let w{index} = list(capacity: 10_000)\nw{index}.push({})\n",
                    record(64, "up")
                )
            })
            .collect();
        format!(
            "{}let last = list(capacity: {capacity})\nlast.push({})",
            lines.concat(),
            record(64, "true")
        )
    };
    // 13 × 10,000 and 1,072 items of 256 bytes are exactly 32 MiB.
    compile_code(&words(1_072));
    assert!(error_of(&words(1_073)).starts_with("Line 3, column 10: this script needs 33 MiB"));
}

// Each call of a function has `state` of its own, and pays for keeping it.
#[test]
fn each_call_pays_for_its_state() {
    let fields: Vec<String> = (0..64).map(|index| format!("f{index}: 0")).collect();
    let calls = vec!["kept()"; 20].join(" + ");
    let code = format!(
        "\
fn kept() {{
    state s = record({})
    return 0
}}
fn many() = {calls}
let x = many() + many()",
        fields.join(", ")
    );
    // 40 calls of 64 values: 1 and 2,560 / 8.
    assert_eq!(compile_code(&code).units_for_keeping(), 321);
}
