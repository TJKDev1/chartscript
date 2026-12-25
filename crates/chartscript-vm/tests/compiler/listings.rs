//! The program of each construct, instruction by instruction (ADR 0014, "Instructions").

use chartscript_vm::{BarField, InputValue, Side};

use crate::scripts::{compile_code, compile_source, script};

/// Checks the listing of `code`. What stands after a `#` in `expected` is a note for the reader.
pub(crate) fn check_listing(code: &str, expected: &str) {
    let listing = compile_code(code).listing().to_string();
    let lines: Vec<&str> = expected
        .lines()
        .map(|line| {
            line.split_once('#')
                .map_or(line, |(before, _)| before)
                .trim_end()
        })
        .collect();
    assert_eq!(
        listing.lines().collect::<Vec<_>>(),
        lines,
        "the program of\n{code}"
    );
}

// LANGUAGE.md §7: chains group from the left, and `*` binds tighter than `-`. The bar's fields and
// the constants are filled in before a run, each once.
#[test]
fn arithmetic() {
    let code = "\
let a = close
let b = a - open * 2 / high mod 3
let c = -b ?? 0";
    let expected = "\
n0 = close
n1 = open
n2 = 2
n3 = high
n4 = 3
n5 = 0
0: charge 9
1: copy n6, n0
2: multiply n8, n1, n2
3: divide n8, n8, n3
4: mod n8, n8, n4
5: subtract n7, n6, n8
6: negate n9, n7
7: coalesce n8, n9, n5
";
    check_listing(code, expected);
}

// LANGUAGE.md §7: `a > b` is `b < a`, and `and` and `or` leave out the side that can't matter.
#[test]
fn comparisons_and_logic() {
    let code = "\
let a = close > open
let b = close >= open and not a or low is not na
let c = a == b
let d = close != 1";
    let expected = "\
n0 = close
n1 = open
n2 = low
n3 = 1
0: charge 4
1: less w0, n1, n0
2: less_or_equal w1, n1, n0
3: jump_if_false w1, 6
4: charge 1
5: not w1, w0
6: charge 1
7: jump_if_true w1, 11
8: charge 1
9: is_na w1, n2
10: not w1, w1
11: charge 5
12: equal w2, w0, w1
13: not_equal w3, n0, n3
";
    check_listing(code, expected);
}

// LANGUAGE.md §6: `x += 2` changes `x` in place. `x = …` may read `x`, so its value is copied.
#[test]
fn assignments() {
    let code = "\
let x = 1
x = x + close
x += 2";
    let expected = "\
n0 = 1
n1 = close
n2 = 2
0: charge 4
1: copy n3, n0
2: add n4, n3, n1
3: copy n3, n4
4: add n3, n3, n2
";
    check_listing(code, expected);
}

// LANGUAGE.md §7: `else if` is an `if` in the `else`, and only the branch chosen runs.
#[test]
fn if_expressions() {
    let code = "\
let x = if close > open then 1 else if close < open then 2 else na";
    let expected = "\
n0 = close
n1 = open
n2 = 1
n3 = 2
n4 = na
0: charge 2
1: less w0, n1, n0
2: jump_if_false w0, 5
3: copy n5, n2
4: jump 11
5: charge 2
6: less w0, n0, n1
7: jump_if_false w0, 10
8: copy n5, n3
9: jump 11
10: copy n5, n4
11: charge 1
";
    check_listing(code, expected);
}

// LANGUAGE.md §8: a name declared in a block gives its register back at the end of it.
#[test]
fn if_statements() {
    let code = "\
let x = 0
if close > open {
    let y = high
    x = y
} else if close < open {
    x = low
} else {
    x = 3
}
let z = x";
    let expected = "\
n0 = 0
n1 = close
n2 = open
n3 = high
n4 = low
n5 = 3
0: charge 3
1: copy n6, n0
2: less w0, n2, n1
3: jump_if_false w0, 8
4: charge 2
5: copy n7, n3
6: copy n6, n7
7: jump 16
8: charge 2
9: less w0, n1, n2
10: jump_if_false w0, 14
11: charge 1
12: copy n6, n4
13: jump 16
14: charge 1
15: copy n6, n5
16: charge 1
17: copy n7, n6
";
    check_listing(code, expected);
}

// ADR 0014, "Instructions": the passes are counted once, before the first.
#[test]
fn range_loops() {
    let code = "\
let t = 0
for i in 1..=bar_index {
    t += i
}";
    let expected = "\
n0 = 0
n1 = 1
n2 = bar_index
0: charge 2
1: copy n3, n0
2: copy n5, n1
3: range_start w0, n5..=n2
4: range_next n4, w0, n5, 8
5: charge 2
6: add n3, n3, n4
7: jump 4
";
    check_listing(code, expected);
}

// LANGUAGE.md §9: each call is a copy of the function, and a `return` in it goes on after the call.
#[test]
fn early_returns() {
    let code = "\
fn sign(a) {
    if a > 0 {
        return 1
    }
    return -1
}
let x = sign(close - open) + sign(low)";
    let expected = "\
n0 = close
n1 = open
n2 = low
n3 = 0
n4 = 1
0: charge 5
1: subtract n6, n0, n1
2: less w0, n3, n6
3: jump_if_false w0, 7
4: charge 1               # `return 1` of the first call
5: copy n7, n4
6: jump 9
7: charge 2               # `return -1`
8: negate n7, n4
9: charge 4               # the second call, whose result is in n8
10: less w0, n3, n2
11: jump_if_false w0, 15
12: charge 1
13: copy n8, n4
14: jump 17
15: charge 2
16: negate n8, n4
17: charge 2
18: add n5, n7, n8
";
    check_listing(code, expected);
}

// ADR 0014, "Fuel": an `else` after a branch that returns goes on to what follows the `if`, in one
// stretch, because nothing jumps to its end.
#[test]
fn an_else_after_a_return() {
    let code = "\
fn f(a) {
    let x = 0
    if a > 1 { return 1 } else { x = 2 }
    return x
}
let y = f(close)";
    let expected = "\
n0 = close
n1 = 0
n2 = 1
n3 = 2
0: charge 5
1: copy n5, n1
2: less w0, n2, n0
3: jump_if_false w0, 7
4: charge 1
5: copy n4, n2
6: jump 10
7: charge 2               # `x = 2` and `return x`
8: copy n5, n3
9: copy n4, n5
10: charge 1
";
    check_listing(code, expected);
}

// ADR 0014, "Compiling": a parameter is the argument's own register, through nested calls too.
#[test]
fn nested_calls() {
    let code = "\
fn first(a, b) = a
fn outer(a) = first(a, 2) * a
let x = outer(close)";
    let expected = "\
n0 = close
0: charge 9
1: copy n2, n0
2: multiply n1, n2, n0
";
    check_listing(code, expected);
}

// ADR 0023: only the constants that instructions read take a register, and a value of the bar takes
// one however often it's read, by its own name or as an input.
#[test]
fn registers_filled_before_a_run() {
    let code = "\
input src = close \"S\"
input other = close \"O\"
fn first(a, b) = a
let x = first(src, 5) + other + close
for i in 3..3 { x = first(other, x)[1] + 7 }";
    let expected = "\
n0 = close
n1 = 3
0: charge 8
1: copy n3, n0
2: add n2, n3, n0
3: add n2, n2, n0
4: copy n4, n1             # where the loop starts, which makes no pass
";
    check_listing(code, expected);
}

// ADR 0014, "Values": a record's fields sit side by side, sorted by name, whatever order they're
// written in, and a copy is one instruction for each file.
#[test]
fn records() {
    let code = "\
let p = record(price: high, up: close > open, inner: record(a: 1, b: low))
let q = p
q = record(up: true, price: 2, inner: p.inner)
let x = q.inner.b + p.price";
    let expected = "\
n0 = high
n1 = close
n2 = open
n3 = 1
n4 = low
n5 = 2
w0 = 1
0: copy n8, n0            # p: inner.a in n6, inner.b in n7, price in n8, up in w1
1: charge 17
2: less w1, n2, n1
3: copy n6, n3
4: copy n7, n4
5: copy n9, n6, 3         # q in n9 to n11 and w2
6: copy w2, w1
7: copy w3, w0            # the new record in n12 to n14 and w3, in the order it's written
8: copy n14, n5
9: copy n12, n6, 2        # p.inner: a and b, side by side
10: copy n9, n12, 3
11: copy w2, w3
12: add n12, n10, n8      # q.inner.b + p.price
";
    check_listing(code, expected);
}

// LANGUAGE.md §9: a record passed and returned.
#[test]
fn records_through_functions() {
    let code = "\
fn pick(c, a, b) = if c then a else b
let p = record(x: 1, y: true)
let q = record(x: 2, y: false)
let r = pick(p.y, p, q).x";
    let expected = "\
n0 = 1
n1 = 2
w0 = 1
w1 = 0
0: copy n2, n0
1: copy w2, w0
2: charge 13
3: copy n3, n1
4: copy w3, w1
5: jump_if_false w2, 9
6: copy n5, n2
7: copy w4, w2
8: jump 11
9: copy n5, n3
10: copy w4, w3
11: charge 2
12: copy n4, n5
";
    check_listing(code, expected);
}

// BUILTINS.md §5.
#[test]
fn maths() {
    let code = "\
let x = min(close, open, 3)
let y = clamp(x, 0, 100)
let z = round(y)
let w = round(abs(z), 2)";
    let expected = "\
n0 = close
n1 = open
n2 = 3
n3 = 0
n4 = 100
n5 = 2
0: charge 19
1: min n6, n0, n1
2: min n6, n6, n2
3: max n7, n6, n3
4: min n7, n7, n4
5: round n8, n7, n3
6: abs n10, n8
7: round n9, n10, n5
";
    check_listing(code, expected);
}

// LANGUAGE.md §6: an input is filled in like a constant, and one whose default is a bar field is a
// column. ADR 0014, "Values": `flat` is 0, `long` 1 and `short` 2.
#[test]
fn inputs() {
    let code = "\
input n = 5 \"N\"
input enabled = true \"O\"
input src = hl2 \"S\"
let x = if enabled then src * n else 0
let s = long
let f = s == flat";
    let expected = "\
n0 = hl2
n1 = 5
n2 = 0
w0 = 1
w1 = 1
w2 = 0
0: charge 1
1: jump_if_false w0, 5
2: charge 1
3: multiply n3, n0, n1
4: jump 6
5: copy n3, n2
6: charge 4
7: copy w3, w1
8: equal w4, w3, w2
";
    check_listing(code, expected);
}

// LANGUAGE.md §8: a loop's bounds are fixed before it starts, so the body may change `x`. The `ok`
// that `and` reads isn't the one being worked out.
#[test]
fn bounds_are_fixed_before_the_loop() {
    let code = "\
let x = close
let ok = true
ok = x > 1 and ok
for i in x..5 {
    x += 1
}";
    let expected = "\
n0 = close
n1 = 1
n2 = 5
w0 = 1
0: charge 4
1: copy n3, n0
2: copy w1, w0
3: less w2, n1, n3
4: jump_if_false w2, 6
5: copy w2, w1
6: charge 2
7: copy w1, w2
8: copy n5, n3
9: range_start w2, n5..n2
10: range_next n4, w2, n5, 14
11: charge 2
12: add n3, n3, n1
13: jump 10
";
    check_listing(code, expected);
}

/// The values that fill the registers of `code`'s program, with the settings `values`.
fn fills(code: &str, values: &[(&str, InputValue)]) -> Vec<String> {
    let program = compile_source(&script(code), values).unwrap();
    let listing = program.listing().to_string();
    listing
        .lines()
        .filter(|line| line.contains(" = "))
        .map(str::to_owned)
        .collect()
}

// LANGUAGE.md §6: a default is written out, with a `-` or without.
#[test]
fn defaults_of_inputs() {
    for (default, filled) in [
        ("5", "n0 = 5"),
        ("-5", "n0 = -5"),
        ("25%", "n0 = 0.25"),
        ("volume", "n0 = volume"),
        ("true", "w0 = 1"),
        ("false", "w0 = 0"),
        ("flat", "w0 = 0"),
        ("long", "w0 = 1"),
        ("short", "w0 = 2"),
    ] {
        let code = format!("input i = {default} \"I\"\nlet x = i");
        assert_eq!(fills(&code, &[]), [filled], "`input i = {default}`");
    }
}

// The same inputs with settings.
#[test]
fn settings_of_inputs() {
    for (default, value, filled) in [
        ("5", InputValue::Number(-1.5), "n0 = -1.5"),
        ("true", InputValue::Bool(false), "w0 = 0"),
        ("false", InputValue::Bool(true), "w0 = 1"),
        ("flat", InputValue::Side(Side::Long), "w0 = 1"),
        ("flat", InputValue::Side(Side::Short), "w0 = 2"),
        ("long", InputValue::Side(Side::Flat), "w0 = 0"),
        ("close", InputValue::Column(BarField::Low), "n0 = low"),
    ] {
        let code = format!("input i = {default} \"I\"\nlet x = i");
        assert_eq!(
            fills(&code, &[("i", value)]),
            [filled],
            "{value:?} for {default}"
        );
    }
}

// ADR 0014, "Memory": each record has registers of its own, also when no name holds it.
#[test]
fn records_without_a_name_do_not_share_registers() {
    let code = "\
let a = record(x: close, y: low).x + record(x: open, y: high).x";
    let expected = "\
n0 = close
n1 = low
n2 = open
n3 = high
0: copy n5, n0
1: copy n6, n1
2: charge 8
3: copy n7, n2               # past the first record, which is still needed
4: copy n8, n3
5: add n4, n5, n7
";
    check_listing(code, expected);
}

// ADR 0014, "Values": a colour is a word, its place in the table from 1. BUILTINS.md §5.
#[test]
fn colours() {
    let code = "\
let p = close > open
let c = if p then up else #7c5cff80
let f = fade(c, 40%)
let m = mix(c, f, 25%)
let same = f == m
let d = m ?? f";
    let expected = "\
n0 = close
n1 = open
n2 = 0.4
n3 = 0.25
w0 = 1
w1 = 2
0: charge 3
1: less w2, n1, n0
2: jump_if_false w2, 5
3: copy w3, w0
4: jump 6
5: copy w3, w1
6: charge 14
7: fade w4, w3, n2
8: mix w5, w3, w4, n3
9: equal_colors w6, w4, w5
10: coalesce w7, w5, w4
";
    check_listing(code, expected);
}

// BUILTINS.md §13: each output draws what can change from bar to bar, its defaults included, in an order
// of its own.
#[test]
fn outputs() {
    let code = "\
plot(close, \"Close\", kind: area, color: up, offset: 2)
hline(50, \"Middle\")
marker(close > open, \"Up\", at: low, text: \"b\")
fill(open, close)
paint_candles(up)
paint_background(up, opacity: 20%)
show(\"r\", \"c\", close > open)
show(\"r\", \"d\", \"text\")";
    let expected = "\
n0 = close
n1 = 1
n2 = open
n3 = low
n4 = 0.1
n5 = 0.2
w0 = 2
w1 = 1
w2 = 0
w3 = 2
w4 = 1
w5 = 3
0: charge 32
1: draw dn0, n0           # the plot: its value, colour, width, kind and dash
2: draw dw0, w1
3: draw dn1, n1
4: draw dw1, w0
5: draw dw2, w2
6: draw dw3, w3           # the line: its colour and dash
7: draw dw4, w4
8: less w6, n2, n0
9: draw dw5, w6           # the marker: whether it shows, shape, place, value and colour
10: draw dw6, w2
11: draw dw7, w2
12: draw dn2, n3
13: draw dw8, w5
14: draw dn3, n2          # the fill: both sides, colour and opacity
15: draw dn4, n0
16: draw dw9, w5
17: draw dn5, n4
18: draw dw10, w1         # the candles
19: draw dw11, w1         # the background: colour and opacity
20: draw dn6, n5
21: less w6, n2, n0
22: draw dw12, w6         # a cell: value and colour
23: draw dw13, w2
24: draw dw14, w2         # text isn't a value, so only the colour
";
    check_listing(code, expected);
}

// ADR 0014, "`when`, alerts and orders": the condition is worked out on every run, and has a slot of its
// own. The block's stretch has its own charge.
#[test]
fn a_when_has_a_slot_for_its_condition() {
    let code = "\
state s = true
let x = 0
when close > open on tick {
    alert(\"a\")
    x = 1
}
when s on every bar { alert(\"b\") }
when s { }
when s on every tick { }";
    let expected = "\
n0 = 0
n1 = close
n2 = open
n3 = 1
w0 = 1
t0 = \"a\"
t1 = \"b\"
0: charge 4
1: start w1, w0, sw0
2: copy n4, n0
3: less w2, n2, n1
4: when_tick w2, sw1, 9
5: copy t2, t0
6: charge 3
7: fire e0, t2
8: copy n4, n3
9: charge 1
10: when_every_bar w1, sw2, 14
11: copy t2, t1
12: charge 2
13: fire e1, t2
14: charge 1
15: when_close w1, sw3, 16
16: charge 1
17: when_every_tick w1, sw4, 18
18: save sw0, w1
";
    check_listing(code, expected);
}

// ADR 0014, "Text": the values stand side by side, and what comes after the text has a charge of its own, because
// the text pays for its bytes itself.
#[test]
fn a_text_prints_its_values() {
    let code = "when close > open { alert(\"C {close:2} {close > 1} {open}\") }";
    let expected = "\
n0 = close
n1 = open
n2 = 1
p0: \"C {num:2} {bool} {num}\"
0: charge 2
1: less w0, n1, n0
2: when_close w0, sw0, 10
3: copy n3, n0
4: charge 4
5: less w0, n2, n0
6: copy n4, n1
7: print t0, p0, n3, 2, w0
8: charge 2
9: fire e0, t0
";
    check_listing(code, expected);
}

// ADR 0014, "Fuel": a join and a comparison pay for their bytes themselves, so what comes after each has a charge of its
// own. A chain joins from the left.
#[test]
fn joins_and_comparisons_of_texts_end_their_stretch() {
    let code = "\
let t = \"a\"
let u = t + \"b\" + t
u += t
let same = u == t
let other = u != t";
    let expected = "\
t0 = \"a\"
t1 = \"b\"
0: charge 2
1: copy t2, t0
2: join t3, t2, t1
3: charge 1
4: join t3, t3, t2
5: charge 2
6: join t3, t3, t2
7: charge 1
8: equal w0, t3, t2
9: charge 2
10: not_equal w1, t3, t2
11: charge 1
";
    check_listing(code, expected);
}

// ADR 0014: an order takes its values side by side, in the order of the parameters, and `na` for one that's
// left out. Reading a field of `position` copies nothing, and `position` itself its four values.
#[test]
fn an_order_and_the_account() {
    let source = "\
chartscript 1
strategy \"t\"
let p = position
when position.side == flat {
    enter(long, limit: equity, size: 1)
    exit(all)
    cancel()
}
";
    let expected = "\
n0 = position.entry
n1 = position.pnl
n2 = position.size
n3 = equity
n4 = 1
n5 = na
w0 = position.side
w1 = 0
w2 = 1
0: copy n6, n0
1: copy n7, n1
2: copy n8, n2
3: copy w3, w0
4: charge 3
5: equal w4, w0, w1
6: when_close w4, sw0, 20
7: copy w4, w2
8: copy n15, n3
9: copy n9, n4
10: copy n10, n5
11: copy n11, n5
12: copy n12, n5
13: copy n13, n5
14: copy n14, n5
15: charge 7
16: fire e0, n9, 7, w4
17: copy n9, n4
18: fire e1, n9
19: fire e2
";
    let program = compile_source(source, &[]).unwrap();
    assert_eq!(program.listing().to_string(), expected);
}

// ADR 0014, "Memory": each call has a kernel, in the order of the code, with its lengths. The window of an `sma`
// costs its length on top, which the operations leave out (BUILTINS.md §2).
#[test]
fn an_indicator_runs_its_kernel() {
    let code = "\
fn smooth(x, n) = sma(ema(x, n), n * 10)
let a = smooth(close, 2)
let b = crossover(a, atr(14))";
    let expected = "\
n0 = close
n1 = 2
n2 = 10
k0: ema 2
k1: sma 20
k2: atr 14
k3: crossover
0: charge 38                 # 18 and the window's 20
1: ema k0, n4, n0
2: multiply n5, n1, n2
3: sma k1, n3, n4
4: atr k2, n4
5: copy n5, n3
6: copy n6, n4
7: crossover k3, w0, n5, 2   # two numbers from `n5` on
";
    check_listing(code, expected);
    // `smooth` 3, `*` 1, `ema` 3, `sma` 3 and its `= …` 1, `atr` 2, `crossover` 3 and two `let`s.
    assert_eq!(compile_code(code).operations(), 18);
}

// BUILTINS.md §9: `value_when` has a ring in each file that its `src` has values in. The condition stands before
// the words of `src`.
#[test]
fn value_when_keeps_its_values_in_rings() {
    let code = "\
let a = value_when(is_closed, close, occurrence: 3)
let b = value_when(is_closed, record(x: close, y: is_closed))";
    let expected = "\
n0 = close
w0 = is_closed
hn0: 4 bars
hn1: 1 bars
hw0: 1 bars
m0: value_when 3 hn0
m1: value_when 0 hn1 hw0
0: copy w1, w0
1: copy n2, n0
2: charge 12
3: value_when m0, n1, n2, w1
4: copy n3, n0
5: copy w2, w0
6: copy w3, w0
7: copy n4, n3
8: copy w4, w2
9: value_when m1, n2, w1, n4, w3, 2   # `is_closed` twice: the condition and `y`
";
    check_listing(code, expected);
}

// ADR 0014, "Lists": every instruction names the entry of its list, so no register says which list it is. A loop has
// only the passes made so far in one.
#[test]
fn instructions_name_their_lists() {
    let code = "\
let xs = list(capacity: 3)
state rs = list(capacity: 50)
xs.push(close)
rs.push(record(a: close, b: is_closed, c: 1))
rs.set(1, rs.at(0))
xs.remove(xs.size())
let c = rs.at(2).c
let b = rs.at(0).b
for r in rs { c += r.a }
xs.clear()";
    let expected = "\
n0 = close
n1 = 1
n2 = 0
n3 = 2
w0 = is_closed
w1 = 0
l0: let 3 of 1n
l1: state 50 of 2n 1w
0: charge 8
1: list l0
2: list l1
3: list_push l0, n0
4: copy n4, n0
5: copy w2, w0
6: copy n5, n1
7: charge 6
8: list_push l1, n4, 2, w2
9: charge 5
10: list_at l1, n2, n4, 2, w2
11: list_set l1, n1, n4, 2, w2
12: charge 3
13: list_size n4, l0
14: list_remove l0, n4
15: charge 7
16: list_at l1, n3, n4, +n1   # `c`, after `a`
17: list_at l1, n2, w2
18: copy w4, w1   # no pass yet
19: list_next w4, l1, 23, n5, 2, w3
20: charge 2
21: add n4, n4, n5
22: jump 19
23: charge 1
24: list_clear l0
";
    check_listing(code, expected);
}

// ADR 0014, "Lists": a copy fills its own entry. A choice points one at the list that this run chose, and what reads the
// choice names that entry.
#[test]
fn a_list_as_a_value_is_an_entry() {
    let code = "\
fn last(l) = l.at(0)
let xs = list(capacity: 2)
let ys = xs
state kept = xs
let a = last(if is_closed then xs else ys)";
    let expected = "\
n0 = 0
w0 = is_closed
l0: let 2 of 1n
l1: let 2 of 1n
l2: state 2 of 1n
l3: chosen 2 of 1n
0: charge 4
1: list l0
2: list_copy l1, l0
3: charge 1
4: list_copy l2, l0   # only on the first bar
5: charge 1
6: jump_if_false w0, 9
7: list_choose l3, l0
8: jump 10
9: list_choose l3, l1
10: charge 6
11: list_at l3, n0, n1
";
    check_listing(code, expected);
}

// The items of a list can have words and no numbers. A field after another is read from where it starts.
#[test]
fn a_list_of_words_alone() {
    let code = "\
let xs = list(capacity: 2)
xs.push(record(a: is_closed, b: close > open))
let b = xs.at(0).b";
    let expected = "\
n0 = close
n1 = open
n2 = 0
w0 = is_closed
l0: let 2 of 2w
0: charge 9
1: list l0
2: copy w1, w0
3: less w2, n1, n0
4: list_push l0, w1, 2
5: charge 3
6: list_at l0, n2, w1, +w1   # `b`, after `a`
";
    check_listing(code, expected);
}

// Reading one field of `position` reads that field alone, also of an earlier bar.
#[test]
fn a_field_of_the_position_is_read_alone() {
    let listing = |value: &str| {
        let source = format!("chartscript 1\nstrategy \"t\"\nlet x = {value}\n");
        let program = compile_source(&source, &[]).unwrap();
        program.listing().to_string()
    };
    for (field, register, file) in [
        ("size", "n0", 'n'),
        ("entry", "n0", 'n'),
        ("pnl", "n0", 'n'),
        ("side", "w0", 'w'),
    ] {
        let expected =
            format!("{register} = position.{field}\n0: charge 1\n1: copy {file}1, {file}0\n");
        assert_eq!(listing(&format!("position.{field}")), expected);
        let own = listing(&format!("position.{field}[1]"));
        assert_eq!(own.matches(" = position.").count(), 1, "{own}");
        for found in [own, listing(&format!("position[1].{field}"))] {
            assert_eq!(found.matches(": history ").count(), 1, "{found}");
        }
    }
}
