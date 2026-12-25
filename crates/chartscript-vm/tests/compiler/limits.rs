//! Scripts at the limits: 250,000 operations, 256 levels of nesting in the plugin's stack, and the
//! bytes a program takes (ADR 0014, ADR 0015, ADR 0023).

use core::fmt::Write as _;

use chartscript_check::check;
use chartscript_syntax::{MAX_NESTING, PLUGIN_STACK_SIZE, parse};
use chartscript_vm::{CompileError, MAX_OPERATIONS, Program, Settings, compile};

use crate::scripts::{compile_code, compile_source, error_of, script};

/// Compiles `code` in a stack of `PLUGIN_STACK_SIZE` bytes: the program's own on WASM, which the
/// tests are linked with, and a thread's elsewhere. The checker's tests run it in the same stack.
fn compile_in_plugin_stack(code: &str) -> Result<Program, CompileError> {
    let source = script(code);
    let tree = parse(&source).unwrap();
    let checked = check(&tree);
    assert!(!checked.has_errors(), "the checker takes {code}");
    if cfg!(target_family = "wasm") {
        return compile(&checked, &Settings::new());
    }
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(PLUGIN_STACK_SIZE)
            .spawn_scoped(scope, || compile(&checked, &Settings::new()))
            .unwrap()
            .join()
            .unwrap()
    })
}

const PAST: &str = "once its functions and loops are expanded, this script has more than 250,000 \
                    operations; it passes the limit ";

/// A script of exactly `count` operations: calls of a function of 1,002, and assignments.
fn script_of(count: u32) -> String {
    // The function has its `let`, its 1,000 assignments and its `return`. A call and the `y = …`
    // around it cost 2 more.
    const CALL: u32 = 1_004;
    // The `let y` is the first.
    let rest = count.strict_sub(1);
    let calls = usize::try_from(rest.strict_div(CALL)).unwrap();
    let assignments = usize::try_from(rest.strict_rem(CALL)).unwrap();
    format!(
        "fn f() {{\nlet x = 0\n{}return x\n}}\nlet y = 0\n{}{}",
        "x = 1\n".repeat(1_000),
        "y = f()\n".repeat(calls),
        "y = 1\n".repeat(assignments)
    )
}

// ADR 0014, "Compiling": at most 250,000 operations.
#[test]
fn a_script_has_at_most_250_000_operations() {
    let most = compile_code(&script_of(MAX_OPERATIONS));
    assert_eq!(most.operations(), MAX_OPERATIONS, "exactly the limit");
    // `let y` is on line 1007, 249 calls come after it, and then the 3 assignments that are left. One
    // more is the last line.
    let past = error_of(&script_of(MAX_OPERATIONS.strict_add(1)));
    let line = 1_007 + 249 + 4;
    assert_eq!(
        past,
        format!("Line {line}, column 1: {PAST}here"),
        "one more is too many"
    );
}

// ADR 0014, "Compiling": the error points at the call or loop in the script's own code that passes
// the limit, or at the operation when it's in neither.
#[test]
fn the_error_points_at_the_scripts_own_code() {
    // 200,000 operations in a function's calls, and then 100,000 `+` in one expression.
    let sum = " + 1".repeat(1_000);
    let before = "fn f(a) = a\nlet y = 0\n".to_owned();
    let calls = "y = f(1)\n".repeat(50_000);
    let own = format!("{before}{calls}{}", format!("y = 1{sum}\n").repeat(50));
    // The 49,999 left are 49 of those lines, of 1,001 each, and 950 of the next one's `+`. Its
    // first `+` is in column 7, and each other 4 further.
    let error = error_of(&own);
    assert_eq!(
        error,
        format!("Line 50054, column 3807: {PAST}here"),
        "in the script's own operations"
    );
    // Each line costs 9, so after 27,777 of them 6 units are left. The next one's calls and its two
    // `+` take those, and the `= …` of `a` is one too many.
    let nested = "fn a(x) = x + 1 + 1\nfn b(x) = a(x)\nlet y = 0\n";
    let deep = format!("{nested}{}", "y = b(close)\n".repeat(27_800));
    assert_eq!(
        error_of(&deep),
        format!("Line 27783, column 5: {PAST}in the call here"),
        "at the call of `b`, not in `a`"
    );
}

/// The deepest `nested` that parses, up to the 256 levels a script may nest. Some constructs are
/// more than one level.
fn deepest(nested: impl Fn(usize) -> String) -> String {
    (1..=MAX_NESTING)
        .rev()
        .map(nested)
        .find(|code| parse(&script(code)).unwrap().errors().is_empty())
        .unwrap()
}

// ADR 0015, "Limits": each kind of nesting at its deepest compiles in the plugin's stack.
#[test]
fn the_deepest_nesting_fits_the_plugin_stack() {
    let blocks = |open: &str| {
        deepest(|depth| {
            let opened: Vec<String> = (0..depth)
                .map(|level| open.replace('#', &level.to_string()))
                .collect();
            let closed = "}\n".repeat(depth);
            format!("let t = 0\n{}\nt += 1\n{closed}", opened.join("\n"))
        })
    };
    let around = |before: &str, middle: &str, after: &str| {
        deepest(|depth| {
            format!(
                "fn f(a) = a\nlet xs = list(capacity: 2)\nxs.push(1)\nlet x = {}{middle}{}",
                before.repeat(depth),
                after.repeat(depth)
            )
        })
    };
    for (what, code) in [
        ("brackets", around("(", "close", ")")),
        ("negations", around("-", "close", "")),
        ("sums in brackets", around("(1 + ", "close", ")")),
        ("calls", around("abs(", "close", ")")),
        ("calls of a function", around("f(", "close", ")")),
        ("indicators", around("ema(", "close", ", 3)")),
        (
            "values of `value_when`",
            around("value_when(true, ", "close", ")"),
        ),
        ("places in a list", around("xs.at(", "close", ")")),
        (
            "places in one of two lists",
            around("(if true then xs else xs).at(", "close", ")"),
        ),
        (
            "choices of lists",
            around("(if true then xs else ", "xs", ")"),
        ),
        ("calls that give a list", around("f(", "xs", ")")),
        ("indexes", around("close[", "0", "]")),
        ("fields of records", around("record(a: ", "close", ").a")),
        ("bools", around("not (true and ", "true", ")")),
        ("choices", around("if true then 1 else (", "close", ")")),
        (
            "conditions",
            around("(if (", "true", ") then true else false)"),
        ),
        (
            "choices of colours",
            around("if true then up else (", "down", ")"),
        ),
        ("faded colours", around("fade(", "up", ", 40%)")),
        ("ifs", blocks("if t < 1 {")),
        ("loops", blocks("for v# in 0..2 {")),
    ] {
        let compiled = compile_in_plugin_stack(&code);
        assert!(compiled.is_ok(), "{what} compile");
    }
}

// The same for a value in the braces of a text, which can't have another text in it.
#[test]
fn the_deepest_value_in_a_text_fits_the_plugin_stack() {
    for call in ["abs(", "xs.at("] {
        let code = deepest(|depth| {
            let (open, close) = (call.repeat(depth), ")".repeat(depth));
            format!("let xs = list(capacity: 2)\nxs.push(1)\nlet x = \"{{{open}close{close}}}\"")
        });
        let compiled = compile_in_plugin_stack(&code);
        assert!(compiled.is_ok(), "{call} compiles");
    }
}

// ADR 0014, "Limits checked before the first bar": a copy of a list counts like the list, also the one that a `for` over
// a call makes, and the error points at it (GRAMMAR.md §5).
#[test]
fn copies_of_lists_count_towards_the_storage() {
    let fields: Vec<String> = (0..64).map(|index| format!("f{index}: 1")).collect();
    let code = |copies: &str| {
        format!(
            "fn same(l) = l\nlet xs = list(capacity: 10_000)\nxs.push(record({}))\n{copies}",
            fields.join(", ")
        )
    };
    let message = "this script needs 35 MiB for its state, history, lists and indicators, and a script may use \
                   32 MiB; this copy of a list is the largest part";
    // The list takes 5,120,000 bytes, and a `state` twice that.
    compile_code(&code("state a = xs\nstate b = xs\nlet c = xs"));
    assert_eq!(
        error_of(&code("state a = xs\nstate b = xs\nstate c = xs")),
        format!("Line 6, column 11: {message}")
    );
    let loops = "for r in same(xs) { }\n";
    compile_code(&code(&loops.repeat(5)));
    assert_eq!(
        error_of(&code(&loops.repeat(6))),
        "Line 4, column 10: this script needs 35 MiB for its state, history, lists and indicators, and a script may use \
         32 MiB; this list is the largest part"
    );
}

// ADR 0014, "Limits checked before the first bar": a kernel counts the values of its windows, at 8 bytes each,
// so 419 of the longest fit in 32 MiB. The error is at the first of the largest.
#[test]
fn indicators_count_towards_the_storage() {
    let averages = |count: usize| {
        let lines: Vec<String> = (0..count)
            .map(|index| format!("let a{index} = sma(close, 10_000)"))
            .collect();
        format!(
            "let e = ema(close, 10_000)\nlet s = sma(close, 9_999)\n{}",
            lines.join("\n")
        )
    };
    compile_code(&averages(418));
    assert_eq!(
        error_of(&averages(419)),
        "Line 5, column 10: this script needs 33 MiB for its state, history, lists and indicators, and a \
         script may use 32 MiB; this indicator is the largest part"
    );
}

// The same for `value_when`, which keeps `occurrence + 1` values, of 8 bytes for a number and 4 for anything else
// (ADR 0014, "Limits checked before the first bar"). Each call here keeps 10,001 × 12 bytes, so 279 fit in
// 32 MiB.
#[test]
fn what_value_when_keeps_counts_towards_the_storage() {
    let calls = |count: usize| {
        let lines: Vec<String> = (0..count)
            .map(|index| {
                format!("let a{index} = value_when(close > 1, record(x: close, y: true), 10_000)")
            })
            .collect();
        lines.join("\n")
    };
    compile_code(&calls(279));
    assert_eq!(
        error_of(&calls(280)),
        "Line 3, column 10: this script needs 33 MiB for its state, history, lists and indicators, and a \
         script may use 32 MiB; this indicator is the largest part"
    );
}

/// Checks that the statement `line`, over and over in the script's own code, takes at most 192 bytes an
/// operation, as an output can't be in a function.
fn check_own_bytes(line: &str) {
    check_own_bytes_after("", line);
}

/// The same after `setup`, once.
fn check_own_bytes_after(setup: &str, line: &str) {
    let repeated: Vec<String> = (0..2_000)
        .map(|index| line.replace('#', &index.to_string()))
        .collect();
    let code = format!("{setup}\n{}", repeated.join("\n"));
    check_bytes_of(&compile_code(&code), line);
}

/// Checks that `program`, which is full of `line`, takes at most 192 bytes an operation.
fn check_bytes_of(program: &Program, line: &str) {
    let operations = usize::try_from(program.operations()).unwrap();
    let bytes = program.size_in_bytes().div_ceil(operations);
    assert!(
        (8..=192).contains(&bytes),
        "`{line}` takes {bytes} bytes for each operation"
    );
}

// ADR 0023: an output with the values it draws, in the run in progress and in the last one.
#[test]
fn outputs_take_at_most_192_bytes_an_operation() {
    for line in [
        "plot(close, \"#\")",
        "hline(1, \"#\")",
        "marker(is_closed, \"#\")",
        "fill(open, close)",
        "paint_candles(up)",
        "paint_background(up)",
        "show(\"\", \"\", 1)",
    ] {
        check_own_bytes(line);
    }
}

// The same for the `when`s of a strategy and what they fire, with the room a machine has for each.
#[test]
fn whens_take_at_most_192_bytes_an_operation() {
    for line in [
        "when true { }",
        "when true { cancel() }",
        "when true { alert(\"\") }",
        "when true { alert(\"{close}\") }",
        "when true { alert(\"a{close}b{open}c{close > open}d\") }",
        "when true { exit(all) }",
        "when true { enter(long, size: 1) }",
        "let p# = position",
        "let p# = position[1]",
    ] {
        let repeated: Vec<String> = (0..2_000)
            .map(|index| line.replace('#', &index.to_string()))
            .collect();
        let source = format!("chartscript 1\nstrategy \"t\"\n{}\n", repeated.join("\n"));
        check_bytes_of(&compile_source(&source, &[]).unwrap(), line);
    }
    let many = "cancel()\n".repeat(2_000);
    let source = format!("chartscript 1\nstrategy \"t\"\nwhen true {{\n{many}}}\n");
    check_bytes_of(&compile_source(&source, &[]).unwrap(), "cancel()");
}

/// A function of one statement repeated, called until the script has about 25,000 operations. What an
/// operation takes doesn't depend on how many there are. The function starts with `setup`, once.
fn full_of(prelude: &str, setup: &str, statement: &str) -> Program {
    let mut body = format!("{setup}\n");
    for index in 0..200 {
        writeln!(body, "{}", statement.replace('#', &index.to_string())).unwrap();
    }
    let code = |calls: usize| {
        format!(
            "{prelude}\nfn work(a, b, r, m) {{\n{body}return a\n}}\nlet r = {}\n\
             let m = record(a: 1, b: 2, c: 3, d: 4, e: 5, f: 6, g: true)\nlet y = 0\n{}",
            record(7),
            "y = work(close, is_closed, r, m)\n".repeat(calls)
        )
    };
    let units = |calls| compile_code(&code(calls)).operations();
    let one = units(2).strict_sub(units(1));
    let calls = 25_000_u32.div_ceil(one);
    compile_code(&code(usize::try_from(calls).unwrap()))
}

fn record(fields: usize) -> String {
    let written: Vec<String> = (0..fields).map(|index| format!("f{index}: 1")).collect();
    format!("record({})", written.join(", "))
}

/// Checks that an operation takes at most 192 bytes of program and registers in a script full of
/// `statement` (ADR 0023, "Consequences"; issue #120).
fn check_bytes(prelude: &str, statement: &str) {
    check_bytes_after(prelude, "", statement);
}

/// The same after `setup`, in the same function.
fn check_bytes_after(prelude: &str, setup: &str, statement: &str) {
    let program = full_of(prelude, setup, statement);
    let operations = usize::try_from(program.operations()).unwrap();
    assert!(operations > 20_000, "enough to count: {operations}");
    let bytes = program.size_in_bytes().div_ceil(operations);
    assert!(
        bytes >= 8,
        "a cost takes 16 bytes, and has a few units: {bytes}"
    );
    assert!(
        bytes <= 192,
        "`{statement}` takes {bytes} bytes for each operation"
    );
}

#[test]
fn values_take_at_most_192_bytes_an_operation() {
    check_bytes("", "let x# = a");
    check_bytes("", "let x# = r");
    check_bytes("", &format!("let x# = {}", record(7)));
    check_bytes("", "let x# = b and b");
    check_bytes("", "let x# = min(a, a, a, a, a, a, a, a)");
}

#[test]
fn colours_take_at_most_192_bytes_an_operation() {
    check_bytes("", "let x# = if b then up else down");
    check_bytes("", "let x# = fade(up, 40%)");
    check_bytes("", "let x# = mix(up, down, 40%)");
}

#[test]
fn indicators_take_at_most_192_bytes_an_operation() {
    // A call takes the same room in the program whatever its arguments, so those that count the fewest
    // operations take the most bytes for each. The windows aren't in the program.
    for call in [
        "ema(a, 3)",
        "sma(a, 1)",
        "rsi(a, 3)",
        "atr(3)",
        "crossover(a, 3)",
        "tr()",
        "heikin_ashi()",
        "mfi(length: 1)",
        "donchian(length: 1)",
        "adx()",
        "supertrend()",
        "keltner(a)",
        "stoch()",
        "ichimoku()",
        "value_when(b, a)",
        "value_when(b, r)",
    ] {
        check_bytes("", &format!("let x# = {call}"));
    }
}

#[test]
fn lists_take_at_most_192_bytes_an_operation() {
    let declared = "let x# = list(capacity: 1)";
    check_bytes("", &format!("{declared}\nx#.push(a)"));
    check_bytes("", &format!("{declared}\nx#.push(r)"));
    check_bytes("", &format!("{declared}\nif b {{ x#.push(m) }}"));
    check_bytes("", "state x# = list(capacity: 1)\nx#.push(m)\nx#.clear()");
    check_bytes(
        "",
        &format!("{declared}\nx#.push(m)\nx#.set(0, m)\nx#.remove(0)"),
    );
    check_bytes(
        "",
        &format!("{declared}\nx#.push(m)\nfor i# in x# {{ }}\nfor j# in x# {{ }}"),
    );
    check_bytes(
        "",
        &format!("{declared}\nx#.push(m)\nlet y# = x#.at(0).g\nlet z# = x#.size()"),
    );
}

#[test]
fn texts_take_at_most_192_bytes_an_operation() {
    let setup = "let t = \"a\"\nlet q = record(a: t, b: t, c: t, d: t, e: t, f: t, g: t)";
    for code in [
        "let x# = \"a\"",
        "let x# = t",
        "let x# = \"{a}\"",
        "let x# = \"{t}\"",
        "let x# = \"{t}{a}{b}{t}\"",
        "let x# = if b then t else \"\"",
        "let x# = q",
        "let x# = same(t)",
        "t = \"{t}\"",
        "t += t",
        "let x# = t + t",
        "let x# = t + t + t + t",
        "let x# = t == t",
        "let x# = if t != t then t else \"\"",
    ] {
        check_bytes_after("fn same(v) = v", setup, code);
    }
    check_own_bytes_after("let t = \"a\"", "when true { alert(t) }");
}

/// `record(…)` with this many numbers, bools and texts, which names `c`, `b` and `t` hold.
fn mixed_record(nums: usize, bools: usize, texts: usize) -> String {
    let kinds = [("n", "c", nums), ("b", "b", bools), ("t", "t", texts)];
    let fields: Vec<String> = kinds
        .into_iter()
        .flat_map(|(field, value, count)| {
            (0..count).map(move |index| format!("{field}{index}: {value}"))
        })
        .collect();
    format!("record({})", fields.join(", "))
}

// ADR 0023: also for records that a script copies to registers of their own, whatever they hold.
#[test]
fn copies_of_records_take_at_most_192_bytes_an_operation() {
    for (nums, bools, texts) in [
        (0, 0, 1),
        (0, 0, 7),
        (0, 0, 15),
        (0, 0, 23),
        (0, 0, 63),
        (1, 1, 5),
        (1, 0, 6),
        (8, 8, 7),
    ] {
        let setup = format!(
            "fn same(v) = v\nlet c = close\nlet b = c > open\nlet t = \"a\"\nlet q = {}",
            mixed_record(nums, bools, texts)
        );
        for line in [
            "let x# = q",
            "let x# = if b then q else q",
            "let x# = same(q)",
        ] {
            check_own_bytes_after(&setup, line);
        }
    }
}

// ADR 0023: a script of the most operations compiles, with as many registers for texts as one can have.
#[test]
fn a_script_full_of_copies_of_texts_compiles() {
    // Each copy costs 1, and 1 for every 8 of its 63 values.
    let copies: Vec<String> = (0..31_237)
        .map(|index| format!("let a{index} = q"))
        .collect();
    let code = format!(
        "let t = \"a\"\nlet q = {}\n{}",
        mixed_record(0, 0, 63),
        copies.join("\n")
    );
    let program = compile_code(&code);
    assert!(program.operations() > 249_900, "{}", program.operations());
}

#[test]
fn lists_as_values_take_at_most_192_bytes_an_operation() {
    let same = "fn same(l) = l";
    let lists = "let xs = list(capacity: 1)\nxs.push(m)\nlet ys = list(capacity: 1)\nys.push(a)";
    for code in [
        "let x# = xs",
        "let x# = ys",
        "state x# = ys",
        "let x# = list(capacity: 1).size()",
        "let x# = (if b then ys else ys).size()",
        "let x# = (if b then xs else xs).size()",
        "let x# = same(ys).size()",
        "let x# = same(same(xs)).size()",
        "for x# in same(ys) { }",
        "for x# in if b then xs else xs { }",
    ] {
        check_bytes_after(same, lists, code);
    }
    // Of all that a script can write, these take the most for each operation, so they're counted without a function
    // around them.
    let setup = "let b = close > open\nlet ys = list(capacity: 1)\nys.push(close)";
    check_own_bytes_after(setup, "let x# = if b then ys else ys");
    check_own_bytes_after(setup, "state x# = if b then ys else ys");
}

#[test]
fn choices_take_at_most_192_bytes_an_operation() {
    check_bytes("", "if b { }");
    check_bytes("", "if b { } else if b { } else { }");
    check_bytes("", "if b { return a }");
    check_bytes("", "for i# in 0..0 { }");
    check_bytes("", "let x# = if b then r else r");
}

#[test]
fn chains_of_choices_take_at_most_192_bytes_an_operation() {
    for conditions in [1, 2, 3, 10] {
        let chain = "if b then m else ".repeat(conditions);
        check_bytes("", &format!("let x# = {chain}m"));
    }
}

#[test]
fn calls_take_at_most_192_bytes_an_operation() {
    check_bytes("fn same(v) = v", "let x# = same(r)");
    check_bytes("fn none() = 1", "let x# = none()");
    let late = "fn late(c, v) {\nif c { return v }\nreturn v\n}";
    check_bytes(late, "let x# = late(b, r)");
}

#[test]
fn what_is_kept_takes_at_most_192_bytes_an_operation() {
    check_bytes("", "let x# = a[1]");
    check_bytes("", "let x# = (a + 1)[1]");
    check_bytes("", "let x# = (m)[2]");
    check_bytes("", "let x# = long[1]");
    check_bytes("", "let x# = m[1][1][1][1][1][1][1][1]");
    check_bytes("", "let x# = m[1].a[1][1][1][1][1][1][1]");
    check_bytes("", "state x# = m");
    let kept = "fn kept(v) {\nstate s = v\nreturn s[1]\n}";
    check_bytes(kept, "let x# = kept(m)");
}

// ADR 0023: what's never expanded takes nothing. The names in a loop that never runs would need
// registers that no operation pays for.
#[test]
fn a_body_takes_registers_for_what_it_writes() {
    let small = compile_code("let x = close + 1").size_in_bytes();
    let unread = "fn big(p) {\nlet a = p\nlet b = p\nlet c = p\nreturn 1\n}\nlet x = close + 1";
    assert_eq!(
        compile_code(unread).size_in_bytes(),
        small,
        "nothing calls it"
    );
    // Each pass of this loop would keep state, so it's unrolled, and it makes none.
    let looped = |body: &str| {
        let code = format!("let x = 0\nfor i in 0..0 {{ x = (x + 1)[1]\n{body} }}");
        compile_code(&code).size_in_bytes()
    };
    let constants: Vec<String> = (0..500).map(|number| format!("x = {number}")).collect();
    assert_eq!(looped(&constants.join("\n")), looped(""), "nothing runs it");
}
