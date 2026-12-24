//! Every rule for names, with a script that follows it and one that breaks it, and the full text of
//! each error (LANGUAGE.md §4, §6 and §9; GRAMMAR.md §5, "Names"; ADR 0004, ADR 0015).
//!
//! The code of each case goes after a version line and an indicator's header, so its first line is
//! line 3.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_check::{
        CheckErrorKind, DeclarationKind, Names, Resolution, builtins::BuiltinKind, check,
        resolve_names,
    };
    use chartscript_syntax::{SyntaxKind, SyntaxTree, ast::AstNode, ast::NameExpr, parse};

    /// `code` after a version line and a header.
    fn script(code: &str) -> String {
        format!("chartscript 1\nindicator \"x\"\n{code}\n")
    }

    /// The checker's errors for `code`, as the text each points at and its message.
    fn errors(code: &str) -> Vec<(String, String)> {
        let source = script(code);
        let tree = parse(&source).unwrap();
        resolve_names(&tree)
            .errors()
            .iter()
            .map(|error| {
                let text = error.span.text(&source).to_owned();
                (text, error.message(&source).to_string())
            })
            .collect()
    }

    /// Checks `code` has no syntax error and no error for its names.
    fn resolves(code: &str) {
        let source = script(code);
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors(), [], "{code} parses");
        assert_eq!(errors(code), [], "{code} resolves");
    }

    /// Checks `code` has no syntax error and exactly the one error `(text, message)`.
    fn fails(code: &str, text: &str, message: &str) {
        let source = script(code);
        assert_eq!(parse(&source).unwrap().errors(), [], "{code} parses");
        assert_eq!(
            errors(code),
            [(text.to_owned(), message.to_owned())],
            "for {code}"
        );
    }

    /// The tree and the names of `code`.
    fn resolved(code: &str) -> (SyntaxTree, Names) {
        let tree = parse(&script(code)).unwrap();
        let names = resolve_names(&tree);
        (tree, names)
    }

    /// What each name in `code` resolves to, in source order: the name, and the declaring kind or
    /// the built-in's kind.
    fn resolutions(code: &str) -> Vec<(String, String)> {
        let (tree, names) = resolved(code);
        names
            .uses()
            .iter()
            .map(|(node, resolution)| {
                let name = NameExpr::cast(tree.node(*node).unwrap()).unwrap();
                let text = name.syntax().text().trim().to_owned();
                let what = match resolution {
                    Resolution::Declared(id) => {
                        let declaration = names.declaration(*id).unwrap();
                        format!("{:?}", declaration.kind)
                    }
                    Resolution::Builtin(builtin) => format!("built-in {:?}", builtin.kind),
                    Resolution::Unresolved => String::from("unresolved"),
                    _ => panic!("a new resolution"),
                };
                (text, what)
            })
            .collect()
    }

    /// `expected` as owned pairs, to compare with [`resolutions`].
    fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
        expected
            .iter()
            .map(|(name, what)| ((*name).to_owned(), (*what).to_owned()))
            .collect()
    }

    // LANGUAGE.md §6, "Scopes": a name is used below its declaration.
    #[test]
    fn used_below_its_declaration() {
        resolves("let a = 1\nlet b = a");
        fails(
            "let b = a\nlet a = 1",
            "a",
            "`a` is used before its declaration on line 4; move the declaration above this line",
        );
        fails(
            "plot(f(close), \"F\")\nfn f(x) = x",
            "f",
            "`f` is used before its declaration on line 4; move the declaration above this line",
        );
        fails(
            "if close > open {\n    let b = a\n}\nlet a = 1",
            "a",
            "`a` is used before its declaration on line 6; move the declaration above this line",
        );
    }

    // LANGUAGE.md §6, "Scopes": a `let`, `state` or `input` can't read itself.
    #[test]
    fn not_in_its_own_declaration() {
        resolves("let x = 1\nx = x + 1");
        let message = "`x` is read in its own declaration, where it has no value yet; read last \
                       bar's value with `x[1]` after the declaration, or use another name";
        fails("let x = x + 1", "x", message);
        fails("state x = x[1]", "x", message);
        // An input's default is written out, so another declaration wouldn't help.
        let written = "an input's default is written out, such as `14`, `25%`, `\"EMA\"`, `up` or \
                       `close`; work out other values in a `let` below the input";
        fails("input x = x \"X\"", "x", written);
    }

    // LANGUAGE.md §6, "Scopes": a function's name is visible from the `fn` on, so a call of
    // itself resolves, and is left to the placement rules (GRAMMAR.md §5).
    #[test]
    fn a_function_sees_its_own_name() {
        resolves("fn f(a) = f(a)");
        assert_eq!(
            resolutions("fn f(a) = f(a)"),
            pairs(&[("f", "Function"), ("a", "Parameter")]),
            "both resolve"
        );
    }

    // LANGUAGE.md §6, "Scopes": a block's names end with the block, and a `for` loop's variable is
    // only in its block.
    #[test]
    fn a_block_keeps_its_names() {
        resolves("for i in 0..3 {\n    let inner = i\n}");
        resolves("if close > open {\n    let inner = 1\n} else {\n    let inner = 2\n}");
        resolves("if close > open {\n    let inner = 1\n}\nlet inner = 2");
        let unknown = "`inner` isn't declared; declare it above this line, as in `let inner = …`";
        fails(
            "if close > open {\n    let inner = 1\n}\nplot(inner, \"I\")",
            "inner",
            unknown,
        );
        fails(
            "for i in 0..3 {\n}\nlet inner = i",
            "i",
            "`i` isn't declared; declare it above this line, as in `let i = …`",
        );
        fails(
            "for i in 0..i {\n}",
            "i",
            "`i` isn't declared; declare it above this line, as in `let i = …`",
        );
    }

    // LANGUAGE.md §6: a name can't be declared twice in one scope.
    #[test]
    fn declared_once_per_scope() {
        resolves("let r = 1\nr = 2");
        fails(
            "let r = 1\nlet r = 2",
            "r",
            "`r` is already declared on line 3; to change it, write `r = …`",
        );
        fails(
            "state r = 1\nlet r = 2",
            "r",
            "`r` is already declared on line 3; to change it, write `r = …`",
        );
        fails(
            "input a = 1 \"A\"\nlet a = 2",
            "a",
            "`a` is already declared on line 3; pick another name",
        );
        fails(
            "let a = 1\ninput a = 2 \"A\"",
            "a",
            "`a` is already declared on line 3; pick another name",
        );
        fails(
            "fn f(a, a) = a",
            "a",
            "`a` is already declared on line 3; pick another name",
        );
        fails(
            "fn f(a) {\n    let a = 1\n    return a\n}",
            "a",
            "`a` is already declared on line 3; pick another name",
        );
        fails(
            "fn f(a) = a\nfn f(b) = b",
            "f",
            "`f` is already declared on line 3; pick another name",
        );
        fails(
            "group \"G\" {\n    input a = 1 \"A\"\n}\ninput a = 2 \"B\"",
            "a",
            "`a` is already declared on line 4; pick another name",
        );
    }

    // LANGUAGE.md §6: each declaration after the first names the first.
    #[test]
    fn declared_again_names_the_first() {
        let message = "`a` is already declared on line 3; to change it, write `a = …`";
        assert_eq!(
            errors("let a = 1\nlet a = 2\nlet a = 3"),
            pairs(&[("a", message), ("a", message)]),
            "both name line 3"
        );
    }

    // LANGUAGE.md §6: inner scopes can't hide outer names.
    #[test]
    fn no_name_hides_another() {
        resolves("let a = 1\nif close > open {\n    let b = a\n}");
        let hides = "`length` is already declared on line 3, outside this block or function; \
                     pick another name";
        fails(
            "input length = 14 \"L\"\nif close > open {\n    let length = 2\n}",
            "length",
            hides,
        );
        fails(
            "input length = 14 \"L\"\nfn f(length) = length",
            "length",
            hides,
        );
        fails(
            "input length = 14 \"L\"\nfor length in 0..2 {\n}",
            "length",
            hides,
        );
        fails(
            "let r = 1\nif close > open {\n    let r = 2\n}",
            "r",
            "`r` is already declared on line 3, outside this block or function; pick another name",
        );
        fails(
            "for i in 0..2 {\n    for i in 0..2 {\n    }\n}",
            "i",
            "`i` is already declared on line 3, outside this block or function; pick another name",
        );
        fails(
            "fn f(a) {\n    if a > 0 {\n        let a = 1\n    }\n    return a\n}",
            "a",
            "`a` is already declared on line 3, outside this block or function; pick another name",
        );
    }

    // LANGUAGE.md §6, "Scopes": a function can't see the script's `let` and `state`, so its own
    // names may repeat theirs.
    #[test]
    fn a_function_may_repeat_the_scripts_values() {
        resolves("let r = 1\nfn f(r) = r");
        resolves("state mid = 1\nfn f(a) {\n    let mid = a\n    return mid\n}");
        resolves("fn f(a) {\n    let mid = a\n    return mid\n}\nlet mid = 1");
    }

    // LANGUAGE.md §6, "Scopes", and ADR 0004: in a function the script's `let` and `state` are
    // invisible, so their names mean the built-in if there is one.
    #[test]
    fn in_a_function_the_scripts_name_falls_back_to_the_builtin() {
        let code = "let up = close > open\nfn tint(c) = if c then up else down";
        resolves(code);
        assert_eq!(
            resolutions(code)[2..],
            pairs(&[
                ("c", "Parameter"),
                ("up", "built-in Constant(Color)"),
                ("down", "built-in Constant(Color)"),
            ]),
            "the constants"
        );
        fails(
            "let upper = close > open\nfn tint(c) = if c then upper else c",
            "upper",
            "`upper` is the script's `let`, which a function can't read; pass it in as a parameter",
        );
    }

    // LANGUAGE.md §6, "Scopes": the header comes before every declaration, so its options take
    // constants only.
    #[test]
    fn the_header_takes_constants_only() {
        let header = |options: &str| {
            format!("chartscript 1\nstrategy \"s\" on chart, {options}\ninput cap = 1 \"C\"\n")
        };
        let constants = header("capital: 10_000, fees: 0.05%");
        let tree = parse(&constants).unwrap();
        assert_eq!(tree.errors(), [], "parses");
        assert_eq!(resolve_names(&tree).errors(), [], "resolves");
        let named = header("capital: cap");
        let broken = parse(&named).unwrap();
        assert_eq!(broken.errors(), [], "parses");
        let found: Vec<(&str, String)> = resolve_names(&broken)
            .errors()
            .iter()
            .map(|error| (error.span.text(&named), error.message(&named).to_string()))
            .collect();
        assert_eq!(
            found,
            [(
                "cap",
                String::from(
                    "`cap` isn't built in, and the header's options take constants only; write \
                     the value itself, as in `capital: 10_000`"
                )
            )],
            "one error for `cap`"
        );
    }

    // LANGUAGE.md §4: built-in functions and values can't be declared again, and neither can the
    // reserved names.
    #[test]
    fn builtins_cant_be_declared() {
        let cases = [
            ("let sum = 0", "sum", "a built-in function (BUILTINS.md §9)"),
            (
                "let close = 0",
                "close",
                "a built-in value (BUILTINS.md §4)",
            ),
            (
                "input rsi = 14 \"R\"",
                "rsi",
                "a built-in function (BUILTINS.md §7)",
            ),
            (
                "fn plot(a) = a",
                "plot",
                "a built-in function (BUILTINS.md §13)",
            ),
            (
                "fn f(ema) = 1",
                "ema",
                "a built-in function (BUILTINS.md §6)",
            ),
            (
                "for high in 0..2 {\n}",
                "high",
                "a built-in value (BUILTINS.md §4)",
            ),
            (
                "state position = 0",
                "position",
                "a built-in value (BUILTINS.md §15)",
            ),
            (
                "let record = 0",
                "record",
                "a built-in function (LANGUAGE.md §7)",
            ),
            ("let all = 0", "all", "reserved (BUILTINS.md §3)"),
            ("let live = 0", "live", "reserved (BUILTINS.md §3)"),
        ];
        for (code, name, what) in cases {
            fails(
                code,
                name,
                &format!("`{name}` is {what}; pick another name"),
            );
        }
    }

    // LANGUAGE.md §6: a library's name is a declaration too.
    #[test]
    fn a_library_name_cant_be_a_builtin() {
        let source = "chartscript 1\nindicator \"x\"\nuse \"levels\" 1.x as bars\n";
        let tree = parse(source).unwrap();
        let names = resolve_names(&tree);
        let messages: Vec<String> = names
            .errors()
            .iter()
            .map(|error| error.message(source).to_string())
            .collect();
        assert_eq!(
            messages,
            ["`bars` is a built-in function (BUILTINS.md §11); pick another name"],
            "the alias"
        );
    }

    // LANGUAGE.md §4, BUILTINS.md §3, ADR 0004: a script may use a constant's name for its own
    // value, and a list method's or a type's name, or a word that means something only in one
    // place.
    #[test]
    fn names_a_script_may_take() {
        resolves("let line = hl2\nplot(line, \"Line\", kind: line)");
        resolves("let up = close > open");
        resolves("state side = flat");
        resolves("let size = 10\nlet push = 1\nlet at = 2");
        resolves("let number = 1\nlet color = up");
        resolves("let from = 1\nlet to = 2\nlet step = 3\nlet tick = 4\nlet chart = 5");
    }

    // ADR 0004: a constant's name the script declares resolves to the script's declaration, and
    // the type checker finds the constant where a place expects its type. With no declaration, it's
    // the constant.
    #[test]
    fn a_declared_constant_name_resolves_to_the_script() {
        assert_eq!(
            resolutions("let line = hl2\nplot(line, \"Line\", kind: line)"),
            pairs(&[
                ("hl2", "built-in Value"),
                ("plot", "built-in Function"),
                ("line", "Let"),
                ("line", "Let"),
            ]),
            "the script's `line` both times"
        );
        assert_eq!(
            resolutions("plot(close, \"C\", kind: line)"),
            pairs(&[
                ("plot", "built-in Function"),
                ("close", "built-in Value"),
                ("line", "built-in Constant(PlotKind)"),
            ]),
            "the constant"
        );
    }

    // LANGUAGE.md §4: a name declared in spite of a built-in resolves to the declaration after it,
    // so its uses give no error of their own.
    #[test]
    fn a_declared_builtin_name_gives_one_error() {
        assert_eq!(
            errors("let sum = 0\nsum += close\nplot(sum, \"S\")"),
            pairs(&[(
                "sum",
                "`sum` is a built-in function (BUILTINS.md §9); pick another name"
            )]),
            "only the declaration"
        );
    }

    // GRAMMAR.md §5: `return` only goes in a function's body.
    #[test]
    fn return_only_in_a_function() {
        resolves("fn f(a) {\n    return a\n}");
        resolves("fn f(a) {\n    if a > 0 {\n        return 1\n    }\n    return a\n}");
        let message = "`return` only goes in a function's body";
        fails("return 1", "return", message);
        fails("if close > open {\n    return 1\n}", "return", message);
        fails(
            "fn f(a) = a\nwhen close > open {\n    return 1\n}",
            "return",
            message,
        );
    }

    // LANGUAGE.md §9: a function reads its parameters, the inputs and the built-ins, and calls
    // other functions.
    #[test]
    fn what_a_function_reads() {
        resolves("input n = 1 \"N\"\nfn g(a) = a\nfn f(a) = g(a) + n + close");
        resolves("use \"levels\" 1.x as lv\nfn f(a) = lv.mid(a, close)");
    }

    // LANGUAGE.md §9: a function can't read or change the script's `let` and `state`.
    #[test]
    fn a_function_cant_touch_the_scripts_values() {
        fails(
            "let r = rsi(close, 14)\nfn f(a) = a + r",
            "r",
            "`r` is the script's `let`, which a function can't read; pass it in as a parameter",
        );
        fails(
            "fn f(a) = a + r\nlet r = rsi(close, 14)",
            "r",
            "`r` is the script's `let`, which a function can't read; pass it in as a parameter",
        );
        fails(
            "state peak = 0\nfn f(a) {\n    peak = a\n    return a\n}",
            "peak",
            "`peak` is the script's `state`, which a function can't change; return the new value \
             and assign it outside the function",
        );
        fails(
            "fn f(a) {\n    peak = a\n    return a\n}\nstate peak = 0",
            "peak",
            "`peak` is the script's `state`, which a function can't change; return the new value \
             and assign it outside the function",
        );
        // A function's own local declared below the use is the one used too early.
        fails(
            "let r = 1\nfn f(a) {\n    let y = r\n    let r = 2\n    return y\n}",
            "r",
            "`r` is used before its declaration on line 6; move the declaration above this line",
        );
        fails(
            "state peak = 0\nfn f(a) = peak[1]",
            "peak",
            "`peak` is the script's `state`, which a function can't read; pass it in as a \
             parameter",
        );
    }

    // GRAMMAR.md §5: only names declared with `let` or `state` can be assigned.
    #[test]
    fn only_let_and_state_are_assigned() {
        resolves("let a = 1\na = 2\nstate b = 0\nb += 1\nb -= 1\nb *= 2\nb /= 2");
        resolves("fn f(x) {\n    let y = x\n    y += 1\n    return y\n}");
        let cases = [
            ("input n = 1 \"N\"\nn = 2", "n", "an input"),
            ("fn f(a) {\n    a = 1\n    return a\n}", "a", "a parameter"),
            ("for i in 0..3 {\n    i += 1\n}", "i", "a loop variable"),
            ("fn f(a) = a\nf = 1", "f", "a function"),
            ("use \"levels\" 1.x as lv\nlv = 1", "lv", "a library"),
            ("close = 1", "close", "built in"),
            ("up = 1", "up", "built in"),
            ("rsi = 1", "rsi", "built in"),
        ];
        for (code, name, what) in cases {
            fails(
                code,
                name,
                &format!(
                    "`{name}` is {what}, so it can't be assigned; declare a `let` for the new value"
                ),
            );
        }
    }

    // LANGUAGE.md §6, "Scopes": an unknown name suggests the visible name or built-in closest in
    // spelling, ignoring case.
    #[test]
    fn unknown_names_and_suggestions() {
        let cases = [
            ("let r = rsii(close, 14)", "rsii", Some("rsi")),
            ("let r = Close", "Close", Some("close")),
            ("let fast = 1\nlet r = fsat", "fsat", Some("fast")),
            (
                "let slow_length = 1\nlet r = slow_lnegth",
                "slow_lnegth",
                Some("slow_length"),
            ),
            ("input fast = 1 \"F\"\nfn f(a) = fsat", "fsat", Some("fast")),
            ("fn f(slow) {\n    return slwo\n}", "slwo", Some("slow")),
            (
                "let r = crossovr(close, open)",
                "crossovr",
                Some("crossover"),
            ),
            ("let r = nothing_like_it", "nothing_like_it", None),
            // In a function, the script's `let` isn't visible, so it isn't suggested.
            ("let speedy = 1\nfn f(a) = speedx", "speedx", None),
            // A name declared below the use isn't visible there either.
            ("let r = speedx\nlet speedy = 1", "speedx", None),
            // Nor is one in a block that ended, or a list method, or the declaration it's in.
            (
                "if close > open {\n    let speedy = 1\n}\nlet r = speedx",
                "speedx",
                None,
            ),
            ("let r = pusj", "pusj", None),
            ("let speedy = speedx", "speedx", None),
        ];
        for (code, name, suggestion) in cases {
            let message = match suggestion {
                Some(meant) => format!("`{name}` isn't declared; did you mean `{meant}`?"),
                None => format!(
                    "`{name}` isn't declared; declare it above this line, as in `let {name} = …`"
                ),
            };
            fails(code, name, &message);
        }
    }

    // GRAMMAR.md §7, "How many errors": a script reports at most 100 errors, in source order, and
    // counts the rest.
    #[test]
    fn at_most_100_errors() {
        let uses: Vec<String> = (0..150)
            .map(|n| format!("plot(unknown{n}, \"P{n}\")"))
            .collect();
        let source = script(&format!("let sum = 1\n{}", uses.join("\n")));
        let tree = parse(&source).unwrap();
        let names = resolve_names(&tree);
        assert_eq!(names.errors().len(), 100, "100 kept");
        assert_eq!(names.more_errors(), 51, "51 counted");
        let first = &names.errors()[0];
        assert_eq!(first.span.text(&source), "sum", "the first in source order");
        let last = names.errors().last().unwrap();
        assert_eq!(last.span.text(&source), "unknown98", "the 99th name");
        assert!(
            names.errors().is_sorted_by_key(|error| error.span.start),
            "in source order"
        );
        let kinds_ok = names
            .errors()
            .iter()
            .skip(1)
            .all(|error| matches!(error.kind, CheckErrorKind::UnknownName { .. }));
        assert!(kinds_ok, "all unknown names");
    }

    // ADR 0015, "Errors and recovery": a statement with a syntax error is skipped, and the names it
    // declares stay declared, so their uses give no errors of their own.
    #[test]
    fn a_broken_statement_still_declares() {
        let cases = [
            ("let x = 1 2\nplot(x, \"X\")", "x", DeclarationKind::Let),
            ("state x = 1 2\nx = 3", "x", DeclarationKind::State),
            (
                "input n = 1.5h \"N\"\nlet y = n",
                "n",
                DeclarationKind::Input,
            ),
            (
                "fn f(a) = a 2\nlet y = f(1)",
                "f",
                DeclarationKind::Function,
            ),
            (
                "use \"levels\" 1 as lv\nlet y = lv.mid(1, 2)",
                "lv",
                DeclarationKind::Library,
            ),
        ];
        for (code, name, kind) in cases {
            let source = script(code);
            let tree = parse(&source).unwrap();
            assert_eq!(tree.errors().len(), 1, "one syntax error in {code}");
            let names = resolve_names(&tree);
            assert_eq!(names.errors(), [], "no knock-on error in {code}");
            let declaration = names
                .declarations()
                .iter()
                .find(|declaration| declaration.name.text(&source) == name)
                .unwrap();
            assert!(declaration.skipped, "{name} is skipped in {code}");
            assert_eq!(declaration.kind, kind, "{name} in {code}");
        }
    }

    // ADR 0015, "Errors and recovery": a skipped statement's own names give no error, and the
    // statements around it are checked.
    #[test]
    fn only_the_broken_statement_is_skipped() {
        let source = script("if close > open {\n    let a = nope 2\n}\nlet b = nope");
        let tree = parse(&source).unwrap();
        assert_eq!(tree.errors().len(), 1, "one syntax error");
        let names = resolve_names(&tree);
        let errors: Vec<(&str, u32)> = names
            .errors()
            .iter()
            .map(|error| (error.span.text(&source), error.span.start))
            .collect();
        let last = u32::try_from(source.rfind("nope").unwrap()).unwrap();
        assert_eq!(errors, [("nope", last)], "only the second `nope`");
        let skipped_names = names
            .uses()
            .iter()
            .filter(|(node, _)| tree.node(*node).unwrap().text().trim() == "nope");
        assert_eq!(
            skipped_names.count(),
            1,
            "the first `nope` isn't in the table"
        );
    }

    // ADR 0015: a broken group still declares its inputs.
    #[test]
    fn a_broken_group_declares_its_inputs() {
        let source = script("group {\n    input a = 1 \"A\"\n}\nlet y = a");
        let tree = parse(&source).unwrap();
        let broken: Vec<SyntaxKind> = tree
            .broken_statements()
            .iter()
            .map(|id| tree.node(*id).unwrap().kind())
            .collect();
        assert_eq!(broken, [SyntaxKind::GroupDecl], "the group is broken");
        let names = resolve_names(&tree);
        assert_eq!(names.errors(), [], "no knock-on error");
        let a = names
            .declarations()
            .iter()
            .find(|d| d.name.text(&source) == "a")
            .unwrap();
        assert!(a.skipped, "declared, skipped");
        assert_eq!(a.kind, DeclarationKind::Input, "an input");
    }

    /// A script with one declaration of each kind, and a use of each kind of name.
    const EVERY_KIND: &str = "use \"levels\" 1.x as lv\ninput n = 14 \"N\"\n\
                              let fast = ema(close, n)\nstate peak = 0\nfn f(a) = a\n\
                              for i in 0..n {\n}\nplot(nope, \"P\")";

    // Each declaration has its kind, its name and the node that makes it, which finds it.
    #[test]
    fn the_table_of_declarations() {
        let (tree, names) = resolved(EVERY_KIND);
        let source = tree.source();
        let declared: Vec<(&str, DeclarationKind, SyntaxKind)> = names
            .declarations()
            .iter()
            .map(|d| {
                (
                    d.name.text(source),
                    d.kind,
                    tree.node(d.node).unwrap().kind(),
                )
            })
            .collect();
        assert_eq!(
            declared,
            [
                ("lv", DeclarationKind::Library, SyntaxKind::UseDecl),
                ("n", DeclarationKind::Input, SyntaxKind::InputDecl),
                ("fast", DeclarationKind::Let, SyntaxKind::LetDecl),
                ("peak", DeclarationKind::State, SyntaxKind::StateDecl),
                ("f", DeclarationKind::Function, SyntaxKind::FnDecl),
                ("a", DeclarationKind::Parameter, SyntaxKind::Param),
                ("i", DeclarationKind::LoopVariable, SyntaxKind::ForStmt),
            ],
            "every declaration"
        );
        for (index, declaration) in names.declarations().iter().enumerate() {
            let id = names.declared_by(declaration.node).unwrap();
            assert_eq!(
                usize::try_from(id.get()).unwrap(),
                index,
                "declared by its node"
            );
            assert_eq!(names.declaration(id), Some(declaration), "found by its id");
            assert!(!declaration.skipped, "nothing skipped");
        }
        assert_eq!(
            names.declared_by(tree.root().id()),
            None,
            "the root declares nothing"
        );
    }

    // Each `NameExpr` has what it resolves to, found by its node.
    #[test]
    fn the_table_of_uses() {
        let (tree, names) = resolved(EVERY_KIND);
        assert_eq!(
            resolutions(EVERY_KIND),
            pairs(&[
                ("ema", "built-in Function"),
                ("close", "built-in Value"),
                ("n", "Input"),
                ("a", "Parameter"),
                ("n", "Input"),
                ("plot", "built-in Function"),
                ("nope", "unresolved"),
            ]),
            "every use"
        );
        for (node, resolution) in names.uses() {
            assert_eq!(
                names.resolution(*node),
                Some(*resolution),
                "found by its node"
            );
        }
        assert_eq!(
            names.resolution(tree.root().id()),
            None,
            "the root isn't a name"
        );
        let first = names.uses().first().unwrap().1;
        let Resolution::Builtin(ema) = first else {
            panic!("`ema` is built in");
        };
        assert_eq!(ema.kind, BuiltinKind::Function, "a function");
    }

    // LANGUAGE.md §6: only names in expressions are resolved: not a field after `.`, a named
    // argument's name, or a parameter's type.
    #[test]
    fn fields_and_argument_names_are_left_alone() {
        assert_eq!(
            resolutions(
                "state pivots = list(capacity: 5)\npivots.push(high)\nfn f(a: number) = a\n\
                 let b = bbands(close).upper"
            ),
            pairs(&[
                ("list", "built-in Function"),
                ("pivots", "State"),
                ("high", "built-in Value"),
                ("a", "Parameter"),
                ("bbands", "built-in Function"),
                ("close", "built-in Value"),
            ]),
            "no `push`, `capacity`, `number` or `upper`"
        );
    }

    // LANGUAGE.md §4: names in text and in a strategy's header resolve too. An input's bounds, step
    // and choices take no name, so the type checker gives the error for those (LANGUAGE.md §6).
    #[test]
    fn names_everywhere_an_expression_goes() {
        let source = "chartscript 1\nstrategy \"s\", capital: cap\ninput cap = 1 \"C\"\n\
                      input n = 2 from lo to hi step st \"N\"\ninput k = 1 from [a, b] \"K\"\n\
                      let t = \"{zz:2}\"\n";
        let tree = parse(source).unwrap();
        assert_eq!(tree.errors(), [], "parses");
        let names = resolve_names(&tree);
        let unknown: Vec<&str> = names
            .errors()
            .iter()
            .map(|error| error.span.text(source))
            .collect();
        assert_eq!(unknown, ["cap", "zz"], "each name outside an input");
        let checked = check(&tree);
        let all: Vec<&str> = checked
            .errors()
            .iter()
            .map(|error| error.span().text(source))
            .collect();
        assert_eq!(
            all,
            ["cap", "lo", "hi", "st", "a", "b", "zz"],
            "one error for each name"
        );
    }

    // ADR 0016: a script without a version line gets the newest version's built-ins.
    #[test]
    fn no_version_line_uses_the_newest_builtins() {
        let source = "indicator \"x\"\nlet r = rsi(close, 14)\n";
        let tree = parse(source).unwrap();
        assert!(tree.version().is_none(), "no version");
        assert_eq!(
            resolve_names(&tree).errors(),
            [],
            "`rsi` and `close` resolve"
        );
    }

    // A library holds functions, which resolve as in a script.
    #[test]
    fn functions_in_a_library_resolve() {
        let source = "chartscript 1\nlibrary \"l\" version 1.0\nfn helper(a) = a\n\
                      export fn mid(a, b) = helper(a + b) / 2\nexport fn bad(a) = nope\n";
        let tree = parse(source).unwrap();
        assert_eq!(tree.errors(), [], "parses");
        let names = resolve_names(&tree);
        let unknown: Vec<&str> = names
            .errors()
            .iter()
            .map(|error| error.span.text(source))
            .collect();
        assert_eq!(unknown, ["nope"], "only `nope`");
    }
}
