//! Every rule for types, with scripts that follow it and scripts that break it, and the full text
//! of each error (LANGUAGE.md §5 to §7; BUILTINS.md §1 and §3; ADR 0004, ADR 0005, ADR 0007 and
//! ADR 0020).
//!
//! The code of each case goes after a version line and an indicator's header, so its first line is
//! line 3, unless it starts with its own header.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use chartscript_check::builtins::ValueType;
    use chartscript_check::{Names, TypeKind, Types, check_types, resolve_names};
    use chartscript_syntax::ast::{AstNode, LetDecl};
    use chartscript_syntax::{SyntaxTree, parse};

    const LANGUAGE_MD: &str = include_str!("../../../docs/LANGUAGE.md");

    /// `code` after a version line, and after an indicator's header unless it has a header.
    fn script(code: &str) -> String {
        let headers = ["indicator ", "strategy ", "library "];
        if headers.iter().any(|header| code.starts_with(header)) {
            format!("chartscript 1\n{code}\n")
        } else {
            format!("chartscript 1\nindicator \"x\"\n{code}\n")
        }
    }

    /// The tree, names and types of `code`, which must parse.
    fn checked(code: &str) -> (String, SyntaxTree, Names, Types) {
        let source = script(code);
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors(), [], "{code} parses");
        let names = resolve_names(&tree);
        let types = check_types(&tree, &names);
        (source, tree, names, types)
    }

    /// The errors for `code`, names' and types', as the text each points at and its message.
    fn errors(code: &str) -> Vec<(String, String)> {
        let (source, _, names, types) = checked(code);
        names
            .errors()
            .iter()
            .chain(types.errors())
            .map(|error| {
                let text = error.span.text(&source).to_owned();
                (text, error.message(&source).to_string())
            })
            .collect()
    }

    /// Checks `code` has no error.
    fn checks(code: &str) {
        assert_eq!(errors(code), [], "{code} checks");
    }

    /// Checks `code` has exactly the one error `(text, message)`.
    fn fails(code: &str, text: &str, message: &str) {
        assert_eq!(
            errors(code),
            [(text.to_owned(), message.to_owned())],
            "for {code}"
        );
    }

    /// The type of the `let` named `name` in `code`, as a short name.
    fn type_of(code: &str, name: &str) -> String {
        let (_, tree, names, types) = checked(code);
        let mut stack = vec![tree.root()];
        while let Some(node) = stack.pop() {
            stack.extend(node.children());
            let Some(declaration) = LetDecl::cast(node) else {
                continue;
            };
            if declaration
                .name()
                .map(|token| token.text().to_owned())
                .as_deref()
                != Some(name)
            {
                continue;
            }
            let id = names.declared_by(declaration.syntax().id()).unwrap();
            return describe(&types, types.of_declaration(id).unwrap());
        }
        panic!("no `let {name}` in {code}");
    }

    fn describe(types: &Types, ty: chartscript_check::Type) -> String {
        match types.kind(ty) {
            TypeKind::Value(value) => format!("{value:?}"),
            TypeKind::Record(fields) => {
                let written: Vec<String> = fields
                    .iter()
                    .map(|field| format!("{}: {}", field.name(), describe(types, field.ty())))
                    .collect();
                format!("record({})", written.join(", "))
            }
            TypeKind::List(item) => format!("list of {}", describe(types, item)),
            TypeKind::Nothing => String::from("nothing"),
            TypeKind::Unknown => String::from("unknown"),
            _ => panic!("a new kind of type"),
        }
    }

    /// Every error for types and calls: the code, the text the error points at and its message.
    /// LANGUAGE.md §7's table has each message.
    const FAILS: &[(&str, &str, &str)] = &[
        // BUILTINS.md §1: arguments of the wrong type, with the fix Pine habits need.
        (
            "plot(close, \"Close\", color: 1)",
            "1",
            "`plot`'s `color:` takes a colour; this is a number",
        ),
        (
            "fill(close, open, opacity: 10)",
            "10",
            "`fill`'s `opacity:` takes a fraction; this is a number; write a fraction with `%`, \
             such as `10%`",
        ),
        (
            "let s = sma(close, 50%)",
            "50%",
            "`sma`'s `length` takes a number; this is a fraction; write it as the plain number \
             `0.5`",
        ),
        (
            "input share = 50% \"S\"\nlet s = sma(close, share)",
            "share",
            "`sma`'s `length` takes a number; this is a fraction; write it as a plain number, \
             such as `0.5` for `50%`",
        ),
        (
            "let r = rsi(close, 14)\nwhen r > 70 {\n    alert(r)\n}",
            "r",
            "`alert`'s `message` takes text; this is a number; put it in text with braces, as \
             in `\"{x}\"`",
        ),
        (
            "let n = bars_since(close)",
            "close",
            "`bars_since`'s `cond` takes a bool; this is a number; compare it, as in `x > 0`",
        ),
        (
            "let d = bars(\"D\")",
            "\"D\"",
            "`bars`'s `tf` takes a timeframe; this is text; write a timeframe such as `1d` or \
             `4h`",
        ),
        (
            "paint_candles(\"red\")",
            "\"red\"",
            "`paint_candles`'s `color` takes a colour; this is text; write a colour such as `up` \
             or `#7c5cff`",
        ),
        (
            "show(\"RSI\", \"Now\", up)",
            "up",
            "`show`'s `value` takes a number, text or a bool; this is a colour",
        ),
        (
            "strategy \"s\", fees: 0.1",
            "0.1",
            "`strategy`'s `fees:` takes a fraction; this is a number; write a fraction with `%`, \
             such as `10%`",
        ),
        (
            "fn mid(a, b) = (a + b) / 2\nlet m = mid(\"a\", 1)",
            "\"a\"",
            "`mid`'s `a` takes a number; this is text",
        ),
        // LANGUAGE.md §5: conditions are bools.
        (
            "if volume {\n}",
            "volume",
            "the condition of `if` is a bool, such as `close > open`; this is a number",
        ),
        (
            "when 1 {\n}",
            "1",
            "the condition of `when` is a bool, such as `close > open`; this is a number",
        ),
        (
            "let b = close > open and 1",
            "1",
            "`and` takes bools, such as `close > open`; this is a number",
        ),
        // LANGUAGE.md §5 and §7: operators.
        (
            "let x = up * 2",
            "up",
            "`*` takes numbers; this is a colour",
        ),
        (
            "let x = 5% mod 2",
            "5%",
            "`mod` takes numbers; this is a fraction",
        ),
        (
            "let x = close < \"a\"",
            "\"a\"",
            "`<` compares numbers and fractions; this is text",
        ),
        (
            "let r = rsi(close, 14)\nlet t = \"RSI \" + r",
            "r",
            "`+` joins text only to text; to put a value in text, write it in braces, as in \
             `\"RSI {r}\"`",
        ),
        (
            "let x = close + 2%",
            "close + 2%",
            "a fraction and a plain number can't be added or subtracted; for 2% more than `x`, \
             write `x + x * 2%`",
        ),
        (
            "let x = 50% * 50%",
            "50% * 50%",
            "two fractions can't be multiplied or divided; write one as a plain number, such as \
             `0.5`",
        ),
        (
            "let x = close / 50%",
            "close / 50%",
            "`/` can't divide by a fraction; write it as a plain number, such as `0.5`",
        ),
        (
            "state side = flat\nlet x = side == 1",
            "side == 1",
            "`==` compares two values of the same type; the sides are a side and a number",
        ),
        (
            "let bb = bbands(close)\nlet x = bb == bb",
            "bb",
            "`==` doesn't compare records; compare their fields, as in `a.price == b.price`",
        ),
        (
            "let xs = list(capacity: 2)\nlet x = xs != xs",
            "xs",
            "`!=` doesn't compare lists",
        ),
        (
            "let x = close ?? up",
            "close ?? up",
            "both sides of `??` have one type; the sides are a number and a colour",
        ),
        (
            "let x = true ?? false",
            "true",
            "`??` replaces `na`, which only a number or a colour can be; this is a bool",
        ),
        (
            "let hit = close > open\nlet x = hit is na",
            "hit",
            "`is na` checks a number or a colour, which can be `na`; this is a bool",
        ),
        (
            "let x = if close > open then 1 else \"x\"",
            "\"x\"",
            "the branches of an `if` give one type; this one is text, and the first is a number",
        ),
        (
            "let x = if close > open then \"x\" else na",
            "na",
            "the branches of an `if` give one type; this one is `na`, and the first is text; \
             `na` is a missing number or colour, so write `\"\"` for empty text instead",
        ),
        // LANGUAGE.md §5: a name keeps its type.
        (
            "let x = 1\nx = \"a\"",
            "\"a\"",
            "`x` holds a number, so it can't hold text",
        ),
        (
            "state hit = na\nhit = true",
            "true",
            "`hit` holds `na`, so it can't hold a bool; `na` is a missing number or colour, so \
             write `false` instead",
        ),
        (
            "fn f(a) {\n    if a > 0 {\n        return 1\n    }\n    return \"x\"\n}",
            "\"x\"",
            "an earlier `return` gives a number, so this one can't give text",
        ),
        (
            "fn f(a) {\n    if a > 0 {\n        return 1\n    }\n}\nlet x = f(1)",
            "f",
            "`f` doesn't return a value on every path; end its body with a `return`",
        ),
        // LANGUAGE.md §5: a parameter has one type in every call.
        (
            "fn twice(a) = if close > open then a else a\nlet n = twice(1)\nlet t = twice(up)",
            "up",
            "`twice`'s `a` takes a number (fixed as a number by the call on line 4); this is a \
             colour; write the parameter's type, or write a second function",
        ),
        (
            "fn same(a) = a\nlet x = same(na)",
            "na",
            "`same`'s `a` has no type yet, and `na` could be a number or a colour; write the \
             parameter's type, as in `a: number`",
        ),
        (
            "state xs = list(capacity: 5)\nxs.push(1)\nxs.push(\"a\")",
            "\"a\"",
            "this list holds numbers; this is text",
        ),
        (
            "state xs = list(capacity: 5)\nlet first = xs.at(0).bar + 1\n\
             xs.push(record(bar: \"a\"))",
            "record(bar: \"a\")",
            "this list holds records with `bar` (a number); this is a record with `bar` (text)",
        ),
        // BUILTINS.md §9 and §14: what `value_when` and `exit` take.
        (
            "let xs = list(capacity: 2)\nlet x = value_when(close > open, xs)",
            "xs",
            "`value_when`'s `src` keeps values from earlier bars, which a list has none of; pass \
             one of its items",
        ),
        (
            "exit(flat)",
            "flat",
            "`exit`'s `side` is `long`, `short` or `all`, written out",
        ),
        // LANGUAGE.md §7: calls and their values.
        (
            "let p = plot(close, \"Close\")",
            "plot(close, \"Close\")",
            "`plot` gives no value; call it on its own line, without `let`",
        ),
        (
            "sma(close, 14)",
            "sma(close, 14)",
            "this call's value is never used; assign it with `let`, or pass it to a function \
             such as `plot`",
        ),
        (
            "let x = close(1)",
            "close(1)",
            "this is a number, so it can't be called",
        ),
        (
            "let t = tr",
            "tr",
            "`tr` is a function; call it, as in `tr()`",
        ),
        (
            "let s = sma",
            "sma",
            "`sma` is a function; call it, as in `sma(…)`",
        ),
        (
            "use \"levels\" 1.x as lv\nlet l = lv",
            "lv",
            "`lv` is a library; call one of its functions, as in `lv.name(…)`",
        ),
        // LANGUAGE.md §7: fields and methods.
        (
            "let bb = bbands(close)\nlet x = bb.lowr",
            "lowr",
            "this record has no field `lowr`; did you mean `lower`?",
        ),
        (
            "let bb = bbands(close)\nlet x = bb.top",
            "top",
            "this record has no field `top`; its fields are `lower`, `mid` and `upper`",
        ),
        (
            "let x = close.high",
            "high",
            "this is a number, which has no fields",
        ),
        (
            "let x = na\nlet y = x.price",
            "price",
            "this is `na`, which has no fields",
        ),
        (
            "let xs = list(capacity: 2)\nlet n = xs.size",
            "size",
            "`size` is a list method; call it with brackets, as in `xs.size()`",
        ),
        (
            "let xs = list(capacity: 2)\nlet n = xs.get(0)",
            "get",
            "a list has no `get`; did you mean `at`?",
        ),
        (
            "let xs = list(capacity: 2)\nlet n = xs.first()",
            "first",
            "a list has no `first`; its methods are `push`, `at`, `set`, `remove`, `size` and \
             `clear`",
        ),
        (
            "close.push(1)",
            "push",
            "`push` is a list method, and this is a number",
        ),
        (
            "state xs = na\nxs.push(1)",
            "push",
            "`push` is a list method, and this is `na`",
        ),
        // BUILTINS.md §1: arguments.
        (
            "plot(close, \"Close\", linewidth: 2)",
            "linewidth",
            "`plot` has no `linewidth:`; did you mean `width:`?",
        ),
        (
            "plot(close, \"Close\", style: histogram)",
            "style",
            "`plot` has no `style:`; did you mean `kind:`?",
        ),
        (
            "let s = sma(close, 14, offset: 1)",
            "offset",
            "`sma` has no `offset:`; it takes `(src, length)`",
        ),
        (
            "let s = sma(close)",
            "sma(close)",
            "`sma` needs `length`; it takes `(src, length)`",
        ),
        (
            "when close > open {\n    enter(long)\n}",
            "enter(long)",
            "`enter` needs `size:`; it takes `(side, size:, stop: na, take: na, stop_price: na, \
             take_price: na, trail: na, limit: na)`",
        ),
        (
            "let s = sma(close, 14, 2)",
            "2",
            "`sma` takes `(src, length)`; remove this value",
        ),
        (
            "let b = bbands(close, 20)",
            "20",
            "`bbands` has more than one optional parameter, so it takes `length:` by name; write \
             `length: 20`",
        ),
        (
            "let xs = list(5)",
            "5",
            "`list` takes `capacity:` by name; write `capacity: 5`",
        ),
        (
            "let s = sma(close, length: 14)",
            "length: 14",
            "`sma` takes `length` in order, without its name; write `14`",
        ),
        (
            "plot(close, \"Close\", color: up, color: down)",
            "color",
            "`color:` is given twice; remove one",
        ),
        (
            "plot(close, color: up, \"Close\")",
            "\"Close\"",
            "values in order come before named ones; move this one before `color:`",
        ),
        // GRAMMAR.md §5: a pane script's labels say where they go.
        (
            "indicator \"x\" in pane\nwhen close > open {\n    label(\"Up\")\n}",
            "label(\"Up\")",
            "`label` in a pane needs `at:`, because its default, `close`, is on the chart's price \
             scale",
        ),
        // BUILTINS.md §14: a distance or a price, not both.
        (
            "when close > open {\n    enter(long, size: 25%, stop: 10, stop_price: 90)\n}",
            "stop_price: 90",
            "`stop:` and `stop_price:` are two ways to set one thing; keep one",
        ),
        // ADR 0020: multiples of the stop.
        (
            "let x = 3R",
            "3R",
            "`3R` is a multiple of the stop, so it can only be the value of `take:` or `trail:`",
        ),
        (
            "input reward = 3R \"Target\"\nlet x = \"Target {reward}\"",
            "reward",
            "`reward` is a multiple of the stop, so it can only be the value of `take:` or \
             `trail:`",
        ),
        (
            "when close > open {\n    enter(long, size: 25%, take: 3R)\n}",
            "3R",
            "`3R` is a multiple of the stop, so this call needs `stop:` or `stop_price:` \
             too",
        ),
        // LANGUAGE.md §2: the header.
        (
            "indicator \"RSI {n}\"",
            "\"RSI {n}\"",
            "a script's name can't change, so it can't have a `{…}`; for plain braces, write `{{` and \
             `}}`",
        ),
        (
            "strategy \"s\", capital: cap",
            "cap",
            "`capital:` has to be a plain value, such as `10_000`, because it's read before the script \
             runs; it can't be `na`, and it can't have a name, brackets or arithmetic",
        ),
        (
            "strategy \"s\", capital: 0",
            "0",
            "`capital:` has to be above 0, because the account starts with it; this one is 0",
        ),
        (
            "strategy \"s\", slippage: -1%",
            "-1%",
            "`slippage:` has to be from 0% to 100%; this one is -1%",
        ),
        (
            "strategy \"s\", pyramiding: 0",
            "0",
            "`pyramiding:` has to be a whole number from 1 to 1,000, because it's the most entries a \
             position can have, the first one included; this one is 0; write `1` to never add to a \
             position",
        ),
        // LANGUAGE.md §6: inputs.
        (
            "input n = 2 * 7 \"N\"",
            "2 * 7",
            "an input's default is written out, such as `14`, `25%`, `\"EMA\"`, `up` or `close`; \
             work out other values in a `let` below the input",
        ),
        (
            "let lo = 10\ninput n = 15 from lo to 20 \"N\"",
            "lo",
            "the `from` of a number input is written out, such as `14`; write the value itself, \
             without a name, brackets or arithmetic",
        ),
        (
            "input src = close from [1, 2] \"Source\"",
            "1",
            "an input whose default is a bar field lets the user pick another one, so it has no \
             range, step or choices; leave them out",
        ),
        (
            "input n = 14 from 1% to 50 \"N\"",
            "1%",
            "the `from` of a number input is a number; this is a fraction",
        ),
        (
            "input reward = 3R from 1R to 10R step 0.5 \"Target\"",
            "0.5",
            "the `step` of a risk input is a multiple of R; write `0.5R`",
        ),
        (
            "input share = 5% from 1% to 50% step 0.1 \"Share\"",
            "0.1",
            "the `step` of a fraction input is a fraction; write it with `%`, as in `0.1%`",
        ),
        (
            "input kind = \"EMA\" from [\"SMA\", 2] \"Average\"",
            "2",
            "each choice of a text input is text; this is a number",
        ),
        (
            "input kind = \"EMA\" from 1 to 2 \"Average\"",
            "1",
            "a text input has no range; list its choices instead, as in `from [\"A\", \"B\"]`",
        ),
        (
            "input tint = up from [up, down] \"Colour\"",
            "up",
            "a colour input has no choices",
        ),
        (
            "input enabled = true from 0 to 1 \"On\"",
            "0",
            "a bool input has no range",
        ),
        // LANGUAGE.md §7: text.
        (
            "let hit = close > open\nlet t = \"{hit:2}\"",
            ":2",
            "`:2` sets how many decimals a number prints with; this is a bool",
        ),
        (
            "let t = \"{up}\"",
            "up",
            "`{…}` in text prints a number, text, a bool or a timeframe; this is a colour",
        ),
        // ADR 0004: a constant's name for a value of its type.
        (
            "let up = #00ff00",
            "up",
            "`up` is a built-in colour (BUILTINS.md §3), so a colour can't have that name; pick \
             another name",
        ),
        (
            "fn f(long: side) = long",
            "long",
            "`long` is a built-in side (BUILTINS.md §3), so a side can't have that name; pick \
             another name",
        ),
        // LANGUAGE.md §5: lists and records.
        (
            "state xs = list(capacity: 5)\nxs = list(capacity: 5)",
            "xs",
            "`xs` is a list, so it can't be assigned after its declaration; change it with \
             `push`, `set`, `remove` or `clear`",
        ),
        (
            "let xs = list(capacity: 5)\nfor x in xs {\n    xs.push(x)\n}",
            "xs",
            "`xs` can't change inside a `for` over its own items; loop over its places with `at` \
             instead",
        ),
        (
            "fn f(xs) {\n    xs.push(1)\n    return 0\n}",
            "xs",
            "`xs` is a parameter, and a function can't change a list it's passed; change a copy, as \
             in `let copy = xs`",
        ),
        (
            "list(capacity: 5).push(1)",
            "push",
            "`push` only changes a list declared with `let` or `state`, by its name; a `let` of this one \
             is a new list, so changing it changes no other",
        ),
        (
            "for i in close {\n}",
            "close",
            "`for` goes over a range, as in `0..length`, or over a list; this is a number",
        ),
        (
            "for i in 0..\"a\" {\n}",
            "\"a\"",
            "the ends of a range are numbers; this is text",
        ),
        (
            "let x = close[\"a\"]",
            "\"a\"",
            "`[…]` counts bars back with a number; this is text",
        ),
        (
            "let r = record(1)",
            "record(1)",
            "`record` takes named fields, as in `record(price: high, bar: bar_index)`",
        ),
        (
            "let r = record()",
            "record()",
            "`record` takes named fields, as in `record(price: high, bar: bar_index)`",
        ),
        (
            "let xs = list(capacity: 2)\nlet r = record(items: xs)",
            "xs",
            "a record's field can't hold a list",
        ),
        (
            "let xs = list(capacity: 2)\nlet ys = list(capacity: 2)\nxs.push(ys)",
            "ys",
            "a list can't hold lists",
        ),
        (
            "fn add(v) {\n    let xs = list(capacity: 3)\n    xs.push(v)\n    return xs.size()\n}\n\
             let n = add(list(capacity: 2))",
            "v",
            "a list can't hold lists",
        ),
        (
            "fn make(v) = record(a: v)\nlet r = make(list(capacity: 2))",
            "v",
            "a record's field can't hold a list",
        ),
        // LANGUAGE.md §5: a parameter's written type.
        (
            "fn f(a: float) = a",
            "float",
            "`float` isn't a type; write `number`",
        ),
        (
            "fn f(a: string) = a",
            "string",
            "`string` isn't a type; write `text`",
        ),
        (
            "fn f(a: list) = a",
            "list",
            "a parameter's type can't be `list`; leave it out, and it's worked out from the calls",
        ),
        (
            "fn f(a: price) = a",
            "price",
            "`price` isn't a type; the types are `number`, `bool`, `text`, `color`, `dash`, \
             `kind`, `shape`, `place`, `side`, `timeframe`, `fraction` and `symbol`",
        ),
        (
            "fn f(r: risk) = 1",
            "risk",
            "a parameter's type can't be `risk`, because a multiple of the stop only goes in \
             `take:` and `trail:`; pass it to `enter` there",
        ),
    ];

    // Every error for types and calls has a line, a column and its full text (CONTRIBUTING.md,
    // "Tests").
    #[test]
    fn each_error_has_its_full_text() {
        for (code, text, message) in FAILS {
            fails(code, text, message);
        }
    }

    // LANGUAGE.md §7: every message is in the table of errors for types and calls.
    #[test]
    fn every_message_is_in_language_md() {
        for (code, _, message) in FAILS {
            assert!(LANGUAGE_MD.contains(message), "the message for {code}");
        }
    }

    // ADR 0014: a record of 65 fields, counting those of the records inside it, is too large.
    #[test]
    fn a_record_holds_at_most_64_fields() {
        let fields = |count: usize| -> String {
            (0..count)
                .map(|n| format!("f{n}: 1"))
                .collect::<Vec<String>>()
                .join(", ")
        };
        checks(&format!("let r = record({})", fields(64)));
        let inner = format!("record({})", fields(60));
        let code = format!("let r = record(a: 1, b: 2, c: 3, d: 4, e: {inner})");
        let errors = errors(&code);
        assert_eq!(errors.len(), 1, "one error");
        assert_eq!(
            errors[0].1, "a record has at most 64 fields, counting those of the records inside it",
            "the message"
        );
    }

    // ADR 0014: a record that the script builds counts the fields of an item in it, also if only the reads of the
    // item's fields say what it is.
    #[test]
    fn a_record_counts_the_fields_read_from_an_item_in_it() {
        let reads = |of: &str, count: usize| -> String {
            (0..count)
                .map(|n| format!("\nlet v{n} = {of}.f{n}"))
                .collect::<Vec<String>>()
                .concat()
        };
        let message = "a record has at most 64 fields, counting those of the records inside it";
        let list = "let xs = list(capacity: 2)";
        let built = "record(a: 1, b: xs.at(0))";
        checks(&format!("{list}\nlet r = {built}{}", reads("r.b", 62)));
        fails(
            &format!("{list}\nlet r = {built}{}", reads("r.b", 63)),
            built,
            message,
        );
        // An item that's too large by itself is the one mistake, whatever holds it or uses it.
        for code in [
            format!("let r = {built}{}", reads("r.b", 65)),
            format!("let r = xs.at(0){}\nlet t = \"{{r}}\"", reads("r", 65)),
            format!("let r = xs.at(0){}\nlet e = r == xs.at(1)", reads("r", 65)),
            format!("let r = xs.at(0){}\nplot(r.b, \"B\")", reads("r.b", 65)),
        ] {
            let found = errors(&format!("{list}\n{code}"));
            assert_eq!(found.len(), 1, "one error for {code}: {found:?}");
            assert_eq!(found[0].1, message, "the error for {code}");
        }
        fails("fn f(p) = p.next == p", "next", message);
        // Another record that's too large is another mistake.
        let first = reads("xs.at(0)", 65);
        let second = reads("r.b", 63).replace("let v", "let w");
        let two = format!(
            "{list}\nlet ys = list(capacity: 2)\nlet r = record(a: 1, b: ys.at(0)){first}{second}"
        );
        assert_eq!(
            errors(&two),
            [("record(a: 1, b: ys.at(0))", message), ("f64", message)]
                .map(|(text, says)| (text.to_owned(), says.to_owned())),
        );
    }

    // LANGUAGE.md §6: an input takes the type of its default.
    #[test]
    fn an_input_takes_its_default_s_type() {
        let cases = [
            ("input n = 14 \"N\"\nlet x = n", "Number"),
            ("input s = symbol(\"ETH/USD\") \"S\"\nlet x = s", "Symbol"),
            (
                "input k = \"EMA\" from [\"SMA\", \"EMA\"] \"K\"\nlet x = k",
                "Text",
            ),
        ];
        for (code, expected) in cases {
            assert_eq!(type_of(code, "x"), expected, "{code}");
        }
    }

    // LANGUAGE.md §5: a `let` takes its value's type.
    #[test]
    fn a_let_takes_its_value_s_type() {
        let cases = [
            ("let x = 1", "x", "Number"),
            ("let x = close > open", "x", "Bool"),
            ("let x = \"a\" + \"b\"", "x", "Text"),
            ("let x = fade(up, 50%)", "x", "Color"),
            ("let x = 1h", "x", "Timeframe"),
            ("let x = 25% / 2", "x", "Fraction"),
            (
                "let x = bbands(close)",
                "x",
                "record(lower: Number, mid: Number, upper: Number)",
            ),
            (
                "let x = record(price: high, side: flat)",
                "x",
                "record(price: Number, side: Side)",
            ),
            (
                "let x = list(capacity: 2)\nx.push(up)",
                "x",
                "list of Color",
            ),
            (
                "let x = intrabars(1m)",
                "x",
                "list of record(close: Number, high: Number, low: \
              Number, open: Number, time: Number, volume: Number)",
            ),
            ("let x = position.side", "x", "Side"),
            ("let x = supertrend().side", "x", "Side"),
            ("let x = value_when(close > open, up)", "x", "Color"),
            (
                "let x = list(capacity: 2)\nlet y = x.at(0)",
                "x",
                "list of Number",
            ),
        ];
        for (code, name, expected) in cases {
            assert_eq!(type_of(code, name), expected, "{code}");
        }
    }

    // ADR 0005: a bare `na` is a number, unless something uses it as a colour.
    #[test]
    fn na_is_a_number_or_a_colour() {
        assert_eq!(type_of("let x = na", "x"), "Number", "a number");
        assert_eq!(
            type_of("let x = na\nplot(close, \"C\", color: x)", "x"),
            "Color",
            "used as a colour"
        );
        assert_eq!(
            type_of("let x = if close > open then up else na", "x"),
            "Color",
            "the other branch is a colour"
        );
        checks("state c = na\nc = up\nplot(close, \"C\", color: c)");
        checks("let x = close ?? 0\nlet y = up\nlet z = y ?? down\nlet t = x is na");
    }

    // LANGUAGE.md §5: a list's items take the type of what the script pushes or sets, even below
    // where they're read.
    #[test]
    fn list_items_take_the_type_pushed() {
        let code = "state blocks = list(capacity: 5)\n\
                    for b in blocks {\n    plot(b.bar, \"Bar\")\n}\n\
                    let first = blocks.at(0)\n\
                    blocks.push(record(bar: bar_index, top: high))\n\
                    let top = first.top";
        checks(code);
        assert_eq!(
            type_of(code, "top"),
            "Number",
            "a field read above the push"
        );
        fails(
            "state blocks = list(capacity: 5)\nfor b in blocks {\n    let t = b.nope\n}\n\
             blocks.push(record(bar: 1))",
            "nope",
            "this record has no field `nope`; its fields are `bar`",
        );
        checks(
            "let xs = list(capacity: 2)\nxs.set(0, 1)\nxs.remove(0)\nxs.clear()\nlet n = xs.size()",
        );
    }

    // LANGUAGE.md §5: a function's parameter has one type in every call, and one used with
    // arithmetic is a number.
    #[test]
    fn a_parameter_has_one_type() {
        checks("fn mid(a, b) = (a + b) / 2\nlet m = mid(high, low)\nlet n = mid(1, 2)");
        checks("fn pick(c, a, b) = if c then a else b\nlet t = pick(true, up, down)");
        // A function no call fixes leaves its parameter's type unknown, and reads its fields.
        checks("fn f(p) = p.price");
    }

    // LANGUAGE.md §5: a parameter added to text is text.
    #[test]
    fn a_parameter_added_to_text_is_text() {
        checks("fn tag(name: text) = name + \"!\"\nlet t = tag(\"a\")");
        checks("fn tag(name) = name + \"!\"\nlet t = tag(\"a\")");
    }

    // LANGUAGE.md §5: a parameter added to a fraction is a fraction, and a function that divides
    // one names the type.
    #[test]
    fn a_fraction_parameter() {
        checks("fn more(share) = share + 5%\nlet m = more(10%)");
        checks("fn half(x: fraction) = x / 2\nlet h = half(25%)");
        fails(
            "fn half(x) = x / 2\nlet h = half(25%)",
            "25%",
            "`half`'s `x` takes a number; this is a fraction; write it as the plain number \
             `0.25`",
        );
    }

    // LANGUAGE.md §5: a parameter's type is that of what the body does with it, its fields' too, so
    // using one field as two types is an error where the second use is.
    #[test]
    fn a_field_of_a_parameter_has_one_type() {
        checks("fn f(p) = p.x + p.x\nlet y = f(record(x: 1))");
        fails(
            "fn f(p) {\nlet a = p.x + 1\nlet b = not p.x\nreturn a\n}",
            "p.x",
            "`not` takes bools, such as `close > open`; this is a number",
        );
    }

    // LANGUAGE.md §5: a parameter whose fields are read takes a record with them, and the first
    // call fixes which.
    #[test]
    fn a_record_parameter() {
        checks("fn price_of(p) = p.price\nlet x = price_of(record(price: 1))");
        fails(
            "fn price_of(p) = p.price\nlet x = price_of(record(price: 1))\n\
             let y = price_of(record(cost: 1))",
            "record(cost: 1)",
            "`price_of`'s `p` takes a record with `price` (fixed as a record with `price` by the \
             call on line 4); this is a record with `cost`; write the parameter's type, or write \
             a second function",
        );
    }

    // LANGUAGE.md §5: a bare `na` can't fix a parameter's type, but it can go to one a call or
    // the body fixed, or that names its type.
    #[test]
    fn na_goes_to_a_parameter_with_a_type() {
        checks("fn same(a: number) = a\nlet x = same(na)");
        checks("fn same(a) = a\nlet x = same(1)\nlet y = same(na)");
        checks("fn more(a) = a + 1\nlet x = more(na)");
        checks("fn same(a) = a\nlet x = same((up))\nlet y = same((na))");
        assert_eq!(
            errors("fn same(a) = a\nlet x = same((na))").len(),
            1,
            "in brackets too"
        );
    }

    // LANGUAGE.md §5: a function without `return` gives no value, and one with gives its type.
    #[test]
    fn a_function_without_return_gives_no_value() {
        assert_eq!(
            type_of("fn f(a) {\n    return a + 1\n}\nlet x = f(1)", "x"),
            "Number",
            "its `return`"
        );
        fails(
            "fn f(a) {\n    let b = a\n}\nlet x = f(1)",
            "f(1)",
            "`f` gives no value; call it on its own line, without `let`",
        );
        checks("fn f(a) {\n    let b = a\n}\nf(1)");
    }

    // LANGUAGE.md §5, "fraction": a fraction times or divided by a constant stays a fraction, and
    // times a series is a plain number; fractions add to fractions.
    #[test]
    fn a_fraction_times_a_constant_stays_a_fraction() {
        let cases = [
            ("let x = 25% / 2", "Fraction"),
            ("let x = 2 * 25%", "Fraction"),
            ("let x = -25%", "Fraction"),
            ("let x = 25% + 5%", "Fraction"),
            ("input n = 2 \"N\"\nlet x = 25% * n", "Fraction"),
            ("input n = 2 \"N\"\nlet x = 25% * (n + 1)", "Fraction"),
            ("let x = atr(14) * 50%", "Number"),
            ("input src = close \"Source\"\nlet x = src * 50%", "Number"),
            ("let two = 2\nlet x = 25% * two", "Number"),
            ("fn f(n) = 25% * n\nlet x = f(2)", "Number"),
            ("let x = 25% > 0.1", "Bool"),
        ];
        for (code, expected) in cases {
            assert_eq!(type_of(code, "x"), expected, "{code}");
        }
    }

    // LANGUAGE.md §7: `+` joins text to text, and `{…}` prints numbers, text, bools and
    // timeframes.
    #[test]
    fn plus_joins_text_only_to_text() {
        checks("let r = 1\nlet t = \"RSI \" + \"{r:2} {true} {1h} {r > 0}\"");
        fails(
            "let t = 1 + \"a\"",
            "1",
            "`+` joins text only to text; to put a value in text, write it in braces, as in \
             `\"RSI {r}\"`",
        );
    }

    // BUILTINS.md §1: in-order parameters take values in order, and the rest by name.
    #[test]
    fn arguments_in_order_and_by_name() {
        checks("let b = bbands(close, length: 20, mult: 2)");
        checks("let r = round(1.005, digits: 2)\nlet s = round(1.005, 2)");
        checks("let c = change(close, 2)\nlet v = value_when(close > open, close, 1)");
        checks("let m = mfi(20)\nexit(long, 50%)\npaint_background(up, 20%)");
        checks("let m = min(1, 2, 3, 4)");
        checks("let c = cci()\nlet s = stoch(k: 3)");
        checks("when close > open {\n    enter(long, size: 25%, stop: atr(14) * 2, take: 3R)\n}");
        checks("strategy \"s\", capital: 10_000, fees: 0.05%, slippage: 0.02%, pyramiding: 2");
        fails(
            "strategy \"s\", fee: 0.1%",
            "fee",
            "`strategy` has no `fee:`; did you mean `fees:`?",
        );
        fails(
            "let m = min(1, 2, \"a\")",
            "\"a\"",
            "`min`'s `b` takes a number; this is text",
        );
        fails(
            "let b = bbands(close, mult: \"a\")",
            "\"a\"",
            "`bbands`'s `mult:` takes a number; this is text",
        );
        fails(
            "let r = record(a: 1, a: 2)",
            "a",
            "`a:` is given twice; remove one",
        );
        checks("indicator \"x\" in pane\nwhen close > open {\n    label(\"Up\", at: 1)\n}");
        checks("indicator \"x\" on chart\nwhen close > open {\n    label(\"Up\")\n}");
        // Two values passed in order for parameters passed by name give an error each.
        assert_eq!(
            errors("let b = bbands(close, 20, 2)").len(),
            2,
            "`length:` and `mult:`"
        );
    }

    // ADR 0004: where a place expects a constant's type, the constant wins over the script's
    // own name; elsewhere the script's name does.
    #[test]
    fn constants_by_expected_type() {
        checks("let line = hl2\nplot(line, \"Line\", kind: line)");
        checks("let up = close > open\nplot(close, \"C\", color: up)\nlet n = if up then 1 else 0");
        checks(
            "let long = close > open\nstate side = flat\nlet x = side == long\nlet y = long == side",
        );
        checks(
            "let up = close > open\nlet t = if close > open then up else down\nplot(close, \"C\", color: t)",
        );
        checks("let up = 1\nlet t = if close > open then up else 2");
        checks("let up = close > open\nstate tint = down\ntint = up");
        let (_, tree, _, types) = checked("let up = close > open\nplot(close, \"C\", color: up)");
        let mut stack = vec![tree.root()];
        let mut constants = 0_usize;
        while let Some(node) = stack.pop() {
            stack.extend(node.children());
            constants += usize::from(types.constant(node.id()).is_some());
        }
        assert_eq!(constants, 1, "the `up` in `color: up`");
    }

    // LANGUAGE.md §5: the types of the bar, the strategy and the built-ins' results.
    #[test]
    fn built_in_values() {
        checks(
            "let a = open + high + low + close + volume + hl2 + hlc3 + ohlc4 + time + bar_index\n\
             let b = is_closed and new_bar(1d)\nlet c = heikin_ashi().close + macd(close).hist\n\
             let d = ichimoku().span_a + adx().plus + stoch().k + donchian().mid\n\
             let e = keltner(close).upper + supertrend().line + vwap() + mfi()",
        );
        checks("strategy \"s\"\nlet p = position.pnl + equity");
        fails(
            "let x = is_closed + 1",
            "is_closed",
            "`+` takes numbers; this is a bool",
        );
    }

    // Each type has its own name in LANGUAGE.md §5.
    #[test]
    fn value_types_have_names() {
        assert_eq!(format!("{:?}", ValueType::Risk), "Risk", "a risk multiple");
    }

    /// The type of the first expression in `code` whose text is `text`.
    fn type_of_expression(code: &str, text: &str) -> String {
        let (_, tree, _, types) = checked(code);
        let mut stack = vec![tree.root()];
        while let Some(node) = stack.pop() {
            stack.extend(node.children());
            if node.text().trim() == text
                && let Some(ty) = types.of_expression(node.id())
            {
                return describe(&types, ty);
            }
        }
        panic!("no typed `{text}` in {code}");
    }

    // LANGUAGE.md §5: every expression has a type, the names inside too.
    #[test]
    fn every_expression_has_a_type() {
        let code = "let x = close + 1\nlet t = x > open";
        assert_eq!(type_of_expression(code, "close"), "Number", "a name");
        assert_eq!(type_of_expression(code, "close + 1"), "Number", "a sum");
        assert_eq!(type_of_expression(code, "x > open"), "Bool", "a comparison");
    }

    // LANGUAGE.md §5 and §7: each operator checks its operands.
    #[test]
    fn each_operator_checks_its_operands() {
        let cases = [
            (
                "let x = true or 1",
                "1",
                "`or` takes bools, such as `close > open`; this is a number",
            ),
            (
                "let x = close <= \"a\"",
                "\"a\"",
                "`<=` compares numbers and fractions; this is text",
            ),
            (
                "let x = close >= \"a\"",
                "\"a\"",
                "`>=` compares numbers and fractions; this is text",
            ),
            (
                "let x = close - \"a\"",
                "\"a\"",
                "`-` takes numbers; this is text",
            ),
            (
                "let x = 1 != \"a\"",
                "1 != \"a\"",
                "`!=` compares two values of the same type; the sides are a number and text",
            ),
        ];
        for (code, text, message) in cases {
            fails(code, text, message);
        }
    }

    // An operand with an error of its own gives an unknown value, which takes nothing more.
    #[test]
    fn an_unknown_operand_gives_no_second_error() {
        fails(
            "let x = nope + 1\nx = \"a\"",
            "nope",
            "`nope` isn't declared; declare it above this line, as in `let nope = …`",
        );
    }

    // LANGUAGE.md §5: arithmetic on constants is a constant, so a fraction times it stays one, and
    // arithmetic with anything else isn't.
    #[test]
    fn constants_through_arithmetic() {
        assert_eq!(
            type_of(
                "input n = 2 \"N\"\nlet two = 2\nlet x = 25% * (n * two)",
                "x"
            ),
            "Number",
            "`two` isn't a constant"
        );
        assert_eq!(
            type_of("input n = -2 \"N\"\nlet x = 25% * n", "x"),
            "Fraction",
            "a negative number is written out"
        );
        fails(
            "input s = -close \"S\"",
            "-close",
            "an input's default is written out, such as `14`, `25%`, `\"EMA\"`, `up` or \
             `close`; work out other values in a `let` below the input",
        );
    }

    // LANGUAGE.md §5: every type can be written after a parameter, and Pine's names get the one
    // they stand for.
    #[test]
    fn parameter_types() {
        checks(
            "fn f(a: number, b: bool, c: text, d: color, e: dash, g: kind, h: shape, i: place,\n\
             j: side, k: timeframe, l: fraction, n: symbol) = 1",
        );
        let pine = [("int", "number"), ("boolean", "bool"), ("colour", "color")];
        for (written, meant) in pine {
            fails(
                &format!("fn f(a: {written}) = a"),
                written,
                &format!("`{written}` isn't a type; write `{meant}`"),
            );
        }
    }

    // LANGUAGE.md §7: a list's methods, and Pine's names for them.
    #[test]
    fn list_methods() {
        checks("fn count(xs) = xs.size()\nlet n = count(list(capacity: 2))");
        checks("fn size_of(p) = p.size\nlet s = size_of(position)");
        let pine = [("length", "size"), ("unshift", "push")];
        for (written, meant) in pine {
            fails(
                &format!("let xs = list(capacity: 2)\nlet n = xs.{written}()"),
                written,
                &format!("a list has no `{written}`; did you mean `{meant}`?"),
            );
        }
        fails(
            "let x = close.size",
            "size",
            "this is a number, which has no fields",
        );
    }

    // GRAMMAR.md §5 and ADR 0017: a list can't change inside a `for` over it, at any depth.
    #[test]
    fn a_list_cannot_change_inside_a_for_over_it() {
        let lists =
            "state xs = list(capacity: 5)\nxs.push(1)\nlet ys = list(capacity: 5)\nys.push(1)\n";
        for change in [
            "xs.push(2)",
            "xs.set(0, 2)",
            "xs.remove(0)",
            "xs.clear()",
            "(xs).clear()",
        ] {
            for around in [
                "for x in xs { CHANGE }",
                "for x in (xs) { CHANGE }",
                "for x in xs { if x > 1 { for i in 0..3 { CHANGE } } }",
                "for x in xs { for y in ys { CHANGE } }",
                "for x in xs { for y in xs { }\nCHANGE }",
            ] {
                fails(
                    &format!("{lists}{}", around.replace("CHANGE", change)),
                    "xs",
                    "`xs` can't change inside a `for` over its own items; loop over its places with `at` \
                     instead",
                );
            }
        }
        for code in [
            "for x in xs { ys.push(x) }\nxs.clear()",
            "for x in xs { let a = xs.at(0) + xs.size() }",
            "for i in 0..xs.size() { xs.remove(0) }",
            // A `for` over an `if` expression copies the list first (ADR 0023).
            "for x in if close > 1 then xs else ys { xs.clear() }",
        ] {
            checks(&format!("{lists}{code}"));
        }
    }

    // GRAMMAR.md §5 and ADR 0017: only a list declared with `let` or `state` changes. A function can't change one
    // it's passed, and one without a name is gone after the statement.
    #[test]
    fn only_a_declared_list_changes() {
        let parameter = "`xs` is a parameter, and a function can't change a list it's passed; change a copy, \
                         as in `let copy = xs`";
        for change in ["xs.push(1)", "xs.set(0, 1)", "(xs).remove(0)", "xs.clear()"] {
            for body in [
                change.to_owned(),
                format!("for x in xs {{ {change} }}"),
                format!("let n = xs.size()\n{change}"),
            ] {
                let code =
                    format!("fn f(xs) {{\n{body}\nreturn 0\n}}\nlet a = f(list(capacity: 2))");
                fails(&code, "xs", parameter);
            }
        }
        for (call, method) in [
            ("list(capacity: 2).push(1)", "push"),
            ("pick(xs).clear()", "clear"),
            ("(if close > 1 then xs else xs).remove(0)", "remove"),
        ] {
            fails(
                &format!("fn pick(a) = a\nlet xs = list(capacity: 2)\nxs.set(0, 1)\n{call}"),
                method,
                &format!(
                    "`{method}` only changes a list declared with `let` or `state`, by its name; a `let` of \
                     this one is a new list, so changing it changes no other"
                ),
            );
        }
        checks(
            "fn f(xs) {\nlet copy = xs\ncopy.push(1)\nstate own = list(capacity: 2)\nown.push(xs.at(0))\n\
             return copy.size()\n}\nlet a = f(list(capacity: 2))",
        );
    }

    // LANGUAGE.md §5 and §7: a rule about a value's type holds as well when an assignment or a call further down
    // says what the type is. Issues #162 and #169.
    #[test]
    fn a_rule_holds_for_a_type_that_is_known_later() {
        let prints = |found: &str| {
            format!("`{{…}}` in text prints a number, text, a bool or a timeframe; this is {found}")
        };
        fails(
            "let x = na\nlet t = \"{x}\"\nx = up",
            "x",
            &prints("a colour"),
        );
        fails(
            "fn f(a) = \"{a}\"\nlet t = f(record(x: 1))",
            "a",
            &prints("a record with `x`"),
        );
        fails(
            "fn f(a) = \"{a}\"\nlet t = f(list(capacity: 2))",
            "a",
            &prints("a list"),
        );
        // `{x:2}` makes it a number, so what comes later is wrong.
        fails(
            "let x = na\nlet t = \"{x:2}\"\nx = up",
            "up",
            "`x` holds a number, so it can't hold a colour",
        );
        for (operator, made, message) in [
            (
                "==",
                "record(x: 1)",
                "`==` doesn't compare records; compare their fields, as in `a.price == b.price`",
            ),
            ("!=", "list(capacity: 2)", "`!=` doesn't compare lists"),
        ] {
            fails(
                &format!("fn f(a, b) = a {operator} b\nlet s = f({made}, {made})"),
                "a",
                message,
            );
        }
        for code in [
            "let x = na\nlet t = \"{x}\"\nx = 2",
            "let x = na\nlet t = \"{x}\"",
            "fn f(a) = \"{a}\"\nlet t = f(true)\nlet u = f(false)",
            "fn f(a, b) = a == b\nlet s = f(up, down)",
        ] {
            checks(code);
        }
    }

    // The same for the items of a list, which get their type from a `push` anywhere in the script, and for a
    // parameter that only a call makes a list.
    #[test]
    fn a_rule_holds_for_a_list_that_is_known_later() {
        let items = "let xs = list(capacity: 2)\n";
        fails(
            &format!("{items}let t = \"{{xs.at(0)}}\"\nxs.push(up)"),
            "xs.at(0)",
            "`{…}` in text prints a number, text, a bool or a timeframe; this is a colour",
        );
        fails(
            &format!("{items}let s = xs.at(0) != xs.at(1)\nxs.push(record(x: 1))"),
            "xs.at(0)",
            "`!=` doesn't compare records; compare their fields, as in `a.price != b.price`",
        );
        fails(
            "fn f(xs) = xs.size\nlet n = f(list(capacity: 2))",
            "size",
            "`size` is a list method; call it with brackets, as in `xs.size()`",
        );
        fails(
            "fn f(xs) = xs.length\nlet n = f(list(capacity: 2))",
            "length",
            "a list has no `length`; did you mean `size`?",
        );
    }

    // ADR 0017: a list can't be assigned after its declaration, also when only a call says that it's one.
    #[test]
    fn a_name_that_turns_out_to_be_a_list_is_not_assigned() {
        let function = "fn f(a, c) {\n    let b = a\n    b = c\n    return b\n}\n";
        fails(
            &format!("{function}let n = f(list(capacity: 2), list(capacity: 9)).size()"),
            "b",
            "`b` is a list, so it can't be assigned after its declaration; change it with `push`, `set`, \
             `remove` or `clear`",
        );
        checks(&format!("{function}let n = f(1, 2)"));
    }

    // LANGUAGE.md §5: a list can't hold lists, also when nothing is pushed to it. One mistake gives one error.
    #[test]
    fn a_list_whose_items_turn_out_to_be_lists() {
        for (code, place) in [
            (
                "let xs = list(capacity: 2)\nlet y = xs.at(0)\ny.push(1)",
                "list(capacity: 2)",
            ),
            (
                "let xs = list(capacity: 2)\nfor y in xs.at(0) { }",
                "list(capacity: 2)",
            ),
            (
                "let n = list(capacity: 2).at(0).size()",
                "list(capacity: 2)",
            ),
            (
                "let c = close > 1\nlet xs = list(capacity: 2)\nlet ys = if c then xs else list(capacity: 3)\n\
                 let n = ys.at(0).size()",
                "list(capacity: 2)",
            ),
            (
                "fn f(v) {\n    let xs = list(capacity: 2)\n    xs.push(v)\n    return xs.at(0)\n}\n\
                 let n = f(list(capacity: 3)).size()",
                "v",
            ),
        ] {
            fails(code, place, "a list can't hold lists");
        }
        checks("let xs = list(capacity: 2)\nlet y = xs.at(0)\nlet n = xs.size()");
    }

    // LANGUAGE.md §5: one mistake gives one error, whatever the order of the lines. A wrong item doesn't say what the
    // list holds, so a right one after it gets none.
    #[test]
    fn a_wrong_item_gives_one_error() {
        let lists = "let xs = list(capacity: 2)\nlet ys = list(capacity: 2)\n";
        let no_lists = "a list can't hold lists";
        fails(
            &format!("{lists}xs.push(ys)\nlet n = xs.at(0).size()"),
            "ys",
            no_lists,
        );
        fails(&format!("{lists}xs.push(ys)\nxs.push(1)"), "ys", no_lists);
        fails(&format!("{lists}xs.push(1)\nxs.push(ys)"), "ys", no_lists);
        fails(
            "let xs = list(capacity: 2)\nlet n = xs.at(0).size()\nxs.push(1)",
            "1",
            "this list holds a list; this is a number",
        );
        let dash = "a dash is a setting, which has no history; pass `push` a number, bool, text, colour or side";
        for code in [
            "xs.push(dashed)\nxs.push(1)\nlet n = xs.at(0) + 1",
            "xs.push(1)\nxs.push(dashed)\nlet n = xs.at(0) + 1",
            "let n = xs.at(0) + 1\nxs.push(dashed)",
        ] {
            fails(&format!("{lists}{code}"), "dashed", dash);
        }
        fails(
            &format!("{lists}xs.push(1)\nxs.push(\"a\")"),
            "\"a\"",
            "this list holds numbers; this is text",
        );
    }

    // ADR 0005: a list's items aren't settings, also when only the use of an item says that they are.
    #[test]
    fn a_list_whose_items_turn_out_to_be_settings() {
        let list = "let xs = list(capacity: 2)\n";
        for (code, found) in [
            ("plot(close, \"C\", dash: xs.at(0))", "a dash"),
            ("plot(close, \"C\", kind: xs.at(0))", "a plot kind"),
            ("let s = xs.at(0) == 5%", "a fraction"),
            ("let s = if close > 1 then xs.at(0) else dashed", "a dash"),
        ] {
            fails(
                &format!("{list}{code}"),
                "list(capacity: 2)",
                &format!("a list can't hold {found}, which is a setting without history"),
            );
        }
        fails(
            &format!(
                "{list}let s = if close > 1 then xs.at(0) else record(a: 1, look: record(style: dashed))"
            ),
            "list(capacity: 2)",
            "a list can't hold a record whose `look.style` is a dash, which is a setting without history",
        );
        // Reading a field says that the items are records that have it.
        fails(
            &format!("{list}plot(close, \"C\", dash: xs.at(0).style)"),
            "list(capacity: 2)",
            "a list can't hold a record whose `style` is a dash, which is a setting without history",
        );
        fails(
            &format!(
                "{list}plot(close, \"C\", dash: xs.at(0).look.style, color: xs.at(0).look.tint)"
            ),
            "list(capacity: 2)",
            "a list can't hold a record whose `look.style` is a dash, which is a setting without history",
        );
        fails(
            &format!("{list}let n = xs.at(0).items.size()"),
            "list(capacity: 2)",
            "a record's field can't hold a list",
        );
        checks(&format!("{list}let n = xs.at(0).price + 1"));
        // The error is at the `push` if there's one, before the use or after it.
        for code in [
            "xs.push(dashed)\nplot(close, \"C\", dash: xs.at(0))",
            "plot(close, \"C\", dash: xs.at(0))\nxs.push(dashed)",
        ] {
            fails(
                &format!("{list}{code}"),
                "dashed",
                "a dash is a setting, which has no history; pass `push` a number, bool, text, colour or side",
            );
        }
        // A use of an item above the `push` changes nothing.
        fails(
            "fn f(v, c) {\n    let xs = list(capacity: 2)\n    let p = if c then xs.at(0) else record(a: v)\n    \
             xs.push(record(a: v))\n    return 0\n}\nlet n = f(dashed, true)",
            "record(a: v)",
            "this record's `a` is a dash, a setting with no history; pass `push` a record without it",
        );
        // A record whose field is known only from a call.
        fails(
            "fn f(v) {\n    let xs = list(capacity: 2)\n    xs.push(record(a: v))\n    return 0\n}\nlet n = f(dashed)",
            "record(a: v)",
            "this record's `a` is a dash, a setting with no history; pass `push` a record without it",
        );
    }

    // ADR 0005: an item that's pushed again says no more about the list, so the one error is at the list.
    #[test]
    fn a_list_of_settings_that_gets_its_own_item() {
        let push = "xs.push(xs.at(0))";
        let read = "plot(close, \"C\", dash: xs.at(0).style)";
        for code in [
            format!("{push}\n{read}"),
            format!("{read}\n{push}\nxs.push(xs.at(1))"),
        ] {
            fails(
                &format!("let xs = list(capacity: 2)\n{code}"),
                "list(capacity: 2)",
                "a list can't hold a record whose `style` is a dash, which is a setting without history",
            );
        }
    }

    // LANGUAGE.md §7: a comparison with a record gives one error, also when the other side is known later.
    #[test]
    fn a_comparison_of_records_gives_one_error() {
        let message =
            "`==` doesn't compare records; compare their fields, as in `a.price == b.price`";
        fails(
            "fn f(a) = a == record(x: 1)\nlet s = f(record(x: 1))",
            "record(x: 1)",
            message,
        );
        fails(
            "fn f(a) = record(x: 1) == a\nlet s = f(record(x: 1))",
            "record(x: 1)",
            message,
        );
        // `na` can't have fields, so the sides differ, and that's the one error.
        let sides = "fn f(a) {\n    let none = na\n    let p = a.price\n    return a == none\n}\n\
                     let s = f(record(price: 1))";
        assert_eq!(errors(sides).len(), 1, "{:?}", errors(sides));
    }

    // LANGUAGE.md §5: each line order gives the same errors.
    #[test]
    fn two_mistakes_give_two_errors_in_any_order() {
        let list = "let xs = list(capacity: 2)\nlet y = xs.at(0)\n";
        for lines in ["let t = \"{y}\"\ny.push(1)", "y.push(1)\nlet t = \"{y}\""] {
            let code = format!("{list}{lines}");
            let mut found: Vec<String> = errors(&code)
                .into_iter()
                .map(|(_, message)| message)
                .collect();
            found.sort();
            assert_eq!(
                found,
                [
                    "`{…}` in text prints a number, text, a bool or a timeframe; this is a list of numbers",
                    "a list can't hold lists",
                ],
                "{code}"
            );
        }
    }

    // BUILTINS.md §13 and §14: a parameter that takes any of several types doesn't pick one for a value whose type a
    // line further down gives.
    #[test]
    fn a_choice_of_types_waits_for_the_type() {
        let list = "state xs = list(capacity: 2)\nshow(\"Row\", \"Col\", xs.at(0))\n";
        for item in ["\"a\"", "1", "true"] {
            checks(&format!("{list}xs.push({item})"));
        }
        fails(
            &format!("{list}xs.push(up)"),
            "xs.at(0)",
            "`show`'s `value` takes a number, text or a bool; this is a colour",
        );
        fails(
            "let x = na\nshow(\"Row\", \"Col\", x)\nx = up",
            "x",
            "`show`'s `value` takes a number, text or a bool; this is a colour",
        );
        checks("let x = na\nshow(\"Row\", \"Col\", x)\nx = 2");
        checks("show(\"Row\", \"Col\", na)");
    }

    // LANGUAGE.md §7: a list that only a call says is one has no other methods either, and a record's field can't be
    // called.
    #[test]
    fn a_method_that_a_late_list_does_not_have() {
        fails(
            "fn f(xs) = xs.get(0)\nlet n = f(list(capacity: 2))",
            "get",
            "a list has no `get`; did you mean `at`?",
        );
        fails(
            "fn f(p) = p.price(0)\nlet n = f(record(price: 1))",
            "p.price(0)",
            "this is a number, so it can't be called",
        );
        // No type makes such a call right, so it's an error too if nothing ever says what the field is.
        for (code, call, found) in [
            ("let r = record(x: na)\nlet n = r.x(1)", "r.x(1)", "`na`"),
            (
                "let xs = list(capacity: 2)\nlet n = xs.at(0).first(0)",
                "xs.at(0).first(0)",
                "a value",
            ),
            ("fn f(p) = p.price(0)", "p.price(0)", "a value"),
        ] {
            fails(
                code,
                call,
                &format!("this is {found}, so it can't be called"),
            );
        }
    }

    // LANGUAGE.md §5: a value of which the script only reads a field is a record, and gets the errors of one.
    #[test]
    fn a_record_known_only_by_its_field_reads() {
        let prints = "`{…}` in text prints a number, text, a bool or a timeframe; this is a record with `up`";
        let equal =
            "`==` doesn't compare records; compare their fields, as in `a.price == b.price`";
        let not_equal =
            "`!=` doesn't compare records; compare their fields, as in `a.price != b.price`";
        for (code, text, message) in [
            (
                "plot(r, \"R\")",
                "r",
                "`plot`'s `value` takes a number or a fraction; this is a record with `up`",
            ),
            (
                "show(\"a\", \"R\", r)",
                "r",
                "`show`'s `value` takes a number, text or a bool; this is a record with `up`",
            ),
            ("let t = \"it is {r}\"", "r", prints),
            ("let e = r == r", "r", equal),
            ("let e = r != r", "r", not_equal),
            ("let e = xs.at(1) == r", "xs.at(1)", equal),
            ("for x in xs {\n    let t = \"{x}\"\n}", "x", prints),
            ("fn f(v) = \"{v}\"\nlet t = f(r)", "v", prints),
            ("let q = record(a: r)\nlet t = \"{q.a}\"", "q.a", prints),
            (
                "when y > 0 {\n    enter(long, size: r)\n}",
                "r",
                "`enter`'s `size:` takes a number or a fraction; this is a record with `up`",
            ),
            (
                "when y > 0 {\n    enter(long, size: 1, stop: r)\n}",
                "r",
                "`enter`'s `stop:` takes a number or a fraction; this is a record with `up`",
            ),
            (
                "when y > 0 {\n    enter(long, size: 1, stop: 1, take: r)\n}",
                "r",
                "`enter`'s `take:` takes a number, a fraction or a multiple of the stop; this is a record with `up`",
            ),
            (
                "when y > 0 {\n    enter(long, size: 1, stop: 1, trail: r)\n}",
                "r",
                "`enter`'s `trail:` takes a number, a fraction or a multiple of the stop; this is a record with `up`",
            ),
        ] {
            for record in ["xs.at(0)", "record(up: close > 1)"] {
                let before = "strategy \"s\"\nlet xs = list(capacity: 2)";
                let same = "let same = if close > 1 then r else xs.at(0)";
                let read = "let y = if r.up then 1 else 2";
                let source = format!("{before}\nlet r = {record}\n{same}\n{read}\n{code}");
                fails(&source, text, message);
            }
        }
        // A function that's never called has the error too, because no call can make it right.
        fails("fn f(p) = if p.up then \"{p}\" else \"\"", "p", prints);
        // A parameter that names its type says what the value is, so reading its field is the mistake.
        fails(
            "let xs = list(capacity: 2)\nlet r = xs.at(0)\nlet y = r.up\nfn f(v: number) = v\nlet z = f(r)",
            "up",
            "this is a number, which has no fields",
        );
    }

    // LANGUAGE.md §5: without a read of a field it's a number, and with a `push` it's what that gives.
    #[test]
    fn an_unpushed_item_is_what_its_uses_say() {
        for code in [
            "plot(r, \"R\")\nlet t = \"{r}\"\nlet e = r == xs.at(1)",
            "let y = r.price\nplot(y, \"Y\")\nlet t = \"{r.price}\"\nlet e = y != r.price",
            "let y = r.price\nplot(y, \"Y\")\nxs.push(record(price: 1))",
            "fn f(v) = \"{v}\"\nlet t = f(r)",
        ] {
            checks(&format!(
                "let xs = list(capacity: 2)\nlet r = xs.at(0)\n{code}"
            ));
        }
        assert_eq!(
            type_of("let xs = list(capacity: 2)\nlet r = xs.at(0)", "r"),
            "Number"
        );
        assert_eq!(
            type_of(
                "let xs = list(capacity: 2)\nlet r = xs.at(0)\nlet y = r.price",
                "r"
            ),
            "record(price: Number)"
        );
    }

    // GRAMMAR.md §7: the errors found last are in source order too, and count for the most that are kept.
    #[test]
    fn errors_on_such_a_record_are_in_order_and_counted() {
        let before = "let xs = list(capacity: 2)\nlet r = xs.at(0)\nlet y = r.up";
        let found = errors(&format!(
            "{before}\nlet a = \"{{r}}\"\nlet b = close + \"b\"\nlet c = r == r"
        ));
        let texts: Vec<&str> = found.iter().map(|(text, _)| text.as_str()).collect();
        assert_eq!(texts, ["r", "close", "r"]);
        let lines = (0..101)
            .map(|n| format!("\nlet t{n} = \"{{r}}\""))
            .collect::<Vec<String>>()
            .concat();
        let (_, _, _, types) = checked(&format!("{before}{lines}"));
        assert_eq!((types.errors().len(), types.more_errors()), (100, 1));
    }

    // LANGUAGE.md §5: the field that holds a list by mistake is still a field.
    #[test]
    fn a_list_in_a_record_gives_one_error() {
        fails(
            "let xs = list(capacity: 2)\nlet r = record(items: xs)\nlet n = r.items.size()",
            "xs",
            "a record's field can't hold a list",
        );
    }

    // ADR 0017: assigning a list to a name that a later line makes one is the same mistake.
    #[test]
    fn a_list_assigned_to_an_open_name() {
        fails(
            "fn f(a) {\n    let b = a\n    b = list(capacity: 2)\n    return 0\n}\nlet n = f(list(capacity: 2))",
            "b",
            "`b` is a list, so it can't be assigned after its declaration; change it with `push`, `set`, \
             `remove` or `clear`",
        );
    }

    // LANGUAGE.md §7: the values passed to something that can't be called are checked too.
    #[test]
    fn values_passed_to_what_cannot_be_called() {
        let calls = errors("let x = close(1 + \"a\")");
        assert_eq!(calls.len(), 2, "the call and the value: {calls:?}");
        let library = errors("use \"levels\" 1.x as lv\nlet x = lv.mid(1 + \"a\")");
        assert_eq!(library.len(), 1, "the value: {library:?}");
    }

    // LANGUAGE.md §6: inputs in a group have their types too.
    #[test]
    fn inputs_in_a_group() {
        fails(
            "group \"G\" {\n    input n = 1 \"N\"\n}\nlet x = n + \"a\"",
            "n",
            "`+` joins text only to text; to put a value in text, write it in braces, as in \
             `\"RSI {r}\"`",
        );
    }

    // ADR 0015: a statement with a syntax error is skipped, so it gives no type error.
    #[test]
    fn broken_statements_are_skipped() {
        let source = script("let x = 1 + \"a\" 2\nlet y = 1 + \"b\"");
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors().len(), 1, "one syntax error");
        let types = check_types(&tree, &resolve_names(&tree));
        let texts: Vec<&str> = types
            .errors()
            .iter()
            .map(|error| error.span.text(&source))
            .collect();
        assert_eq!(texts, ["1"], "only the statement that parses");
    }

    // LANGUAGE.md §5: a `return` of a parameter gives the parameter's type, which a call fixes.
    #[test]
    fn a_function_returning_its_parameter() {
        checks("fn same(a) {\n    return a\n}\nlet x = same(1)");
        assert_eq!(
            type_of("fn same(a) {\n    return a\n}\nlet x = same(up)", "x"),
            "Color",
            "what the call passed"
        );
    }

    // LANGUAGE.md §6: a name that can't be assigned gets the error for names, and none for its
    // type.
    #[test]
    fn assigning_what_cannot_be_assigned() {
        assert_eq!(
            errors("input n = 1 \"N\"\nn = \"a\"").len(),
            1,
            "only that `n` is an input"
        );
    }

    // ADR 0014: a record that would hold itself has more than 64 fields.
    #[test]
    fn a_record_that_would_hold_itself() {
        fails(
            "state xs = list(capacity: 1)\nlet r = if close > open then xs.at(0) else \
             record(a: xs.at(0))",
            "record(a: xs.at(0))",
            "a record has at most 64 fields, counting those of the records inside it",
        );
    }

    // LANGUAGE.md §5: what nothing in the script says the type of is a number, or a record of the fields read from it.
    #[test]
    fn a_type_that_nothing_says() {
        let list = "let xs = list(capacity: 2)\n";
        for (code, name, expected) in [
            ("let x = xs.at(0)", "x", "Number"),
            ("let x = xs.at(0).a", "x", "Number"),
            (
                "let x = xs.at(0)\nlet y = x.b + 1\nif x.a { }",
                "x",
                "record(a: Bool, b: Number)",
            ),
            (
                "let x = xs.at(0)\nlet y = x.a.b.c",
                "x",
                "record(a: record(b: record(c: Number)))",
            ),
            (
                "let x = value_when(close > open, xs.at(0))\nlet y = x.a",
                "x",
                "record(a: Number)",
            ),
            ("let x = na\nfor item in xs { x = item.a }", "x", "Number"),
            (
                "fn price(p) = p.price\nlet x = xs.at(0)\nlet y = price(x)",
                "x",
                "record(price: Number)",
            ),
            (
                "fn item() {\n    let own = list(capacity: 2)\n    return own.at(0)\n}\nlet x = item()\nlet y = x.a",
                "x",
                "record(a: Number)",
            ),
            // A `push` anywhere says it.
            (
                "let x = xs.at(0)\nlet y = x.a\nxs.push(record(a: up, b: 1))",
                "x",
                "record(a: Color, b: Number)",
            ),
        ] {
            assert_eq!(type_of(&format!("{list}{code}"), name), expected, "{code}");
        }
        let never_called = "fn first(p) = p.a";
        assert_eq!(type_of_expression(never_called, "p"), "record(a: Number)");
        assert_eq!(type_of_expression("fn same(p) = p", "p"), "Number");
    }

    // LANGUAGE.md §5, "Types": a call that gives a list has its type, also when only a method reads it.
    #[test]
    fn a_call_that_gives_a_list_has_its_type() {
        let made = "let x = list(capacity: 2).at(0)\nlet y = x.a";
        let arguments = "(capacity: 2)";
        assert_eq!(
            type_of_expression(made, arguments),
            "list of record(a: Number)"
        );
        let given =
            "fn same(l) = l\nlet xs = list(capacity: 2)\nxs.push(up)\nlet n = same(xs).size()";
        assert_eq!(type_of_expression(given, "(xs)"), "list of Color");
    }

    // ADR 0014: such a record has at most 64 fields too, and can't hold itself. The first read of it says so.
    #[test]
    fn a_record_that_only_reads_describe_is_too_large() {
        let message = "a record has at most 64 fields, counting those of the records inside it";
        let reads = |record: &str, count: usize| -> String {
            let line = |n: usize| format!("let {record}{n} = {record}.f{n}\n");
            (0..count).map(line).collect::<Vec<String>>().concat()
        };
        let list = "let xs = list(capacity: 2)\nlet r = xs.at(0)\n";
        checks(&format!("{list}{}", reads("r", 64)));
        fails(&format!("{list}{}", reads("r", 65)), "f64", message);
        let inside = format!("{list}let s = r.inner\n");
        checks(&format!("{inside}{}", reads("s", 63)));
        fails(&format!("{inside}{}", reads("s", 64)), "inner", message);
        fails(
            &format!("{list}let s = if close > open then r else r.a.b"),
            "a",
            message,
        );
        // No call can pass such a value.
        fails(
            "fn pick(p) = if close > open then p else p.inner",
            "inner",
            message,
        );
        // Each error of a script comes once, whatever else is wrong with its lists.
        assert_eq!(
            errors(&format!(
                "{list}{}{}",
                reads("r", 70),
                "let s = r.f1.g\nlet t = r.f1.h"
            ))
            .len(),
            1,
            "one mistake"
        );
    }

    // LANGUAGE.md §5: a function that returns a value returns one on every path: each branch of
    // an `if` with an `else`, or a `return` after them.
    #[test]
    fn a_function_returns_on_every_path() {
        checks(
            "fn sign(a) {\n    if a > 0 {\n        return 1\n    } else if a < 0 {\n        \
             return -1\n    } else {\n        return 0\n    }\n}\nlet s = sign(close)",
        );
        checks(
            "fn f(a) {\n    for i in 0..3 {\n        let b = i\n    }\n    return a\n}\nlet x = f(1)",
        );
        let message = "`f` doesn't return a value on every path; end its body with a `return`";
        fails(
            "fn f(a) {\n    if a > 0 {\n        return 1\n    } else {\n        let b = a\n    }\n}",
            "f",
            message,
        );
        fails(
            "fn f(a) {\n    for i in 0..3 {\n        return i\n    }\n}",
            "f",
            message,
        );
        fails(
            "fn f(a) {\n    if a > 0 {\n        if a > 1 {\n            return 1\n        }\n    } \
             else {\n        return 0\n    }\n}",
            "f",
            message,
        );
    }

    // ADR 0005: `na` is a number or a colour, so a field read from it or a list method called on
    // it is an error, even when the read comes before `na` is pushed.
    #[test]
    fn na_has_no_fields_or_methods() {
        fails(
            "let xs = list(capacity: 3)\nfor b in xs {\n    let x = b.bar\n}\nxs.push(na)",
            "na",
            "this list holds records with `bar`; this is `na`",
        );
        checks("state xs = list(capacity: 2)\nxs.push(na)\nxs.push(1)");
    }

    // BUILTINS.md §13: `plot` takes a fraction, which plots as its plain value.
    #[test]
    fn plot_takes_a_fraction() {
        checks("plot(25%, \"Share\")\nplot(close, \"Close\")");
        fails(
            "plot(up, \"Up\")",
            "up",
            "`plot`'s `value` takes a number or a fraction; this is a colour",
        );
    }

    // BUILTINS.md §14: `exit` closes the `long` or `short` position, or both with `all`.
    #[test]
    fn exit_takes_a_side_written_out() {
        checks("exit(long)\nexit(short)\nexit(all)");
        checks("let long = close > open\nexit(long)");
        assert_eq!(
            errors("state s = long\nexit(s)").len(),
            1,
            "a side that isn't written out"
        );
    }

    // ADR 0020: `-3R` is a multiple of the stop wherever `3R` is one.
    #[test]
    fn a_negative_multiple_of_the_stop() {
        checks("enter(long, size: 25%, stop: 2%, take: -3R)");
        fails(
            "let x = -3R",
            "3R",
            "`3R` is a multiple of the stop, so it can only be the value of `take:` or `trail:`",
        );
    }

    // BUILTINS.md §9: `value_when`'s `src` has a type with a history, so it's no list. A call can
    // make it one after the `value_when`.
    #[test]
    fn value_when_keeps_no_list() {
        checks("let r = value_when(close > open, record(price: close, bar: bar_index))");
        fails(
            "fn keep(v) = value_when(close > open, v)\nlet k = keep(list(capacity: 2))",
            "v",
            "`value_when`'s `src` keeps values from earlier bars, which a list has none of; pass \
             one of its items",
        );
    }

    // A failed match leaves the types as they were, so it gives one error, which names them.
    #[test]
    fn a_failed_match_gives_one_error() {
        fails(
            "let a = record(x: na, y: 1)\nlet b = record(x: up, y: \"t\")\n\
             let c = if close > open then a else b\nplot(a.x, \"X\")",
            "b",
            "the branches of an `if` give one type; this one is a record with `x` (a colour) and \
             `y` (text), and the first is a record with `x` (`na`) and `y` (a number)",
        );
    }

    // ADR 0001, "Hostile input": the first 100 errors in source order are kept, the rest
    // counted, even when `finish` finds an earlier one after the others.
    #[test]
    fn the_first_100_errors_in_source_order_are_kept() {
        let mut code = String::from(
            "state xs = list(capacity: 1)\nfor b in xs {\n    let t = b.nope\n}\n\
             let first = 1 + \"a\"\n",
        );
        for n in 0..120 {
            writeln!(code, "let e{n} = 1 + \"a\"").unwrap();
        }
        code.push_str("xs.push(record(top: 1))");
        let (source, _, _, types) = checked(&code);
        let kept: Vec<&str> = types
            .errors()
            .iter()
            .map(|error| error.span.text(&source))
            .collect();
        assert_eq!(kept.len(), 100, "100 kept");
        assert_eq!(types.more_errors(), 22, "the rest of 122");
        assert_eq!(
            kept[..2],
            ["nope", "1"],
            "the field found last, then the first line's"
        );
        let last = types.errors().last().unwrap().span.start;
        let line = source.get(..usize::try_from(last).unwrap()).unwrap();
        assert!(
            line.ends_with("let e97 = "),
            "the last kept is the 100th in source order"
        );
    }

    // ADR 0001, "Hostile input": of two errors that start together, the one found first is kept
    // when only one fits.
    #[test]
    fn of_two_errors_at_one_place_the_first_is_kept() {
        let mut code = String::from("let first = 1 + \"a\"\n");
        for n in 0..50 {
            writeln!(code, "let e{n} = up ?? 1 ?? 2").unwrap();
        }
        let (source, _, _, types) = checked(&code);
        let last = types.errors().last().unwrap();
        assert_eq!(types.errors().len(), 100, "100 kept");
        assert_eq!(types.more_errors(), 1, "the 101st counted");
        assert_eq!(
            last.span.text(&source),
            "up ?? 1",
            "the 100th, found before the 101st at the same place"
        );
    }

    // LANGUAGE.md §7: a misspelt list method gets the closest method.
    #[test]
    fn a_misspelt_list_method() {
        fails(
            "let xs = list(capacity: 2)\nxs.clearr()",
            "clearr",
            "a list has no `clearr`; did you mean `clear`?",
        );
    }

    // BUILTINS.md §1: Pine's names for arguments get the one the function takes.
    #[test]
    fn pine_argument_names() {
        let cases = [
            ("hline(1, \"L\", style: dashed)", "style", "hline", "dash"),
            (
                "marker(true, \"M\", style: circle)",
                "style",
                "marker",
                "shape",
            ),
            (
                "hline(1, \"L\", linestyle: dashed)",
                "linestyle",
                "hline",
                "dash",
            ),
            (
                "fill(open, close, transp: 50%)",
                "transp",
                "fill",
                "opacity",
            ),
            (
                "marker(true, \"M\", location: below)",
                "location",
                "marker",
                "place",
            ),
            ("let c = cci(source: close)", "source", "cci", "src"),
        ];
        for (code, written, function, meant) in cases {
            fails(
                code,
                written,
                &format!("`{function}` has no `{written}:`; did you mean `{meant}:`?"),
            );
        }
    }

    // LANGUAGE.md §6: an input's default is written out.
    #[test]
    fn input_defaults() {
        checks("input b = up \"B\"\ninput s = close \"S\"\ninput n = -2 \"N\"");
        checks("input sym = symbol(\"ETH/USD\") \"Symbol\"");
        let message = "an input's default is written out, such as `14`, `25%`, `\"EMA\"`, `up` or \
                       `close`; work out other values in a `let` below the input";
        fails("input n = rsi \"N\"", "rsi", message);
        fails("input t = \"at {close}\" \"T\"", "\"at {close}\"", message);
        fails("input n = rsi(close, 14) \"N\"", "rsi(close, 14)", message);
        fails(
            "input n = symbol(\"ETH/USD\").x \"N\"",
            "symbol(\"ETH/USD\").x",
            message,
        );
    }

    // LANGUAGE.md §2: a strategy's options are written out, and one that isn't has one error.
    #[test]
    fn a_strategys_options_are_written_out() {
        for (option, example, values) in [
            (
                "capital",
                "10_000",
                [
                    "close",
                    "max(1, 2)",
                    "if true then 1 else 2",
                    "(5)",
                    "2 * 5",
                    "na",
                    "cap",
                    "up",
                    // The later passes have errors of their own for these, but not in a header.
                    "live",
                    "all",
                    "if true then ema(close, 3) else 2",
                    "enter(long, size: 1)",
                    "na == na",
                    "close[-1]",
                ]
                .as_slice(),
            ),
            ("fees", "0.05%", ["0.1% / 2", "equity * 1%"].as_slice()),
            ("slippage", "0.05%", ["(1%)"].as_slice()),
            ("pyramiding", "2", ["1 + 1", "bar_index"].as_slice()),
        ] {
            for value in values {
                let message = format!(
                    "`{option}:` has to be a plain value, such as `{example}`, because it's read before \
                     the script runs; it can't be `na`, and it can't have a name, brackets or arithmetic"
                );
                assert_eq!(
                    errors(&format!("strategy \"s\", {option}: {value}")),
                    [((*value).to_owned(), message)],
                    "{option}: {value}"
                );
            }
        }
        // An option that's wrong in another way has that error alone.
        let twice = "`capital:` is given twice; remove one";
        assert_eq!(
            errors("strategy \"s\", capital: 5, capital: close"),
            [("capital".to_owned(), twice.to_owned())]
        );
        let text = "`strategy`'s `capital:` takes a number; this is text";
        assert_eq!(
            errors("strategy \"s\", capital: \"a\""),
            [("\"a\"".to_owned(), text.to_owned())]
        );
    }

    // LANGUAGE.md §2: what each option of a strategy takes.
    #[test]
    fn a_strategys_options_have_a_range() {
        for options in [
            "capital: 0.01, fees: 0%, slippage: 0%, pyramiding: 1",
            "capital: 1e300, fees: 100%, slippage: 100%, pyramiding: 1_000",
            "capital: 10_000, fees: 0.05%, slippage: 0.02%, pyramiding: 2.0",
            "slippage: -0%",
        ] {
            assert_eq!(
                errors(&format!("strategy \"s\", {options}")),
                [],
                "{options}"
            );
        }
        let capital =
            "`capital:` has to be above 0, because the account starts with it; this one is ";
        let entries = "`pyramiding:` has to be a whole number from 1 to 1,000, because it's the most \
                       entries a position can have, the first one included; this one is ";
        for (option, value, message) in [
            ("capital", "0", format!("{capital}0")),
            ("capital", "-10_000", format!("{capital}-10,000")),
            (
                "fees",
                "-0.1%",
                "`fees:` has to be from 0% to 100%; this one is -0.1%".to_owned(),
            ),
            (
                "fees",
                "150%",
                "`fees:` has to be from 0% to 100%; this one is 150%".to_owned(),
            ),
            (
                "slippage",
                "-1%",
                "`slippage:` has to be from 0% to 100%; this one is -1%".to_owned(),
            ),
            (
                "pyramiding",
                "0",
                format!("{entries}0; write `1` to never add to a position"),
            ),
            ("pyramiding", "-1", format!("{entries}-1")),
            ("pyramiding", "1.5", format!("{entries}1.5")),
            ("pyramiding", "1_001", format!("{entries}1,001")),
            ("pyramiding", "1e300", format!("{entries}1e300")),
        ] {
            assert_eq!(
                errors(&format!("strategy \"s\", {option}: {value}")),
                [(value.to_owned(), message)],
                "{option}: {value}"
            );
        }
    }

    // LANGUAGE.md §5: a text has at most 1,024 bytes. What's written out counts, with its escapes read, wherever
    // the text is.
    #[test]
    fn a_text_has_at_most_1024_bytes_written_out() {
        let row = "| A text, name, title or label with 1,025 bytes, not counting its `{…}` | this text has \
                   1,025 bytes written out; text can be at most 1,024 bytes |";
        assert!(LANGUAGE_MD.contains(row), "the table has the message");
        let message = "this text has 1,025 bytes written out; text can be at most 1,024 bytes";
        for (before, after) in [
            ("let t = ", ""),
            ("when close > open { alert(", ") }"),
            ("fn f(x) = if x then ", " else \"\""),
            ("plot(close, ", ")"),
            ("input n = 1 ", ""),
            ("input kind = \"a\" from [\"a\", ", "] \"Kind\""),
            ("group ", " {\n    input n = 1 \"N\"\n}"),
            ("indicator ", " on chart"),
            ("strategy ", ", capital: 5"),
            ("library ", " version 1.0"),
            ("use ", " 1.x as lv"),
        ] {
            let fits = format!("\"{}\"", "a".repeat(1_024));
            checks(&format!("{before}{fits}{after}"));
            let long = format!("\"{}\"", "a".repeat(1_025));
            fails(&format!("{before}{long}{after}"), &long, message);
        }
    }

    // LANGUAGE.md §5: bytes and not characters, and an escape or `{{` counts as what it stands for. What a `{…}`
    // prints isn't known, so it doesn't count.
    #[test]
    fn what_a_text_writes_out_is_counted_in_bytes() {
        for (unit, times) in [("é", 512), ("\\n", 1_024), ("{{", 1_024), ("\\u{e9}", 512)] {
            let filler = unit.repeat(times);
            checks(&format!("let t = \"{filler}\""));
            checks(&format!("let t = \"{filler}{{close}}\""));
            let long = format!("\"{filler}a\"");
            let message = "this text has 1,025 bytes written out; text can be at most 1,024 bytes";
            fails(&format!("let t = {long}"), &long, message);
        }
        let half = "a".repeat(600);
        let long = format!("\"{half}{{close}}{half}\"");
        let message = "this text has 1,200 bytes written out; text can be at most 1,024 bytes";
        fails(&format!("let t = {long}"), &long, message);
    }

    // LANGUAGE.md §2: a script's name is written out.
    #[test]
    fn a_scripts_name_is_written_out() {
        let message = "a script's name can't change, so it can't have a `{…}`; for plain braces, write \
                       `{{` and `}}`";
        for (before, after) in [
            ("indicator", " on chart"),
            ("strategy", ", capital: 5"),
            ("library", " version 1.0"),
        ] {
            assert_eq!(
                errors(&format!("{before} \"a {{{{b}}}}\"{after}")),
                [],
                "{before}"
            );
            for inside in ["close", "equity", "live", "ema(close, 3)", "na == na"] {
                let name = format!("\"a {{{inside}}}\"");
                assert_eq!(
                    errors(&format!("{before} {name}{after}")),
                    [(name, message.to_owned())],
                    "{before}"
                );
            }
        }
    }

    /// The message for `part`, as in "the `from`", of an input of a type, such as `number`, that
    /// isn't written out.
    fn not_written_out(part: &str, ty: &str, example: &str) -> String {
        format!(
            "{part} of a {ty} input is written out, such as `{example}`; write the value itself, \
             without a name, brackets or arithmetic"
        )
    }

    // LANGUAGE.md §6: an input's bounds, step and choices are written out, and one that isn't is
    // the input's only error.
    #[test]
    fn the_parts_of_an_input_are_written_out() {
        checks(
            "input n = -2 from -5 to 10 step 0.5 \"N\"\ninput s = 5% from 1% to 9% step 1% \"S\"",
        );
        checks(
            "input kind = \"EMA\" from [\"SMA\", \"EMA {{x}}\", \"EMA\"] \"K\"\ninput r = 1R from [1R, 2R] \"R\"",
        );
        for (input, part, message) in [
            (
                "input n = 5 from na to 10 \"N\"",
                "na",
                not_written_out("the `from`", "number", "14"),
            ),
            (
                "let lo = 10\ninput n = 15 from lo to 20 \"N\"",
                "lo",
                not_written_out("the `from`", "number", "14"),
            ),
            (
                "input n = 5 from 1 to (3) \"N\"",
                "(3)",
                not_written_out("the `to`", "number", "14"),
            ),
            (
                "input n = 50 from 1 to close \"N\"",
                "close",
                not_written_out("the `to`", "number", "14"),
            ),
            (
                "input s = 5% from 1% to 9% step 1% / 2 \"S\"",
                "1% / 2",
                not_written_out("the `step`", "fraction", "25%"),
            ),
            (
                "input r = 3R from 1R to 10R step not 1 \"R\"",
                "not 1",
                not_written_out("the `step`", "risk", "3R"),
            ),
            (
                "input n = 10 from [5, 2 * 5] \"N\"",
                "2 * 5",
                not_written_out("each choice", "number", "14"),
            ),
            (
                "input kind = \"EMA\" from [(\"SMA\"), \"WMA\"] \"K\"",
                "(\"SMA\")",
                not_written_out("each choice", "text", "\"EMA\""),
            ),
            (
                "let a = \"SMA\"\ninput kind = \"EMA\" from [a, \"WMA\"] \"K\"",
                "a",
                not_written_out("each choice", "text", "\"EMA\""),
            ),
            (
                "input kind = \"EMA\" from [\"{close}\", \"WMA\"] \"K\"",
                "\"{close}\"",
                not_written_out("each choice", "text", "\"EMA\""),
            ),
        ] {
            fails(input, part, &message);
        }
    }

    // LANGUAGE.md §6: a name in a part of an input gives only the part's error, because declaring it
    // wouldn't help. A default may be a built-in's name, so a misspelt one is named.
    #[test]
    fn an_unknown_name_in_an_input_gives_one_error() {
        let from = not_written_out("the `from`", "number", "14");
        for part in ["zz", "n", "later", "zz + 1", "(zz)", "nz(zz)", "clse"] {
            fails(
                &format!("input n = 15 from {part} to 20 \"N\"\nlet later = 1"),
                part,
                &from,
            );
        }
        fails(
            "input b = true from zz to zy \"B\"",
            "zz",
            "a bool input has no range",
        );
        let default = "an input's default is written out, such as `14`, `25%`, `\"EMA\"`, `up` or \
                       `close`; work out other values in a `let` below the input";
        for value in ["zz", "n", "later", "clse + 1", "fst"] {
            fails(
                &format!("input fast = 9 \"F\"\ninput n = {value} \"N\"\nlet later = 1"),
                value,
                default,
            );
        }
        fails(
            "input src = clse \"S\"",
            "clse",
            "`clse` isn't declared; did you mean `close`?",
        );
        // The later passes have errors of their own for these, but not in an input.
        for value in [
            "live",
            "equity",
            "if true then ema(close, 3) else 2",
            "enter(long, size: 1)",
            "na == na",
            "close[-1]",
        ] {
            fails(&format!("input n = {value} \"N\""), value, default);
            fails(
                &format!("input n = 15 from {value} to 20 \"N\""),
                value,
                &from,
            );
        }
        // The names after an input are looked up as before.
        fails(
            "input n = 15 from 10 to 20 \"N\"\nlet x = zz",
            "zz",
            "`zz` isn't declared; declare it above this line, as in `let zz = …`",
        );
    }

    // LANGUAGE.md §6: an input whose default is a bar field has no range, step or choices, and gets
    // one error, at the first.
    #[test]
    fn a_bar_field_input_has_no_range_or_choices() {
        checks("input src = close \"Source\"");
        let message = "an input whose default is a bar field lets the user pick another one, so \
                       it has no range, step or choices; leave them out";
        for (parts, first) in [
            ("from [1, 2]", "1"),
            ("from 10 to 20", "10"),
            ("from 20 to 10 step 0", "20"),
            ("step 0", "0"),
        ] {
            fails(
                &format!("input src = close {parts} \"Source\""),
                first,
                message,
            );
        }
    }

    // LANGUAGE.md §6: a fraction input takes no choices, and that's its only error.
    #[test]
    fn a_fraction_input_has_no_choices() {
        fails(
            "input s = 5% from [1%, 2%] \"S\"",
            "1%",
            "a fraction input has no choices",
        );
    }

    // ADR 0020: only a number written out gets the fix that adds `R`.
    #[test]
    fn only_a_written_number_gets_the_r_fix() {
        fails(
            "input r = 3R from 1R to 10R step -0.5 \"R\"",
            "-0.5",
            "the `step` of a risk input is a multiple of R; write `-0.5R`",
        );
        fails(
            "input r = 3R from 1R to 10R step 1% \"R\"",
            "1%",
            "the `step` of a risk input is a multiple of the stop; this is a fraction",
        );
    }

    // BUILTINS.md §1: a built-in's one optional parameter may take a value in order when it comes
    // last, and only once; with more than one, each goes by name.
    #[test]
    fn the_one_optional_parameter_in_order() {
        fails(
            "let r = round(1.005, 2, 3)",
            "3",
            "`round` takes `(x, digits: 0)`; remove this value",
        );
        fails(
            "let r = round(1.005, 2, digits: 3)",
            "digits",
            "`digits:` is given twice; remove one",
        );
        fails(
            "let v = vwap(hl2)",
            "hl2",
            "`vwap` has more than one optional parameter, so it takes `src:` by name; write \
             `src: hl2`",
        );
    }

    // LANGUAGE.md §7: an error lists at most 8 parameters, the first two and the last after
    // more.
    #[test]
    fn a_long_signature_is_shortened() {
        let params: Vec<String> = (0..10).map(|n| format!("a{n}")).collect();
        fails(
            &format!("fn f({}) = 1\nlet x = f()", params.join(", ")),
            "f()",
            "`f` needs `a0`; it takes `(a0, a1, …, a9)`",
        );
        let eight: Vec<String> = (0..8).map(|n| format!("a{n}")).collect();
        fails(
            &format!("fn f({}) = 1\nlet x = f()", eight.join(", ")),
            "f()",
            "`f` needs `a0`; it takes `(a0, a1, a2, a3, a4, a5, a6, a7)`",
        );
        checks(&format!(
            "fn f({}) = 1\nlet x = f({})",
            params.join(", "),
            ["1"; 10].join(", ")
        ));
    }

    // BUILTINS.md §14: the rules on a stop and a target are `enter`'s, not those of a function the
    // script declares with parameters of the same names.
    #[test]
    fn a_declared_function_s_parameters_named_like_enter_s() {
        checks("fn f(stop, stop_price) = stop + stop_price\nlet x = f(1, 2)");
    }
}
