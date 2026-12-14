//! The table of built-ins says what BUILTINS.md and LANGUAGE.md §10 say, so the docs and the
//! checker can't drift apart (CONTRIBUTING.md, "Code and the language docs never disagree").

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_check::builtins::{
        BUILTINS, BuiltinKind, DocFile, Returns, STRATEGY_OPTIONS, ValueType, builtin,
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

    /// Every built-in in the first column of BUILTINS.md's tables, with its section.
    fn documented() -> Vec<Documented> {
        let mut found = Vec::new();
        let mut section = 0_u8;
        for line in BUILTINS_MD.lines() {
            if let Some(heading) = line.strip_prefix("## ") {
                section = heading.split('.').next().unwrap().parse().unwrap();
                continue;
            }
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
        for line in LANGUAGE_MD.get(start..end).unwrap().lines() {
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

    /// The rows of BUILTINS.md's tables, as their first column and the whole row.
    fn rows() -> Vec<(String, String)> {
        BUILTINS_MD
            .lines()
            .filter_map(|line| {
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
                Returns::ListOf(fields) => {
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
                | Returns::SameAs(_)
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
                | Returns::ListOf(_)
                | Returns::SameAs(_)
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
}
