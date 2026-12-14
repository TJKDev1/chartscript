//! The built-in names: every function, value, constant and list method in BUILTINS.md, with the
//! language version each appeared in (ADR 0016, "In the compiler").
//!
//! [`BUILTINS`] is the one list the checker reads. A test holds it to BUILTINS.md's tables and to
//! LANGUAGE.md §10, so the two can't drift apart. Later checks extend each entry with what they
//! need, such as a function's signature (#15).

use core::fmt;

use chartscript_syntax::LanguageVersion;

/// A built-in name and where the docs describe it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Builtin {
    /// The name, as a script writes it.
    pub name: &'static str,
    /// What the name is.
    pub kind: BuiltinKind,
    /// The section of the docs that describes it, which errors cite.
    pub doc: DocSection,
    /// The first language version that has it.
    pub since: LanguageVersion,
    /// The first language version without it, if a version removed it.
    pub until: Option<LanguageVersion>,
}

impl Builtin {
    /// Whether a script written for `version` has this built-in.
    #[must_use]
    pub fn is_in(&self, version: LanguageVersion) -> bool {
        match self.until {
            Some(until) => (self.since..until).contains(&version),
            None => (self.since..).contains(&version),
        }
    }

    /// Whether a script may declare a name of its own with this name.
    ///
    /// Built-in functions and values can't be declared again (LANGUAGE.md §4), and neither can the
    /// reserved names. A constant can, as long as the value isn't of the constant's type, which
    /// the type checker decides (ADR 0004). A list method is a name only after `.`, so it takes
    /// no name away from a script.
    #[must_use]
    pub const fn can_be_declared(&self) -> bool {
        match self.kind {
            BuiltinKind::Function | BuiltinKind::Value | BuiltinKind::Reserved => false,
            BuiltinKind::Constant(_) | BuiltinKind::Method => true,
        }
    }

    /// Whether the name means this built-in on its own, outside a field or a method call.
    #[must_use]
    pub const fn is_bare_name(&self) -> bool {
        match self.kind {
            BuiltinKind::Function
            | BuiltinKind::Value
            | BuiltinKind::Reserved
            | BuiltinKind::Constant(_) => true,
            BuiltinKind::Method => false,
        }
    }
}

/// What a [`Builtin`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum BuiltinKind {
    /// A function, called as `rsi(close, 14)`.
    Function,
    /// A value such as the bar's `close`, or a strategy's `position`.
    Value,
    /// A constant of one of the types in BUILTINS.md §3, such as `up` or `dashed`.
    Constant(ConstantType),
    /// A list method, called after `.` as in `pivots.push(high)`.
    Method,
    /// A name kept for one use: `all`, only in `exit(all)`, and `live`, the host's colour.
    Reserved,
}

/// The type of a constant in BUILTINS.md §3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ConstantType {
    /// A theme role, such as `up`.
    Color,
    /// How a line is drawn, such as `dashed`.
    Dash,
    /// How a plot is drawn, such as `histogram`.
    Kind,
    /// How a marker is drawn, such as `circle`.
    Shape,
    /// Where a marker sits: `above` or `below`.
    Place,
    /// `long`, `short` or `flat`.
    Side,
}

/// A section of the language docs, such as BUILTINS.md §7.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct DocSection {
    /// The file.
    pub file: DocFile,
    /// The section's number.
    pub section: u8,
}

/// A file of the language docs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DocFile {
    /// LANGUAGE.md.
    Language,
    /// BUILTINS.md.
    Builtins,
}

/// Writes the section as `BUILTINS.md §7`.
impl fmt::Display for DocSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = match self.file {
            DocFile::Language => "LANGUAGE.md",
            DocFile::Builtins => "BUILTINS.md",
        };
        write!(f, "{file} §{}", self.section)
    }
}

/// The built-in named `name` in a script written for `version`, if there is one.
#[must_use]
pub fn builtin(name: &str, version: LanguageVersion) -> Option<&'static Builtin> {
    BUILTINS
        .iter()
        .find(|builtin| builtin.name == name && builtin.is_in(version))
}

/// An entry from version 1 on, documented in BUILTINS.md §`section`.
const fn v1(name: &'static str, kind: BuiltinKind, section: u8) -> Builtin {
    Builtin {
        name,
        kind,
        doc: DocSection {
            file: DocFile::Builtins,
            section,
        },
        since: LanguageVersion::V1,
        until: None,
    }
}

const FUNCTION: BuiltinKind = BuiltinKind::Function;
const VALUE: BuiltinKind = BuiltinKind::Value;
const METHOD: BuiltinKind = BuiltinKind::Method;
const RESERVED: BuiltinKind = BuiltinKind::Reserved;
const COLOR: BuiltinKind = BuiltinKind::Constant(ConstantType::Color);
const DASH: BuiltinKind = BuiltinKind::Constant(ConstantType::Dash);
const PLOT_KIND: BuiltinKind = BuiltinKind::Constant(ConstantType::Kind);
const SHAPE: BuiltinKind = BuiltinKind::Constant(ConstantType::Shape);
const PLACE: BuiltinKind = BuiltinKind::Constant(ConstantType::Place);
const SIDE: BuiltinKind = BuiltinKind::Constant(ConstantType::Side);

/// Every built-in name, in the order of BUILTINS.md. The names are all different.
///
/// `record` is the one built-in BUILTINS.md doesn't list: LANGUAGE.md §7 describes it
/// (ADR 0007).
pub const BUILTINS: &[Builtin] = &[
    // §3. Constants.
    v1("up", COLOR, 3),
    v1("down", COLOR, 3),
    v1("accent", COLOR, 3),
    v1("muted", COLOR, 3),
    v1("warning", COLOR, 3),
    v1("paper", COLOR, 3),
    v1("live", RESERVED, 3),
    v1("solid", DASH, 3),
    v1("dashed", DASH, 3),
    v1("dotted", DASH, 3),
    v1("line", PLOT_KIND, 3),
    v1("histogram", PLOT_KIND, 3),
    v1("area", PLOT_KIND, 3),
    v1("dots", PLOT_KIND, 3),
    v1("steps", PLOT_KIND, 3),
    v1("circle", SHAPE, 3),
    v1("square", SHAPE, 3),
    v1("diamond", SHAPE, 3),
    v1("plus", SHAPE, 3),
    v1("triangle_up", SHAPE, 3),
    v1("triangle_down", SHAPE, 3),
    v1("arrow_up", SHAPE, 3),
    v1("arrow_down", SHAPE, 3),
    v1("above", PLACE, 3),
    v1("below", PLACE, 3),
    v1("long", SIDE, 3),
    v1("short", SIDE, 3),
    v1("flat", SIDE, 3),
    v1("all", RESERVED, 3),
    // §4. The bar.
    v1("open", VALUE, 4),
    v1("high", VALUE, 4),
    v1("low", VALUE, 4),
    v1("close", VALUE, 4),
    v1("volume", VALUE, 4),
    v1("hl2", VALUE, 4),
    v1("hlc3", VALUE, 4),
    v1("ohlc4", VALUE, 4),
    v1("time", VALUE, 4),
    v1("bar_index", VALUE, 4),
    v1("is_closed", VALUE, 4),
    v1("heikin_ashi", FUNCTION, 4),
    // §5. Maths, and colours.
    v1("abs", FUNCTION, 5),
    v1("min", FUNCTION, 5),
    v1("max", FUNCTION, 5),
    v1("round", FUNCTION, 5),
    v1("floor", FUNCTION, 5),
    v1("ceil", FUNCTION, 5),
    v1("sqrt", FUNCTION, 5),
    v1("pow", FUNCTION, 5),
    v1("log", FUNCTION, 5),
    v1("exp", FUNCTION, 5),
    v1("clamp", FUNCTION, 5),
    v1("fade", FUNCTION, 5),
    v1("mix", FUNCTION, 5),
    // §6. Averages.
    v1("sma", FUNCTION, 6),
    v1("ema", FUNCTION, 6),
    v1("rma", FUNCTION, 6),
    v1("wma", FUNCTION, 6),
    v1("vwma", FUNCTION, 6),
    v1("hma", FUNCTION, 6),
    v1("vwap", FUNCTION, 6),
    // §7. Oscillators.
    v1("rsi", FUNCTION, 7),
    v1("stoch", FUNCTION, 7),
    v1("macd", FUNCTION, 7),
    v1("cci", FUNCTION, 7),
    v1("mfi", FUNCTION, 7),
    v1("roc", FUNCTION, 7),
    // §8. Trend and volatility.
    v1("tr", FUNCTION, 8),
    v1("atr", FUNCTION, 8),
    v1("stdev", FUNCTION, 8),
    v1("bbands", FUNCTION, 8),
    v1("keltner", FUNCTION, 8),
    v1("donchian", FUNCTION, 8),
    v1("adx", FUNCTION, 8),
    v1("supertrend", FUNCTION, 8),
    v1("ichimoku", FUNCTION, 8),
    // §9. Windows.
    v1("highest", FUNCTION, 9),
    v1("lowest", FUNCTION, 9),
    v1("sum", FUNCTION, 9),
    v1("change", FUNCTION, 9),
    v1("linreg", FUNCTION, 9),
    v1("bars_since", FUNCTION, 9),
    v1("value_when", FUNCTION, 9),
    // §10. Events.
    v1("crossover", FUNCTION, 10),
    v1("crossunder", FUNCTION, 10),
    v1("cross", FUNCTION, 10),
    v1("rising", FUNCTION, 10),
    v1("falling", FUNCTION, 10),
    v1("pivot_high", FUNCTION, 10),
    v1("pivot_low", FUNCTION, 10),
    // §11. Other timeframes and markets.
    v1("bars", FUNCTION, 11),
    v1("new_bar", FUNCTION, 11),
    v1("intrabars", FUNCTION, 11),
    v1("intrabar_delta", FUNCTION, 11),
    v1("intrabar_high_time", FUNCTION, 11),
    v1("symbol", FUNCTION, 11),
    // §12. Lists.
    v1("list", FUNCTION, 12),
    v1("push", METHOD, 12),
    v1("at", METHOD, 12),
    v1("set", METHOD, 12),
    v1("remove", METHOD, 12),
    v1("size", METHOD, 12),
    v1("clear", METHOD, 12),
    // §13. Output.
    v1("plot", FUNCTION, 13),
    v1("hline", FUNCTION, 13),
    v1("marker", FUNCTION, 13),
    v1("fill", FUNCTION, 13),
    v1("paint_candles", FUNCTION, 13),
    v1("paint_background", FUNCTION, 13),
    v1("show", FUNCTION, 13),
    // §14. Effects.
    v1("alert", FUNCTION, 14),
    v1("label", FUNCTION, 14),
    v1("segment", FUNCTION, 14),
    v1("box", FUNCTION, 14),
    v1("enter", FUNCTION, 14),
    v1("exit", FUNCTION, 14),
    v1("cancel", FUNCTION, 14),
    // §15. Strategy values.
    v1("position", VALUE, 15),
    v1("equity", VALUE, 15),
    // LANGUAGE.md §7: records (ADR 0007).
    Builtin {
        name: "record",
        kind: FUNCTION,
        doc: DocSection {
            file: DocFile::Language,
            section: 7,
        },
        since: LanguageVersion::V1,
        until: None,
    },
];

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeSet;
    use alloc::string::ToString;

    use chartscript_syntax::LanguageVersion;

    use super::{BUILTINS, Builtin, BuiltinKind, ConstantType, DocFile, DocSection, builtin};

    #[test]
    fn names_are_all_different() {
        let names: BTreeSet<&str> = BUILTINS.iter().map(|entry| entry.name).collect();
        assert_eq!(names.len(), BUILTINS.len(), "no name twice");
    }

    // ADR 0016, "In the compiler": a built-in is in the versions from `since` up to `until`.
    #[test]
    fn a_builtin_is_in_its_versions_only() {
        let rsi = builtin("rsi", LanguageVersion::V1).expect("`rsi` is built in");
        assert!(rsi.is_in(LanguageVersion::V1), "from version 1");
        let removed = Builtin {
            until: Some(LanguageVersion::V1),
            ..*rsi
        };
        assert!(!removed.is_in(LanguageVersion::V1), "removed by version 1");
        assert!(builtin("nothing", LanguageVersion::V1).is_none(), "unknown");
    }

    // LANGUAGE.md §4, BUILTINS.md §3: functions, values and reserved names can't be declared
    // again, and constants and list methods can.
    #[test]
    fn which_names_a_script_may_declare() {
        let cases = [
            ("rsi", false, true),
            ("close", false, true),
            ("all", false, true),
            ("line", true, true),
            ("push", true, false),
        ];
        for (name, declarable, bare) in cases {
            let entry = builtin(name, LanguageVersion::V1).unwrap();
            assert_eq!(entry.can_be_declared(), declarable, "{name} declarable");
            assert_eq!(entry.is_bare_name(), bare, "{name} on its own");
        }
    }

    #[test]
    fn each_entry_cites_its_section() {
        let up = builtin("up", LanguageVersion::V1).unwrap();
        assert_eq!(
            up.kind,
            BuiltinKind::Constant(ConstantType::Color),
            "a colour"
        );
        assert_eq!(up.doc.to_string(), "BUILTINS.md §3", "its section");
        let record = builtin("record", LanguageVersion::V1).unwrap();
        assert_eq!(
            record.doc,
            DocSection {
                file: DocFile::Language,
                section: 7
            },
            "described in LANGUAGE.md"
        );
        assert_eq!(record.doc.to_string(), "LANGUAGE.md §7", "its section");
    }
}
