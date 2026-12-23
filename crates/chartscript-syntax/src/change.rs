//! The rules that language versions changed (ADR 0016, "In the compiler").

use crate::version_line::LanguageVersion;

/// A rule that a language version changed.
///
/// It has no variants yet, because version 1 is the only version. Added and removed words aren't
/// listed here: each keyword in `KEYWORDS` (`token.rs`) and each built-in in `BUILTINS`
/// (`chartscript-check`) has its own `since` and `until`.
///
/// To change a rule in version N:
///
/// 1. If N is new, add `LanguageVersion::VN` and set [`LanguageVersion::NEWEST`] to it. (`V2` and
///    `V3` exist for the tests: remove the `#[cfg(test)]` and make the constant `pub`.)
/// 2. Add a variant named after the new rule, with a doc comment that gives the rule before and
///    after and links its ADR.
/// 3. Give it version N in `Change::since`, which doesn't compile until every variant has one.
/// 4. Where the rule is applied, ask [`version.has(Change::X)`](LanguageVersion::has) and keep the
///    old rule for the versions without it. The version is
///    [`Lexed::rules_version`](crate::Lexed::rules_version) in the parser and
///    [`SyntaxTree::rules_version`](crate::SyntaxTree::rules_version) in later passes.
///
/// Searching for `Change::` finds every changed rule, and searching for `LanguageVersion::V2` finds
/// the keywords and built-ins that version 2 added or removed. docs/CONTRIBUTING.md, "Changing the
/// language", has the steps for the docs and the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Change {
    /// Stands in for a rule changed in version 2, to test [`LanguageVersion::has`] while the
    /// language has no changes.
    #[cfg(test)]
    InVersion2,
}

impl Change {
    /// The version that brought the change.
    const fn since(self) -> LanguageVersion {
        match self {
            #[cfg(test)]
            Self::InVersion2 => LanguageVersion::V2,
        }
    }
}

impl LanguageVersion {
    /// Whether a script written for this version gets `change`: the version that brought it has
    /// it, and so does every later one.
    #[must_use]
    pub fn has(self, change: Change) -> bool {
        self >= change.since()
    }
}

#[cfg(test)]
mod tests {
    use super::Change;
    use crate::version_line::LanguageVersion;

    // ADR 0016, "What a version promises": a change is in the version that brought it and every
    // later one, and an older version keeps the rule it had.
    #[test]
    fn a_version_has_the_changes_up_to_it() {
        let change = Change::InVersion2;
        assert!(!LanguageVersion::V1.has(change), "the version before");
        assert!(
            LanguageVersion::V2.has(change),
            "the version that brought it"
        );
        assert!(LanguageVersion::V3.has(change), "the version after");
    }
}
