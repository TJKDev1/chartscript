//! Properties the checker keeps for every script, checked on the scripts the parser's property
//! tests generate (ADR 0001, ADR 0015).
//!
//! The generators are copied from `chartscript-syntax/tests/parser_properties.rs`: token soup,
//! valid scripts built from the grammar's productions, and those scripts broken by a token added,
//! dropped or swapped. For every one the checker never panics, keeps at most 100 errors in source
//! order, resolves every name outside a skipped statement, gives records their fields in order,
//! records each read of history at its `[…]` and each constant at its expression, and gives the
//! same result twice.

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use core::fmt::Write as _;

    use chartscript_check::{
        CheckError, CheckErrorKind, History, Names, Resolution, TypeError, TypeKind, Types,
        check_constants, check_history, check_placement, check_types, resolve_names,
    };
    use chartscript_syntax::ast::{AstNode, BinaryExpr, BinaryOp, BinaryStep, Expr, Interpolation};
    use chartscript_syntax::{MAX_ERRORS, SyntaxKind, SyntaxNode, SyntaxTree, parse};

    /// A small xorshift generator, so every run checks the same cases.
    struct Random(u64);

    impl Random {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0.wrapping_shl(13);
            self.0 ^= self.0.wrapping_shr(7);
            self.0 ^= self.0.wrapping_shl(17);
            self.0
        }

        /// A number from 0 to `bound`, `bound` left out.
        fn below(&mut self, bound: usize) -> usize {
            let divisor = u64::try_from(bound.max(1)).unwrap();
            usize::try_from(self.next().checked_rem(divisor).unwrap()).unwrap()
        }

        fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
            items[self.below(items.len())]
        }

        fn chance(&mut self, percent: usize) -> bool {
            self.below(100) < percent
        }
    }

    /// Every kind of token and some of the lexer's errors, for soup.
    const SOUP: &[&str] = &[
        "chartscript 1\n",
        "indicator \"x\"\n",
        "strategy \"s\" on chart, capital: 1\n",
        "library \"l\" version 1.0\n",
        "use \"lv\" 1.x as lv\n",
        "\n",
        "\n\n",
        "// c\n",
        " ",
        "let ",
        "state ",
        "input ",
        "group ",
        "fn ",
        "export ",
        "return ",
        "if ",
        "then ",
        "else ",
        "when ",
        "on ",
        "for ",
        "in ",
        "and ",
        "or ",
        "not ",
        "is ",
        "mod ",
        "na ",
        "true ",
        "as ",
        "version ",
        "from ",
        "to ",
        "step ",
        "every ",
        "bar ",
        "tick ",
        "x",
        "y ",
        "f",
        "(",
        ")",
        "[",
        "]",
        "{",
        "}",
        ",",
        ":",
        ".",
        "=",
        "+=",
        "==",
        "!=",
        "<",
        ">=",
        "+",
        "-",
        "*",
        "/",
        "??",
        "..",
        "..=",
        "1",
        "2.5",
        "25%",
        "3R",
        "4h",
        "#7c5cff",
        "\"t\"",
        "\"a {x:2} b\"",
        "\"{f(1, y)}\"",
        "\"{",
        "\"",
        "&&",
        "||",
        "!",
        "%",
        "@",
        "1.5h",
        "'q'",
        "\r",
    ];

    /// Builds valid scripts from the grammar's productions (GRAMMAR.md §3 and §4).
    struct Valid {
        random: Random,
        /// Levels of nesting left, so scripts stay small.
        budget: usize,
    }

    impl Valid {
        fn script(&mut self) -> String {
            let mut out = String::from("chartscript 1\n");
            if self.random.chance(15) {
                out.push_str("library \"lib\" version 1.0.2\n");
                for _ in 0..self.random.below(4) {
                    out.push_str("export ");
                    out.push_str(&self.function());
                    out.push('\n');
                }
                return out;
            }
            out.push_str(match self.random.below(4) {
                0 => "indicator \"I\"\n",
                1 => "indicator \"I\" in pane\n",
                2 => "strategy \"S\" on chart, capital: 10_000, fees: 0.1%\n",
                _ => "strategy \"S\"\n",
            });
            if self.random.chance(30) {
                out.push_str("use \"levels\" 1.x as lv\n");
            }
            // Nothing is put in it, so only the reads say what its items are.
            out.push_str("let xs = list(capacity: 2)\n");
            for _ in 0..self.random.below(8) {
                let item = match self.random.below(6) {
                    0 => self.input(),
                    1 => format!(
                        "group \"G\" {{\n    {}\n    {}\n}}",
                        self.input(),
                        self.input()
                    ),
                    2 => self.function(),
                    _ => self.statement(true),
                };
                out.push_str(&item);
                out.push('\n');
            }
            out
        }

        fn input(&mut self) -> String {
            let limits = match self.random.below(4) {
                0 => String::new(),
                1 => format!(" from {} to {}", self.expr(), self.expr()),
                2 => format!(
                    " from {} to {} step {}",
                    self.expr(),
                    self.expr(),
                    self.expr()
                ),
                _ => format!(" from [{}, {}]", self.expr(), self.expr()),
            };
            format!("input n = {}{limits} \"Label\"", self.expr())
        }

        fn function(&mut self) -> String {
            let body = if self.random.chance(50) {
                format!("= {}", self.expr())
            } else {
                self.block()
            };
            format!("fn f(a, b: number,) {body}")
        }

        fn statement(&mut self, top: bool) -> String {
            let room = self.budget > 0;
            match self.random.below(9) {
                0 => format!("let x = {}", self.expr()),
                1 => format!("state x = {}", self.expr()),
                2 if room => self.nest(|this| {
                    let mut out = format!("if {} {}", this.expr(), this.block());
                    for _ in 0..this.random.below(3) {
                        let (condition, block) = (this.expr(), this.block());
                        write!(out, " else if {condition} {block}").unwrap();
                    }
                    if this.random.chance(50) {
                        let block = this.block();
                        write!(out, "\nelse {block}").unwrap();
                    }
                    out
                }),
                3 if room && top => {
                    let timing = self
                        .random
                        .pick(&["", " on tick", " on close", " on every bar"]);
                    format!("when {}{timing} {}", self.expr(), self.block())
                }
                4 if room => {
                    let over = if self.random.chance(50) {
                        format!("{}..={}", self.expr(), self.expr())
                    } else {
                        self.expr()
                    };
                    format!("for i in {over} {}", self.block())
                }
                5 => format!("return {}", self.expr()),
                6 => format!(
                    "x {} {}",
                    self.random.pick(&["=", "+=", "-=", "*=", "/="]),
                    self.expr()
                ),
                _ => format!("{}.push({})", self.name(), self.expr()),
            }
        }

        fn block(&mut self) -> String {
            self.nest(|this| {
                let statements: Vec<String> = (0..this.random.below(3))
                    .map(|_| this.statement(false))
                    .collect();
                if statements.is_empty() {
                    String::from("{ }")
                } else {
                    format!("{{\n    {}\n}}", statements.join("\n    "))
                }
            })
        }

        fn nest(&mut self, build: impl FnOnce(&mut Self) -> String) -> String {
            self.budget = self.budget.saturating_sub(1);
            let made = build(self);
            self.budget = self.budget.saturating_add(1);
            made
        }

        fn name(&mut self) -> String {
            String::from(
                self.random
                    .pick(&["close", "x", "lv", "from", "tick", "every"]),
            )
        }

        fn expr(&mut self) -> String {
            if self.budget == 0 {
                return self.name();
            }
            self.nest(|this| match this.random.below(12) {
                0 => format!(
                    "if {} then {} else {}",
                    this.expr(),
                    this.expr(),
                    this.expr()
                ),
                1 => format!("-{}", this.operand()),
                2 => format!("not {}", this.operand()),
                3 => format!("{} is not na", this.operand()),
                4 => format!("({})", this.expr()),
                5 | 6 => {
                    let op = this.random.pick(&[
                        "+", "-", "*", "/", "mod", "??", "and", "or", "<", ">=", "==", "!=",
                    ]);
                    format!("{} {op} {}", this.operand(), this.operand())
                }
                _ => this.operand(),
            })
        }

        fn operand(&mut self) -> String {
            let base = match self.random.below(12) {
                0 => String::from("14"),
                7 => String::from("-1.5"),
                8 => String::from("na"),
                1 => String::from("25%"),
                2 => String::from("3R"),
                3 => String::from("4h"),
                4 => String::from("\"RSI {close:2}\""),
                5 => String::from("#7c5cff"),
                6 => format!("({})", self.expr()),
                9 => String::from("xs.at(0)"),
                10 => String::from("\"{xs.at(0)}\""),
                _ => self.name(),
            };
            let mut out = base;
            for _ in 0..self.random.below(3) {
                match self.random.below(3) {
                    0 => {
                        let index = self.expr();
                        write!(out, "[{index}]").unwrap();
                    }
                    1 => out.push_str(".field"),
                    _ => {
                        let (first, width) = (self.expr(), self.expr());
                        write!(out, "({first}, width: {width})").unwrap();
                    }
                }
            }
            out
        }
    }

    /// The valid scripts the tests use.
    fn valid_scripts() -> Vec<String> {
        let mut valid = Valid {
            random: Random(0xd1b5_4a32_d192_ed03),
            budget: 3,
        };
        (0..200).map(|_| valid.script()).collect()
    }

    /// Whether `node` is inside a statement the checker skips, or is one.
    fn is_skipped(tree: &SyntaxTree, node: SyntaxNode<'_>) -> bool {
        tree.broken_statements().iter().any(|id| {
            let broken = tree.nodes()[usize::try_from(id.get()).unwrap()];
            let first = id.get();
            let id_of_node = node.id().get();
            first <= id_of_node && id_of_node < broken.subtree_end
        })
    }

    /// Every node of `tree`, in pre-order, without recursion.
    fn nodes(tree: &SyntaxTree) -> Vec<SyntaxNode<'_>> {
        let mut found = Vec::new();
        let mut open = vec![tree.root()];
        while let Some(node) = open.pop() {
            found.push(node);
            let children: Vec<SyntaxNode<'_>> = node.children().collect();
            open.extend(children.into_iter().rev());
        }
        found
    }

    /// The bounds, steps and choices of `tree`'s inputs, and the parts of a default that isn't one
    /// name. The type checker refuses every name in them (LANGUAGE.md §6).
    fn written_parts(tree: &SyntaxTree) -> Vec<SyntaxNode<'_>> {
        let mut parts = Vec::new();
        for node in nodes(tree) {
            let kind = node.kind();
            if kind == SyntaxKind::InputDefault {
                parts.extend(
                    node.children()
                        .filter(|value| value.kind() != SyntaxKind::NameExpr),
                );
            } else if [
                SyntaxKind::InputFrom,
                SyntaxKind::InputTo,
                SyntaxKind::InputStep,
                SyntaxKind::InputChoices,
            ]
            .contains(&kind)
            {
                parts.push(node);
            }
        }
        parts
    }

    /// Checks every name outside a skipped statement resolves to a declaration or a built-in of
    /// its own name, or to nothing, and every name in one is left out. Returns how many resolve to
    /// nothing outside the [`written_parts`], where the whole check has an error instead.
    fn check_uses(tree: &SyntaxTree, names: &Names) -> usize {
        let source = tree.source();
        let written = written_parts(tree);
        let mut unresolved = 0_usize;
        for node in nodes(tree) {
            if node.kind() != SyntaxKind::NameExpr {
                continue;
            }
            let resolution = names.resolution(node.id());
            if is_skipped(tree, node) {
                assert_eq!(resolution, None, "skipped in {source:?}");
                continue;
            }
            match resolution.unwrap() {
                Resolution::Declared(id) => {
                    let declaration = names.declaration(id).unwrap();
                    assert_eq!(
                        declaration.name.text(source),
                        node.text().trim(),
                        "the same name in {source:?}"
                    );
                }
                Resolution::Builtin(builtin) => {
                    assert_eq!(builtin.name, node.text().trim(), "the built-in's name");
                }
                Resolution::Unresolved => {
                    let in_part = written.iter().any(|part| {
                        let span = part.span();
                        span.start <= node.span().start && node.span().end <= span.end
                    });
                    if in_part {
                        assert!(chartscript_check::check(tree).has_errors(), "in {source:?}");
                    } else {
                        unresolved = unresolved.saturating_add(1);
                    }
                }
                _ => panic!("a new resolution"),
            }
        }
        unresolved
    }

    /// Checks the history of `source`: at most 100 errors, in source order, each within the
    /// source and with a message, each read at a `[…]` in source order, and the same twice.
    fn check_history_of(source: &str, tree: &SyntaxTree, names: &Names, types: &Types) {
        let history = check_history(tree, names, types);
        assert!(
            history.errors().len() <= MAX_ERRORS,
            "at most 100 in {source:?}"
        );
        assert!(
            history.more_errors() == 0 || history.errors().len() == MAX_ERRORS,
            "left out only past 100 in {source:?}"
        );
        assert!(
            history.errors().is_sorted_by_key(|error| error.span.start),
            "in source order in {source:?}"
        );
        for error in history.errors() {
            assert!(
                usize::try_from(error.span.end).unwrap() <= source.len(),
                "within {source:?}"
            );
            assert!(!error.message(source).to_string().is_empty(), "a message");
        }
        for read in history.reads() {
            let suffix = tree.node(read.suffix).unwrap();
            assert_eq!(
                suffix.kind(),
                SyntaxKind::IndexSuffix,
                "at a `[…]` in {source:?}"
            );
        }
        assert!(
            history.reads().is_sorted_by_key(|read| read.suffix),
            "reads in source order in {source:?}"
        );
        assert_eq!(
            check_history(tree, names, types),
            history,
            "the same twice for {source:?}"
        );
        check_constants_of(source, tree, names, types, &history);
    }

    /// Checks the constants of `source`, after its placement: at most 100 errors, in source
    /// order, each within the source and with a message, each value at an expression in node
    /// order, and the same twice.
    fn check_constants_of(
        source: &str,
        tree: &SyntaxTree,
        names: &Names,
        types: &Types,
        history: &History,
    ) {
        let placement = check_placement(tree, names, history);
        let constants = check_constants(tree, names, types, history, &placement);
        check_errors(source, constants.errors(), constants.more_errors());
        for value in constants.values() {
            assert!(
                tree.node(value.node).is_some(),
                "a value at a node in {source:?}"
            );
        }
        assert!(
            constants.values().is_sorted_by_key(|value| value.node),
            "values in node order in {source:?}"
        );
        assert_eq!(
            check_constants(tree, names, types, history, &placement),
            constants,
            "the same twice for {source:?}"
        );
    }

    /// At most 100 errors, some left out only past them, in source order, each within the source
    /// and with a message.
    fn check_errors(source: &str, errors: &[CheckError], more_errors: usize) {
        assert!(errors.len() <= MAX_ERRORS, "at most 100 in {source:?}");
        assert!(
            more_errors == 0 || errors.len() == MAX_ERRORS,
            "left out only past 100 in {source:?}"
        );
        assert!(
            errors.is_sorted_by_key(|error| error.span.start),
            "in source order in {source:?}"
        );
        for error in errors {
            assert!(
                usize::try_from(error.span.end).unwrap() <= source.len(),
                "within {source:?}"
            );
            assert!(!error.message(source).to_string().is_empty(), "a message");
        }
    }

    /// Checks the types of `source`: at most 100 errors, in source order, each within the source
    /// and with a message, and the same types twice. Then its history.
    fn check_types_of(source: &str, tree: &SyntaxTree, names: &Names) {
        let types = check_types(tree, names);
        assert!(
            types.errors().len() <= MAX_ERRORS,
            "at most 100 in {source:?}"
        );
        assert!(
            types.errors().is_sorted_by_key(|error| error.span.start),
            "in source order in {source:?}"
        );
        for error in types.errors() {
            assert!(
                usize::try_from(error.span.end).unwrap() <= source.len(),
                "within {source:?}"
            );
            assert!(!error.message(source).to_string().is_empty(), "a message");
        }
        let again = check_types(tree, names);
        assert_eq!(
            again.errors(),
            types.errors(),
            "the same twice for {source:?}"
        );
        let mut stack = vec![tree.root()];
        while let Some(node) = stack.pop() {
            stack.extend(node.children());
            if let Some(ty) = types.of_expression(node.id())
                && let TypeKind::Record(fields) = types.kind(ty)
            {
                assert!(
                    fields.is_sorted_by(|a, b| a.name() < b.name()),
                    "a record's fields sorted and all different in {source:?}"
                );
            }
        }
        check_history_of(source, tree, names, &types);
    }

    /// Checks every property of the names of `source`, and returns them.
    fn check(source: &str) -> Names {
        let tree = parse(source).unwrap();
        let names = resolve_names(&tree);
        check_types_of(source, &tree, &names);
        assert!(
            names.errors().len() <= MAX_ERRORS,
            "at most 100 in {source:?}"
        );
        assert!(
            names.errors().is_sorted_by_key(|error| error.span.start),
            "in source order in {source:?}"
        );
        for error in names.errors() {
            assert!(
                usize::try_from(error.span.end).unwrap() <= source.len(),
                "within {source:?}"
            );
            assert!(!error.message(source).to_string().is_empty(), "a message");
        }
        for (index, declaration) in names.declarations().iter().enumerate() {
            let id = names.declared_by(declaration.node).unwrap();
            assert_eq!(
                usize::try_from(id.get()).unwrap(),
                index,
                "declared by its node"
            );
            assert!(!declaration.name.text(source).is_empty(), "a name");
        }
        let unresolved = check_uses(&tree, &names);
        let name_errors = names
            .errors()
            .iter()
            .filter(|error| {
                matches!(
                    error.kind,
                    CheckErrorKind::UnknownName { .. }
                        | CheckErrorKind::Type(TypeError::InputDefaultNotWrittenOut)
                        | CheckErrorKind::UsedBeforeDeclaration { .. }
                        | CheckErrorKind::UsedInOwnDeclaration
                        | CheckErrorKind::FunctionReadsScriptValue { .. }
                        | CheckErrorKind::FunctionAssignsScriptValue { .. }
                )
            })
            .count();
        if names.more_errors() == 0 {
            assert!(
                name_errors >= unresolved,
                "an error for each name that resolves to nothing in {source:?}"
            );
        }
        names
    }

    // LANGUAGE.md §6: every valid script resolves, with an error for each name that's wrong, and
    // the same result every time.
    #[test]
    fn valid_scripts_resolve() {
        let mut uses = 0_usize;
        for source in valid_scripts() {
            let names = check(&source);
            let again = resolve_names(&parse(&source).unwrap());
            assert_eq!(again, names, "the same twice for {source:?}");
            uses += names.uses().len();
        }
        assert!(uses > 1_000, "{uses} names resolved");
    }

    /// The values that `node` prints or compares, which can't be records or lists (LANGUAGE.md §5 and §7).
    fn printed_or_compared(node: SyntaxNode<'_>) -> Vec<Expr<'_>> {
        if let Some(interpolation) = Interpolation::cast(node) {
            return interpolation.expr().into_iter().collect();
        }
        let Some(binary) = BinaryExpr::cast(node) else {
            return Vec::new();
        };
        let steps: Vec<BinaryStep<'_>> = binary.steps().collect();
        match steps.as_slice() {
            [step] if matches!(step.op(), Some(BinaryOp::Equal | BinaryOp::NotEqual)) => {
                binary.first().into_iter().chain(step.operand).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Whether `value` is a record or a list.
    fn is_record_or_list(types: &Types, value: Expr<'_>) -> bool {
        let ty = types.of_expression(value.syntax().id());
        ty.is_some_and(|found| matches!(types.kind(found), TypeKind::Record(_) | TypeKind::List(_)))
    }

    /// Whether an error says that a value's type can't be printed or compared.
    fn is_about_the_type(kind: &CheckErrorKind) -> bool {
        matches!(
            kind,
            CheckErrorKind::Type(
                TypeError::NotPrintable { .. }
                    | TypeError::NotComparable { .. }
                    | TypeError::SidesDiffer { .. }
            )
        )
    }

    // LANGUAGE.md §5: a value that's a record or a list in the end has an error where a script prints or compares it.
    #[test]
    fn no_record_is_printed_or_compared() {
        let mut found = 0_usize;
        for source in valid_scripts() {
            let tree = parse(&source).unwrap();
            let types = check_types(&tree, &resolve_names(&tree));
            if types.more_errors() > 0 {
                // Its error can be one of those that aren't kept.
                continue;
            }
            let wrong = nodes(&tree).into_iter().filter(|node| {
                let mut values = printed_or_compared(*node).into_iter();
                values.any(|value| is_record_or_list(&types, value))
            });
            for node in wrong {
                found = found.saturating_add(1);
                let span = node.span();
                let has_error = types.errors().iter().any(|error| {
                    let is_inside = span.start <= error.span.start && error.span.end <= span.end;
                    is_inside && is_about_the_type(&error.kind)
                });
                assert!(has_error, "no error for {:?} in {source:?}", node.text());
            }
        }
        assert!(found > 10, "{found} records and lists printed or compared");
    }

    // ADR 0015: a valid script broken anywhere never breaks the checker.
    #[test]
    fn broken_scripts_never_break_the_checker() {
        let mut random = Random(0x94d0_49bb_1331_11eb);
        for source in valid_scripts() {
            let tokens = chartscript_syntax::lex(&source).unwrap().tokens;
            for _ in 0..2 {
                let at = random.below(tokens.len());
                let span = tokens[at].span;
                let start = usize::try_from(span.start).unwrap();
                let end = usize::try_from(span.end).unwrap();
                let (before, after) = (source.get(..start).unwrap(), source.get(end..).unwrap());
                let token = source.get(start..).unwrap();
                let broken = match random.below(3) {
                    0 => format!("{before}{after}"),
                    1 => format!("{before}{} {token}", random.pick(SOUP)),
                    _ => format!("{before}{}{after}", random.pick(SOUP)),
                };
                check(&broken);
            }
        }
    }

    // ADR 0001: token soup never breaks the checker.
    #[test]
    fn soup_never_breaks_the_checker() {
        let mut random = Random(0x9e37_79b9_7f4a_7c15);
        for _ in 0..3_000 {
            let length = random.below(60);
            let source: String = (0..length).map(|_| random.pick(SOUP)).collect();
            check(&source);
        }
    }
}
