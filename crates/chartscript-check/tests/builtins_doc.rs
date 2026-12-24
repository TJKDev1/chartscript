//! The table of built-ins says what BUILTINS.md and LANGUAGE.md §10 say, so the docs and the
//! checker can't drift apart (CONTRIBUTING.md, "Code and the language docs never disagree").

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_check::builtins::{
        BUILTINS, Builtin, BuiltinKind, Constancy, DocFile, Gap, MAX_LENGTH, ParamType, Returns,
        Role, STRATEGY_OPTIONS, Scripts, TYPE_KEYWORDS, ValueType, builtin,
    };
    use chartscript_syntax::LanguageVersion;

    const BUILTINS_MD: &str = include_str!("../../../docs/BUILTINS.md");
    const LANGUAGE_MD: &str = include_str!("../../../docs/LANGUAGE.md");

    /// A built-in as the docs write it: its name, its section, and its kind as the way it's
    /// written shows.
    #[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Documented {
        name: String,
        section: u8,
        kind: &'static str,
    }

    /// The text of each `code span` in `text`.
    fn code_spans(text: &str) -> Vec<&str> {
        text.split('`').skip(1).step_by(2).collect()
    }

    /// The name a code span starts with, and whether it's written as a call or after `xs.`:
    /// `sma(src, length)` is `sma`, a call, and `xs.push(item)` is `push`, a method.
    fn name_in(span: &str) -> Option<(&str, bool, bool)> {
        let (method, rest) = match span.strip_prefix("xs.") {
            Some(after) => (true, after),
            None => (false, span),
        };
        let end = rest
            .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_'))
            .unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        let starts_with_letter = name.chars().next().is_some_and(|c| c.is_ascii_lowercase());
        starts_with_letter.then_some((name, after.starts_with('('), method))
    }

    /// Each line of BUILTINS.md with the number of the section it's in.
    fn lines_by_section() -> impl Iterator<Item = (u8, &'static str)> {
        let mut section = 0_u8;
        BUILTINS_MD.lines().filter_map(move |line| {
            if let Some(heading) = line.strip_prefix("## ") {
                section = heading.split('.').next().unwrap().parse().unwrap();
                return None;
            }
            Some((section, line))
        })
    }

    /// Every built-in in the first column of BUILTINS.md's tables from §3 on, with its section.
    /// The table in §1 lists parameters.
    fn documented() -> Vec<Documented> {
        let mut found = Vec::new();
        for (section, line) in lines_by_section().filter(|(section, _)| *section >= 3) {
            let Some(row) = line.strip_prefix('|') else {
                continue;
            };
            let first_column = row.split('|').next().unwrap();
            for span in code_spans(first_column) {
                let Some((name, call, method)) = name_in(span) else {
                    continue;
                };
                let kind = match (section, call, method) {
                    (3, _, _) => "constant",
                    (_, _, true) => "method",
                    (_, true, false) => "function",
                    (_, false, false) => "value",
                };
                found.push(Documented {
                    name: name.to_owned(),
                    section,
                    kind,
                });
            }
        }
        found
    }

    /// How a table entry's kind shows in the docs.
    fn written_as(kind: BuiltinKind) -> &'static str {
        match kind {
            BuiltinKind::Function => "function",
            BuiltinKind::Value => "value",
            BuiltinKind::Method => "method",
            BuiltinKind::Constant(_) | BuiltinKind::Reserved => "constant",
            _ => panic!("a new kind of built-in"),
        }
    }

    // BUILTINS.md: the table has every built-in in the docs' tables, in its section, of the kind
    // the docs write, and no other. Two names are in the docs' prose instead: `live`, which
    // BUILTINS.md §3 reserves for the host, and `record`, in LANGUAGE.md §7.
    #[test]
    fn the_table_matches_builtins_md() {
        let mut expected = documented();
        expected.push(Documented {
            name: String::from("live"),
            section: 3,
            kind: "constant",
        });
        expected.sort();
        let mut table: Vec<Documented> = BUILTINS
            .iter()
            .filter(|entry| entry.doc.file == DocFile::Builtins)
            .map(|entry| Documented {
                name: entry.name.to_owned(),
                section: entry.doc.section,
                kind: written_as(entry.kind),
            })
            .collect();
        table.sort();
        assert_eq!(table, expected, "the table and BUILTINS.md");
        assert!(table.len() > 100, "{} built-ins", table.len());
        assert!(
            BUILTINS_MD.contains("`live` is reserved for the host"),
            "BUILTINS.md reserves `live`"
        );
    }

    // LANGUAGE.md §7: `record` makes a record (ADR 0007).
    #[test]
    fn record_is_in_language_md() {
        let record = builtin("record", LanguageVersion::V1).unwrap();
        assert_eq!(record.doc.to_string(), "LANGUAGE.md §7", "its section");
        assert!(
            LANGUAGE_MD.contains("`record(name: value, …)` makes a record"),
            "LANGUAGE.md §7 describes it"
        );
    }

    // LANGUAGE.md §10: every name in its table of groups is a built-in.
    #[test]
    fn every_name_in_language_md_section_10_is_built_in() {
        let start = LANGUAGE_MD.find("## 10. Built-ins").unwrap();
        let end = LANGUAGE_MD.find("## 11. Strategies").unwrap();
        let mut names = Vec::new();
        // The groups are the section's first table; the table of errors for constants follows.
        let table = LANGUAGE_MD
            .get(start..end)
            .unwrap()
            .lines()
            .skip_while(|line| !line.starts_with('|'))
            .take_while(|line| line.starts_with('|'));
        for line in table {
            let Some(row) = line.strip_prefix('|') else {
                continue;
            };
            let Some(second_column) = row.split('|').nth(1) else {
                continue;
            };
            names.extend(
                code_spans(second_column)
                    .into_iter()
                    .filter_map(name_in)
                    .map(|(name, _, _)| name),
            );
        }
        assert!(names.len() > 90, "{} names", names.len());
        for name in names {
            assert!(
                builtin(name, LanguageVersion::V1).is_some(),
                "`{name}` is built in"
            );
        }
    }

    /// The names of the built-ins whose role `role` accepts, sorted.
    fn with_role(role: fn(Role) -> bool) -> Vec<&'static str> {
        let mut names: Vec<&str> = BUILTINS
            .iter()
            .filter(|entry| role(entry.role))
            .map(|entry| entry.name)
            .collect();
        names.sort_unstable();
        names
    }

    /// The names in BUILTINS.md's tables in `sections`, sorted.
    fn documented_in(sections: core::ops::RangeInclusive<u8>) -> Vec<String> {
        let mut names: Vec<String> = documented()
            .into_iter()
            .filter(|entry| sections.contains(&entry.section))
            .map(|entry| entry.name)
            .collect();
        names.sort_unstable();
        names
    }

    /// The names in the second column of the row of LANGUAGE.md §10's table that starts `group`.
    fn language_group(group: &str) -> Vec<&'static str> {
        let row = LANGUAGE_MD
            .lines()
            .find(|line| line.starts_with(&format!("| {group} |")))
            .unwrap();
        let mut names: Vec<&str> = code_spans(row.split('|').nth(2).unwrap())
            .into_iter()
            .filter_map(name_in)
            .map(|(name, _, _)| name)
            .collect();
        names.sort_unstable();
        names
    }

    // BUILTINS.md §2: `heikin_ashi` and every built-in of §6 to §10 but `tr` keep state, and no
    // other. Each row of §6 to §9 that says `Plain` is `tr`'s.
    #[test]
    fn stateful_builtins_match_builtins_md() {
        assert!(
            BUILTINS_MD.contains(
                "`heikin_ashi` and every built-in in §6 to §10 except `tr()` keep values from bar"
            ),
            "BUILTINS.md §2 lists the stateful built-ins"
        );
        let heikin_ashi = rows()
            .into_iter()
            .find(|(first, _)| first.contains("`heikin_ashi()`"))
            .unwrap();
        assert!(heikin_ashi.1.ends_with("Stateful |"), "its row says so");
        let mut expected = documented_in(6..=10);
        expected.retain(|name| name != "tr");
        expected.push(String::from("heikin_ashi"));
        expected.sort_unstable();
        assert_eq!(
            with_role(|role| role == Role::Stateful),
            expected,
            "the stateful built-ins"
        );
        let plain: Vec<String> = rows()
            .into_iter()
            .filter(|(_, row)| row.contains("| Plain |"))
            .map(|(first, _)| first)
            .collect();
        assert_eq!(plain, [" `tr()` "], "the one plain row of §6 to §10");
    }

    // BUILTINS.md §14 and §15: the built-ins for strategies only are those of §14's rows that end
    // "Strategies only" and all of §15's, whose section says "Only in strategies.", and no other.
    #[test]
    fn strategy_only_builtins_match_builtins_md() {
        let mut expected: Vec<String> = lines_by_section()
            .filter(|(section, line)| *section == 14 && line.ends_with(". Strategies only |"))
            .filter_map(|(_, line)| {
                let first_column = line.strip_prefix('|')?.split('|').next()?;
                let (name, _, _) = name_in(code_spans(first_column).first()?)?;
                Some(name.to_owned())
            })
            .collect();
        assert_eq!(expected, ["enter", "exit", "cancel"], "BUILTINS.md §14");
        let section_15: Vec<&str> = lines_by_section()
            .filter(|(section, line)| *section == 15 && !line.is_empty())
            .map(|(_, line)| line)
            .collect();
        assert_eq!(
            section_15.first(),
            Some(&"Only in strategies."),
            "§15 says so"
        );
        expected.extend(documented_in(15..=15));
        expected.sort_unstable();
        let mut marked: Vec<&str> = BUILTINS
            .iter()
            .filter(|entry| entry.scripts == Scripts::StrategiesOnly)
            .map(|entry| entry.name)
            .collect();
        marked.sort_unstable();
        assert_eq!(marked, expected, "the built-ins for strategies only");
    }

    // BUILTINS.md §13 and §14, LANGUAGE.md §10: the outputs and the effects.
    #[test]
    fn outputs_and_effects_match_the_docs() {
        let outputs = with_role(|role| matches!(role, Role::Output(_)));
        assert_eq!(outputs, documented_in(13..=13), "BUILTINS.md §13");
        assert_eq!(outputs, language_group("Output"), "LANGUAGE.md §10");
        let effects = with_role(|role| role == Role::Effect);
        assert_eq!(effects, documented_in(14..=14), "BUILTINS.md §14");
        assert_eq!(effects, language_group("Effects"), "LANGUAGE.md §10");
        // BUILTINS.md §13: a `plot` draws a gap where its value is `na`, a `marker` only where
        // its condition holds, and a colour of `na` leaves a gap.
        let gaps = [
            ("plot", Gap::NaValue),
            ("marker", Gap::Condition),
            ("fill", Gap::NaColor),
            ("paint_candles", Gap::NaColor),
            ("paint_background", Gap::NaColor),
            ("hline", Gap::None),
            ("show", Gap::None),
        ];
        for (name, gap) in gaps {
            let entry = builtin(name, LanguageVersion::V1).unwrap();
            assert_eq!(entry.role, Role::Output(gap), "`{name}`");
        }
    }

    /// The rows of BUILTINS.md's tables of built-ins, from §3 on, as their first column and the
    /// whole row.
    fn rows() -> Vec<(String, String)> {
        lines_by_section()
            .filter(|(section, _)| *section >= 3)
            .filter_map(|(_, line)| {
                let row = line.strip_prefix('|')?;
                let first = row.split('|').next()?;
                Some((first.to_owned(), line.to_owned()))
            })
            .collect()
    }

    // BUILTINS.md: each function's and list method's signature is the one the docs write, and
    // the docs' row names the fields of each record it gives.
    #[test]
    fn signatures_match_builtins_md() {
        let rows = rows();
        let mut checked = 0_usize;
        for entry in BUILTINS
            .iter()
            .filter(|entry| entry.doc.file == DocFile::Builtins)
        {
            let (Some(signature), BuiltinKind::Function | BuiltinKind::Method) =
                (entry.signature, entry.kind)
            else {
                continue;
            };
            let prefix = if entry.kind == BuiltinKind::Method {
                "xs."
            } else {
                ""
            };
            let written = format!("{prefix}{}{}", entry.name, signature.params_text());
            let found = rows
                .iter()
                .find(|(first, _)| code_spans(first).contains(&written.as_str()))
                .map(|(_, row)| row);
            let Some(row) = found else {
                panic!("BUILTINS.md writes `{written}`");
            };
            // `intrabars` gives "records with the same fields" as `bars`.
            let fields = match signature.returns {
                Returns::Record(fields) => fields,
                Returns::ListOfRecords(fields) => {
                    let bars = builtin("bars", LanguageVersion::V1).unwrap().signature;
                    assert_eq!(
                        bars.unwrap().returns,
                        Returns::Record(fields),
                        "{written} gives records like `bars`"
                    );
                    &[]
                }
                Returns::Nothing
                | Returns::Value(_)
                | Returns::SameAsArgument(_)
                | Returns::NewList
                | Returns::NewRecord
                | Returns::Item
                | _ => &[],
            };
            for (field, _) in fields {
                assert!(
                    row.contains(&format!("`{field}`")),
                    "{written} gives `{field}`"
                );
            }
            checked += 1;
        }
        assert!(checked > 70, "{checked} signatures");
    }

    // BUILTINS.md §4 and §15: each value has the type its row gives.
    #[test]
    fn values_match_builtins_md() {
        let rows = rows();
        for entry in BUILTINS
            .iter()
            .filter(|entry| entry.kind == BuiltinKind::Value)
        {
            let row = rows
                .iter()
                .find(|(first, _)| code_spans(first).contains(&entry.name))
                .map(|(_, row)| row.clone())
                .unwrap();
            let written = row.split('|').nth(2).unwrap().trim().to_owned();
            let ty = match entry.signature.unwrap().returns {
                Returns::Value(ValueType::Number) => "number",
                Returns::Value(ValueType::Bool) => "bool",
                Returns::Record(fields) => {
                    for (field, _) in fields {
                        assert!(
                            row.contains(&format!("`{field}`")),
                            "`{}.{field}`",
                            entry.name
                        );
                    }
                    "record"
                }
                Returns::Nothing
                | Returns::Value(_)
                | Returns::ListOfRecords(_)
                | Returns::SameAsArgument(_)
                | Returns::NewList
                | Returns::NewRecord
                | Returns::Item
                | _ => panic!("a new kind of value"),
            };
            assert_eq!(written, ty, "the type of `{}`", entry.name);
        }
    }

    // LANGUAGE.md §2 and §11: a strategy's header takes the options they name.
    #[test]
    fn strategy_options_match_language_md() {
        for param in STRATEGY_OPTIONS.params {
            assert!(
                LANGUAGE_MD.contains(&format!("`{}:`", param.name))
                    || LANGUAGE_MD.contains(&format!("`{}: n`", param.name)),
                "LANGUAGE.md names `{}:`",
                param.name
            );
        }
    }

    /// What BUILTINS.md §1's table says each parameter takes: by its name, and as `f(a, b)` for
    /// the parameters of one function.
    fn documented_params() -> Vec<(String, String)> {
        let mut found = Vec::new();
        for (_, line) in lines_by_section().filter(|(section, _)| *section == 1) {
            let mut cells = line.split('|').skip(1);
            let (Some(names), Some(cell)) = (cells.next(), cells.next()) else {
                continue;
            };
            let takes = cell.trim();
            for span in code_spans(names) {
                found.extend(param_names(span).map(|name| (name, takes.to_owned())));
            }
        }
        found
    }

    /// The names a code span in BUILTINS.md §1's table stands for: `size`, or `mix(a)` and
    /// `mix(b)` for `mix(a, b)`.
    fn param_names(span: &str) -> impl Iterator<Item = String> + '_ {
        let (function, params) = span.split_once('(').unwrap_or(("", span));
        params.trim_end_matches(')').split(", ").map(move |param| {
            if function.is_empty() {
                param.to_owned()
            } else {
                format!("{function}({param})")
            }
        })
    }

    /// A type's keyword in backticks, as BUILTINS.md §1 writes it: `` `number` ``.
    fn keyword(ty: ValueType) -> String {
        let (name, _) = TYPE_KEYWORDS
            .iter()
            .find(|(_, known)| *known == ty)
            .unwrap();
        format!("`{name}`")
    }

    /// What a parameter takes, as BUILTINS.md §1 writes it.
    fn written_param(ty: ParamType) -> String {
        let one_of = |words: Vec<String>| match words.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
            None => String::new(),
        };
        match ty {
            ParamType::Value(value) => keyword(value),
            ParamType::OneOf(types) => one_of(types.iter().map(|one| keyword(*one)).collect()),
            ParamType::Series => String::from("any type that has a history"),
            ParamType::Constant(names) => {
                let words = names.iter().map(|name| format!("`{name}`")).collect();
                format!("{}, written as itself", one_of(words))
            }
            ParamType::Item => String::from("the type of the list's items"),
            _ => panic!("a new kind of parameter"),
        }
    }

    // BUILTINS.md §1: each parameter takes what the table of parameters says.
    #[test]
    fn param_types_match_builtins_md() {
        let documented = documented_params();
        let takes = |key: &str| {
            documented
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, takes)| takes.clone())
        };
        let mut checked = 0_usize;
        for entry in BUILTINS
            .iter()
            .filter(|entry| entry.doc.file == DocFile::Builtins)
        {
            let Some(signature) = entry.signature else {
                continue;
            };
            for param in signature.params {
                let own = format!("{}({})", entry.name, param.name);
                let written = takes(&own).or_else(|| takes(param.name));
                assert_eq!(written, Some(written_param(param.ty)), "what `{own}` takes");
                checked += 1;
            }
        }
        assert!(checked > 150, "{checked} parameters");
    }

    /// The word a row of BUILTINS.md starts the result of `entry` with, or `None` for a built-in
    /// that gives no value.
    fn written_result(entry: &Builtin) -> Option<String> {
        let word = match entry.signature.unwrap().returns {
            Returns::Nothing => return None,
            Returns::Value(ValueType::Number) => "number",
            Returns::Value(ValueType::Bool) => "bool",
            Returns::Value(ValueType::Color) => "colour",
            Returns::Value(ValueType::Symbol) => "symbol",
            Returns::Record(_) => "record",
            Returns::ListOfRecords(_) => "list of records",
            Returns::NewList => "new list",
            Returns::Item => "item",
            Returns::SameAsArgument(index) => {
                let param = entry.signature.unwrap().params[index].name;
                return Some(format!("`{param}`"));
            }
            Returns::Value(_) | Returns::NewRecord | _ => {
                panic!("`{}` gives a new kind of result", entry.name)
            }
        };
        Some(String::from(word))
    }

    /// The text of section `number` of BUILTINS.md.
    fn section_text(number: u8) -> String {
        lines_by_section()
            .filter(|(section, _)| *section == number)
            .map(|(_, line)| line)
            .collect::<Vec<_>>()
            .join("\n")
    }

    // BUILTINS.md: each function's and method's row starts its result with the type it gives,
    // as in "Number: …" or "A record …", or its section says what they all give: a number in
    // §6, a bool in §10, and no value for the outputs, effects and the list methods that change
    // a list.
    #[test]
    fn results_match_builtins_md() {
        let rows = rows();
        let mut checked = 0_usize;
        for entry in BUILTINS.iter().filter(|entry| {
            entry.doc.file == DocFile::Builtins
                && matches!(entry.kind, BuiltinKind::Function | BuiltinKind::Method)
        }) {
            let section = section_text(entry.doc.section);
            let says = |text: &str| section.contains(text);
            let result = written_result(entry);
            let by_section = match (entry.doc.section, result.as_deref()) {
                (6, Some("number")) => says("Each gives a number."),
                (10, Some("bool")) => says("Each gives a bool"),
                (13 | 14, None) => says("Each gives no value."),
                (12, None) => says(&format!("`{}`", entry.name)) && says("give no value"),
                _ => false,
            };
            if by_section {
                checked += 1;
                continue;
            }
            let prefix = if entry.kind == BuiltinKind::Method {
                "xs."
            } else {
                ""
            };
            let name = format!("{prefix}{}(", entry.name);
            let (_, row) = rows
                .iter()
                .find(|(first, _)| code_spans(first).iter().any(|span| span.starts_with(&name)))
                .unwrap();
            let word = result
                .unwrap_or_else(|| panic!("§{} says `{name}` gives no value", entry.doc.section));
            let starts = row.split('|').skip(2).any(|cell| {
                let lower = cell.trim().to_lowercase();
                let bare = ["a ", "the "]
                    .iter()
                    .find_map(|article| lower.strip_prefix(article))
                    .unwrap_or(&lower);
                bare.starts_with(&word)
            });
            assert!(starts, "the row of `{name}` starts with {word}: {row}");
            checked += 1;
        }
        assert!(checked > 70, "{checked} results");
    }

    #[test]
    fn names_in_code_spans() {
        assert_eq!(
            name_in("sma(src, length)"),
            Some(("sma", true, false)),
            "a call"
        );
        assert_eq!(
            name_in("xs.push(item)"),
            Some(("push", true, true)),
            "a method"
        );
        assert_eq!(name_in("close"), Some(("close", false, false)), "a value");
        assert_eq!(name_in("Name"), None, "a heading");
        assert_eq!(name_in("25%"), None, "a literal");
        assert_eq!(code_spans("a `b` c `d(e)`"), ["b", "d(e)"], "the spans");
    }

    /// A parameter that BUILTINS.md §2's table of constant parameters names, and what it takes.
    #[derive(Debug)]
    struct ConstantRow {
        /// The built-in, for a parameter written `hma`'s `length` or `offset` of `plot`; `None`
        /// for every built-in's parameter of that name.
        builtin: Option<String>,
        param: String,
        takes: String,
    }

    /// The rows of BUILTINS.md §2's table of constant parameters, one per parameter named.
    fn constant_rows() -> Vec<ConstantRow> {
        let mut rows = Vec::new();
        let table = BUILTINS_MD
            .lines()
            .skip_while(|line| !line.starts_with("| Parameter | Takes |"))
            .skip(2)
            .take_while(|line| line.starts_with('|'));
        for line in table {
            let mut columns = line.trim_matches('|').split('|');
            let (names, takes) = (columns.next().unwrap(), columns.next().unwrap().trim());
            let spans = code_spans(names);
            if let Some((param, builtins)) = names.split_once(" of ") {
                // `offset` of `plot`, `marker` and `label`.
                for builtin in code_spans(builtins) {
                    rows.push(ConstantRow {
                        builtin: Some(builtin.to_owned()),
                        param: code_spans(param)[0].to_owned(),
                        takes: takes.to_owned(),
                    });
                }
                continue;
            }
            // `hma`'s `length`, or `length` on its own: each span, and the text after it.
            let pieces: Vec<&str> = names.split('`').collect();
            let after_each = pieces.iter().skip(2).step_by(2);
            let mut owner = None;
            for (span, after) in spans.iter().zip(after_each) {
                if after.starts_with("'s") {
                    owner = Some((*span).to_owned());
                    continue;
                }
                rows.push(ConstantRow {
                    builtin: owner.take(),
                    param: (*span).to_owned(),
                    takes: takes.to_owned(),
                });
            }
        }
        rows
    }

    /// What a parameter with `constancy` takes, as BUILTINS.md §2's table writes it.
    fn written_constancy(constancy: Constancy) -> Option<String> {
        assert_eq!(MAX_LENGTH, 10_000, "the table writes 10,000");
        match constancy {
            Constancy::Varies => None,
            Constancy::Length { from } => Some(format!("A whole number from {from} to 10,000")),
            Constancy::Offset => Some(String::from("A whole number")),
            Constancy::Constant => Some(String::from("A constant, not `na`")),
            Constancy::Share => Some(String::from("A constant from 0% to 100%")),
            Constancy::LiteralOrInput => Some(String::from(
                "A literal or an input, nothing worked out from it (§11)",
            )),
            Constancy::Place => Some(String::from(
                "Any number; a constant one is a whole number, 0 or more (§12)",
            )),
            Constancy::Opacity => Some(String::from(
                "Any fraction; a constant one is from 0% to 100% (§13)",
            )),
            Constancy::Title => Some(String::from(
                "A text written out, without a `{…}`, that no other output has (§13)",
            )),
            _ => panic!("a new constancy"),
        }
    }

    // BUILTINS.md §2: each parameter takes what the table of constant parameters says, and the
    // table names no parameter that isn't one.
    #[test]
    fn constant_parameters_match_builtins_md() {
        let rows = constant_rows();
        assert!(rows.len() > 25, "{rows:?}");
        let mut used = vec![false; rows.len()];
        for entry in BUILTINS {
            let Some(signature) = entry.signature else {
                continue;
            };
            for param in signature.params {
                let own = rows.iter().position(|row| {
                    row.builtin.as_deref() == Some(entry.name) && row.param == param.name
                });
                let any = rows
                    .iter()
                    .position(|row| row.builtin.is_none() && row.param == param.name);
                let found = own.or(any);
                if let Some(at) = found {
                    used[at] = true;
                    // The constants pass checks a value against the one type it takes.
                    assert!(
                        matches!(param.ty, ParamType::Value(_)),
                        "`{}`'s `{}` takes one type",
                        entry.name,
                        param.name
                    );
                }
                assert_eq!(
                    found.map(|at| rows[at].takes.clone()),
                    written_constancy(param.constancy),
                    "`{}`'s `{}`",
                    entry.name,
                    param.name
                );
            }
        }
        for (row, was_used) in rows.iter().zip(used) {
            assert!(was_used, "{row:?} is a built-in's parameter");
        }
    }
}
