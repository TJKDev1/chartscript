//! The table of built-ins says what BUILTINS.md and LANGUAGE.md §10 say, so the docs and the
//! checker can't drift apart (CONTRIBUTING.md, "Code and the language docs never disagree").

// Clippy's `tests_outside_test_module` wants tests in a `#[cfg(test)]` module, and inside it the
// helpers may use `unwrap`, `panic!` and indexing, as clippy.toml allows in tests.
#[cfg(test)]
mod tests {
    use chartscript_check::builtins::{BUILTINS, BuiltinKind, DocFile, builtin};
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
