//! The built-in names: every function, value, constant and list method in BUILTINS.md, with the
//! language version each appeared in (ADR 0016, "In the compiler").
//!
//! [`BUILTINS`] is the one list the checker reads, with each built-in's [`Signature`]: what a
//! function takes and gives, and the type of a value. A test holds it to BUILTINS.md's tables and
//! to LANGUAGE.md §10, so the two can't drift apart.

use core::fmt;

use chartscript_syntax::LanguageVersion;

use crate::constants::{InputLimits, Range};

use ParamType::{Item, Series};
use ValueType::{
    Bool, Color, Dash, Fraction, Number, Place, PlotKind, Shape, Side, Symbol, Text, Timeframe,
};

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
    /// What it takes and gives: a function's or a list method's parameters and result, or the
    /// type of a value or a constant. `None` for the reserved names, which have no type of their
    /// own: the placement pass says where they may go.
    pub signature: Option<Signature>,
    /// What a call of it does besides giving a value, which decides where the call may go
    /// (LANGUAGE.md §8 and §9).
    pub role: Role,
    /// Which scripts may use it (BUILTINS.md §14 and §15).
    pub scripts: Scripts,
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

    /// The same built-in, taking any number of values like its last parameter after it, as
    /// `min(a, b, …)` does.
    const fn repeating(self) -> Self {
        match self.signature {
            Some(signature) => Self {
                signature: Some(Signature {
                    repeats_last: true,
                    ..signature
                }),
                ..self
            },
            None => self,
        }
    }

    /// The same built-in, keeping values from bar to bar (BUILTINS.md §2).
    const fn stateful(self) -> Self {
        Self {
            role: Role::Stateful,
            ..self
        }
    }

    /// The same built-in, as an output that draws only some bars as `gap` says (BUILTINS.md §13).
    const fn output(self, gap: Gap) -> Self {
        Self {
            role: Role::Output(gap),
            ..self
        }
    }

    /// The same built-in, as an effect (BUILTINS.md §14).
    const fn effect(self) -> Self {
        Self {
            role: Role::Effect,
            ..self
        }
    }

    /// The same built-in, removed by version 1, so in no version.
    #[cfg(test)]
    const fn removed_in_1(self) -> Self {
        Self {
            until: Some(LanguageVersion::V1),
            ..self
        }
    }

    /// The same built-in, for strategies only (BUILTINS.md §14 and §15).
    const fn strategy_only(self) -> Self {
        Self {
            scripts: Scripts::StrategiesOnly,
            ..self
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

/// What a [`Builtin`] does besides giving a value, which decides where it may go
/// (LANGUAGE.md §8 and §9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Role {
    /// Nothing: it may go anywhere a value or a statement may.
    Plain,
    /// It keeps values from bar to bar, so it runs on every bar: not inside an `if` or `when`
    /// block, a branch of an `if` expression, the right side of `and` or `or`, or a `for` whose
    /// bounds aren't constants (BUILTINS.md §2, LANGUAGE.md §9).
    Stateful,
    /// An output, a fixed entry in the settings window, which goes at the top level of a script,
    /// outside every block and function (BUILTINS.md §13).
    Output(Gap),
    /// An effect, which goes inside `when` and never in a function (BUILTINS.md §14).
    Effect,
    /// A reserved name, which goes only where `ReservedUse` says (BUILTINS.md §3).
    Reserved(ReservedUse),
}

/// Which scripts may use a [`Builtin`] (BUILTINS.md §14 and §15).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Scripts {
    /// Every script: indicators, strategies and libraries.
    All,
    /// Strategies only, as orders and the position are: `enter`, `exit`, `cancel`, `position`
    /// and `equity`.
    StrategiesOnly,
}

/// Where a reserved name may go (BUILTINS.md §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ReservedUse {
    /// Only where a call takes it, as `all` in `exit(all)`.
    InExit,
    /// Nowhere: `live` is the host's colour.
    HostOnly,
}

/// How an output leaves out the bars it shouldn't draw, for the fix that moves it out of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Gap {
    /// Its value is `na` there: `plot`.
    NaValue,
    /// Its condition is false there: `marker`.
    Condition,
    /// Its colour is `na` there: `fill`, `paint_candles` and `paint_background`.
    NaColor,
    /// It has no gaps: `hline` and `show`.
    None,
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
    PlotKind,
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

/// A type a value can have, apart from records and lists (LANGUAGE.md §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ValueType {
    /// A number, or `na`.
    Number,
    /// `true` or `false`.
    Bool,
    /// Text.
    Text,
    /// A colour, or `na`.
    Color,
    /// How a line is drawn.
    Dash,
    /// How a plot is drawn.
    PlotKind,
    /// How a marker is drawn.
    Shape,
    /// Where a marker sits.
    Place,
    /// `long`, `short` or `flat`.
    Side,
    /// A timeframe such as `4h`.
    Timeframe,
    /// A fraction such as `25%`.
    Fraction,
    /// A multiple of the stop, such as `3R`.
    Risk,
    /// A market, from a `symbol` input.
    Symbol,
}

/// The name of each value type, as LANGUAGE.md §5 writes it and a function's parameter names
/// it: `fn mid(a: number, b: number)`. A parameter can't be a `risk` (LANGUAGE.md §5).
pub const TYPE_KEYWORDS: [(&str, ValueType); 13] = [
    ("number", Number),
    ("bool", Bool),
    ("text", Text),
    ("color", Color),
    ("dash", Dash),
    ("kind", PlotKind),
    ("shape", Shape),
    ("place", Place),
    ("side", Side),
    ("timeframe", Timeframe),
    ("fraction", Fraction),
    ("risk", ValueType::Risk),
    ("symbol", Symbol),
];

impl ConstantType {
    /// The type of the constants of this kind.
    #[must_use]
    pub const fn value_type(self) -> ValueType {
        match self {
            Self::Color => Color,
            Self::Dash => Dash,
            Self::PlotKind => PlotKind,
            Self::Shape => Shape,
            Self::Place => Place,
            Self::Side => Side,
        }
    }
}

/// What a built-in takes and gives, as BUILTINS.md writes it: `sma(src, length) → number`.
///
/// A value or a constant has no parameters, and `returns` is its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Signature {
    /// The parameters, in the order BUILTINS.md writes them.
    pub params: &'static [Param],
    /// Whether any number of values like the last parameter may follow it, as in
    /// `min(a, b, …)`.
    pub repeats_last: bool,
    /// What a call gives.
    pub returns: Returns,
}

impl Signature {
    const fn value(ty: ValueType) -> Self {
        Self {
            params: &[],
            repeats_last: false,
            returns: Returns::Value(ty),
        }
    }

    /// The parameters as BUILTINS.md writes them, in brackets: `(src, length)`,
    /// `(value, title, color: accent)`, `(side, size:)` or `(a, b, …)`.
    #[must_use]
    pub fn params_text(&self) -> impl fmt::Display + '_ {
        ParamsText(self)
    }
}

struct ParamsText<'a>(&'a Signature);

impl fmt::Display for ParamsText<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(")?;
        for (index, param) in self.0.params.iter().enumerate() {
            if index > 0 {
                f.write_str(", ")?;
            }
            match param.passing {
                Passing::InOrder => f.write_str(param.name)?,
                Passing::ByName => write!(f, "{}:", param.name)?,
                Passing::Optional { default } => write!(f, "{}: {default}", param.name)?,
            }
        }
        if self.0.repeats_last {
            f.write_str(", …")?;
        }
        f.write_str(")")
    }
}

/// A parameter of a built-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Param {
    /// Its name, which a named argument uses.
    pub name: &'static str,
    /// What it takes.
    pub ty: ParamType,
    /// How a call passes it.
    pub passing: Passing,
    /// Whether its value must be a constant, and which constants it takes (BUILTINS.md §2).
    pub constancy: Constancy,
}

/// The most bars a length counts, and the most items a list holds (BUILTINS.md §2).
pub const MAX_LENGTH: u32 = 10_000;

/// Whether a parameter's value must be a constant, and which constants it takes. BUILTINS.md §2
/// says what a constant is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Constancy {
    /// Any value, which may change from bar to bar.
    Varies,
    /// A length: a constant whole number of bars or items, from `from` to [`MAX_LENGTH`],
    /// because the script reserves its memory before the first bar.
    Length {
        /// The least it takes: 1 for most lengths.
        from: u32,
    },
    /// A constant whole number of bars, either way: `offset:`.
    Offset,
    /// A constant that isn't `na`: `hline`'s price, and how far `bbands`, `keltner` and `supertrend` put
    /// their bands.
    Constant,
    /// A constant share from 0% to 100%, which isn't `na`: `mix`'s share and `fade`'s opacity.
    Share,
    /// How opaque a fill, a background or a box is: any fraction, and a constant one goes from 0%
    /// to 100% (BUILTINS.md §13).
    Opacity,
    /// The name of an output's entry in the settings window: a text written out, without a `{…}`,
    /// that no other output of the script has (BUILTINS.md §13).
    Title,
    /// A literal or an input, with nothing worked out from it, because the chart loads it before
    /// the first bar: `tf` and `symbol:` (BUILTINS.md §11).
    LiteralOrInput,
    /// A place in a list: any value, and a constant one is a whole number, 0 or more
    /// (BUILTINS.md §12).
    Place,
}

impl Constancy {
    /// The range of a constant of this kind, or `None` for one that takes any value of its type.
    pub(crate) const fn range(self) -> Option<Range> {
        let (from, to) = match self {
            Self::Length { from } => (Some(from), Some(MAX_LENGTH)),
            Self::Offset => (None, None),
            Self::Place => (Some(0), None),
            Self::Share | Self::Opacity => return Some(Range::Share),
            Self::Varies | Self::Constant | Self::LiteralOrInput | Self::Title => return None,
        };
        Some(Range::Whole(InputLimits { from, to }))
    }

    /// Whether the value may change from bar to bar, though a constant one has a range.
    #[must_use]
    pub const fn may_vary(self) -> bool {
        matches!(self, Self::Place | Self::Opacity)
    }
}

/// How a call passes a parameter (BUILTINS.md §1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Passing {
    /// Required, and passed in order: `src` in `sma(src, length)`.
    InOrder,
    /// Required, and passed by name: `size:` in `enter(side, size:)`.
    ByName,
    /// Optional, with the default BUILTINS.md writes: `color: accent`. It's passed by name, or
    /// in order when it's the built-in's one optional parameter and comes last (BUILTINS.md §1).
    Optional {
        /// The default, as BUILTINS.md writes it.
        default: &'static str,
    },
}

/// What a parameter takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParamType {
    /// A value of one type.
    Value(ValueType),
    /// A value of any of these types, such as `size:`, a fraction or a number.
    OneOf(&'static [ValueType]),
    /// A value of any type that has a history, which a list and a setting such as a timeframe don't
    /// (LANGUAGE.md §5). It may decide what the call gives: `value_when`'s `src`.
    Series,
    /// One of these constants, written as itself: `exit`'s `side`, which is `long`, `short` or
    /// `all`.
    Constant(&'static [&'static str]),
    /// An item of the list the method is called on.
    Item,
}

/// What a call of a built-in gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Returns {
    /// No value: an output, an effect, or a list method that changes the list.
    Nothing,
    /// A value of one type.
    Value(ValueType),
    /// A record with these fields, such as `bbands`'s `upper`, `mid` and `lower`.
    Record(&'static [(&'static str, ValueType)]),
    /// A list of records with these fields: `intrabars`.
    ListOfRecords(&'static [(&'static str, ValueType)]),
    /// A value of the type of the argument at this place: `value_when` gives what its `src` is.
    SameAsArgument(usize),
    /// A new list, whose items take their type from what the script puts in it: `list`.
    NewList,
    /// A record of the named arguments: `record`.
    NewRecord,
    /// An item of the list the method is called on: `at`.
    Item,
}

/// The built-in named `name` in a script written for `version`, if there is one.
#[must_use]
pub fn builtin(name: &str, version: LanguageVersion) -> Option<&'static Builtin> {
    BUILTINS
        .iter()
        .find(|builtin| builtin.name == name && builtin.is_in(version))
}

/// The names of a list's methods in a script written for `version`, in the order of BUILTINS.md
/// §12.
pub(crate) fn list_methods(version: LanguageVersion) -> impl Iterator<Item = &'static str> {
    BUILTINS
        .iter()
        .filter(move |builtin| builtin.kind == BuiltinKind::Method && builtin.is_in(version))
        .map(|builtin| builtin.name)
}

/// An entry from version 1 on, documented in BUILTINS.md §`section`.
const fn v1(name: &'static str, kind: BuiltinKind, section: u8, signature: Signature) -> Builtin {
    Builtin {
        name,
        kind,
        doc: DocSection {
            file: DocFile::Builtins,
            section,
        },
        since: LanguageVersion::V1,
        until: None,
        signature: Some(signature),
        role: Role::Plain,
        scripts: Scripts::All,
    }
}

/// A constant of `ty` (BUILTINS.md §3).
const fn constant(name: &'static str, ty: ConstantType) -> Builtin {
    v1(
        name,
        BuiltinKind::Constant(ty),
        3,
        Signature::value(ty.value_type()),
    )
}

/// A value of the bar or of a strategy, which gives a `ValueType`.
const fn value(name: &'static str, section: u8, ty: ValueType) -> Builtin {
    v1(name, BuiltinKind::Value, section, Signature::value(ty))
}

/// A function that takes `params` in order and gives `returns`.
const fn function(
    name: &'static str,
    section: u8,
    params: &'static [Param],
    returns: Returns,
) -> Builtin {
    let signature = Signature {
        params,
        repeats_last: false,
        returns,
    };
    v1(name, BuiltinKind::Function, section, signature)
}

/// A list method that takes `params` after the list and gives `returns` (BUILTINS.md §12).
const fn method(name: &'static str, params: &'static [Param], returns: Returns) -> Builtin {
    let signature = Signature {
        params,
        repeats_last: false,
        returns,
    };
    v1(name, BuiltinKind::Method, 12, signature)
}

/// A name kept for the use `reserved_use` (BUILTINS.md §3).
const fn reserved(name: &'static str, reserved_use: ReservedUse) -> Builtin {
    Builtin {
        name,
        kind: BuiltinKind::Reserved,
        doc: DocSection {
            file: DocFile::Builtins,
            section: 3,
        },
        since: LanguageVersion::V1,
        until: None,
        signature: None,
        role: Role::Reserved(reserved_use),
        scripts: Scripts::All,
    }
}

/// A parameter passed in order.
const fn arg(name: &'static str, ty: ParamType) -> Param {
    Param {
        name,
        ty,
        passing: Passing::InOrder,
        constancy: Constancy::Varies,
    }
}

/// An optional parameter, with the default written `default` in BUILTINS.md.
const fn optional(name: &'static str, ty: ParamType, default: &'static str) -> Param {
    Param {
        name,
        ty,
        passing: Passing::Optional { default },
        constancy: Constancy::Varies,
    }
}

/// A parameter passed by name that every call gives.
const fn required(name: &'static str, ty: ParamType) -> Param {
    Param {
        name,
        ty,
        passing: Passing::ByName,
        constancy: Constancy::Varies,
    }
}

impl Param {
    /// The same parameter, taking a length from 1 (BUILTINS.md §2).
    const fn length(self) -> Self {
        self.length_from(1)
    }

    /// The same parameter, taking a length from `from` (BUILTINS.md §2).
    const fn length_from(self, from: u32) -> Self {
        self.taking(Constancy::Length { from })
    }

    /// The same parameter, taking values as `constancy` says.
    const fn taking(self, constancy: Constancy) -> Self {
        Self { constancy, ..self }
    }
}

const NUMBER: ParamType = ParamType::Value(Number);
const BOOL: ParamType = ParamType::Value(Bool);
const TEXT: ParamType = ParamType::Value(Text);
const COLOR: ParamType = ParamType::Value(Color);
const FRACTION: ParamType = ParamType::Value(Fraction);
const TIMEFRAME: ParamType = ParamType::Value(Timeframe);
const SYMBOL: ParamType = ParamType::Value(Symbol);
const SIDE: ParamType = ParamType::Value(Side);
const PLOT_KIND: ParamType = ParamType::Value(PlotKind);
const DASH: ParamType = ParamType::Value(Dash);
const SHAPE: ParamType = ParamType::Value(Shape);
const PLACE: ParamType = ParamType::Value(Place);
/// `size:`, `stop:` and `plot`'s `value`: a plain number or a fraction (BUILTINS.md §13 and §14).
const AMOUNT: ParamType = ParamType::OneOf(&[Number, Fraction]);
/// `take:` and `trail:`: an amount, or a multiple of the stop (ADR 0020).
const TARGET: ParamType = ParamType::OneOf(&[Number, Fraction, ValueType::Risk]);
/// `show`'s value (BUILTINS.md §13).
const SHOWN: ParamType = ParamType::OneOf(&[Number, Text, Bool]);

const GIVES_NUMBER: Returns = Returns::Value(Number);
const GIVES_BOOL: Returns = Returns::Value(Bool);
const GIVES_COLOR: Returns = Returns::Value(Color);
const GIVES_NOTHING: Returns = Returns::Nothing;

const SRC: Param = arg("src", NUMBER);
const LENGTH: Param = arg("length", NUMBER).length();
const X: Param = arg("x", NUMBER);
const TF: Param = arg("tf", TIMEFRAME).taking(Constancy::LiteralOrInput);
const INDEX: Param = arg("i", NUMBER).taking(Constancy::Place);
const TITLE: Param = arg("title", TEXT).taking(Constancy::Title);
const OFFSET: Param = optional("offset", NUMBER, "0").taking(Constancy::Offset);
const KEY: Param = optional("key", TEXT, "\"\"");
/// `symbol:` in `bars` and `new_bar` (BUILTINS.md §11).
const SYMBOL_OF: Param = optional("symbol", SYMBOL, "s").taking(Constancy::LiteralOrInput);

/// The fields of a bar: `bars`, and each item of `intrabars` (BUILTINS.md §11).
const BAR: &[(&str, ValueType)] = &[
    ("open", Number),
    ("high", Number),
    ("low", Number),
    ("close", Number),
    ("volume", Number),
    ("time", Number),
];
/// The fields of a channel: `bbands`, `keltner` and `donchian` (BUILTINS.md §8).
const CHANNEL: Returns = Returns::Record(&[("upper", Number), ("mid", Number), ("lower", Number)]);

/// The options of a strategy's header, as built-in arguments: `strategy "s", capital: 10_000,
/// fees: 0.05%` (LANGUAGE.md §2 and §11). The defaults are the app's.
pub const STRATEGY_OPTIONS: Signature = Signature {
    params: &[
        optional("capital", NUMBER, "…"),
        optional("fees", FRACTION, "…"),
        optional("slippage", FRACTION, "…"),
        optional("pyramiding", NUMBER, "…"),
    ],
    repeats_last: false,
    returns: Returns::Nothing,
};

/// Every built-in name, in the order of BUILTINS.md, with its signature. The names are all
/// different.
///
/// `record` is the one built-in BUILTINS.md doesn't list: LANGUAGE.md §7 describes it
/// (ADR 0007).
pub const BUILTINS: &[Builtin] = &[
    // §3. Constants.
    constant("up", ConstantType::Color),
    constant("down", ConstantType::Color),
    constant("accent", ConstantType::Color),
    constant("muted", ConstantType::Color),
    constant("warning", ConstantType::Color),
    constant("paper", ConstantType::Color),
    reserved("live", ReservedUse::HostOnly),
    constant("solid", ConstantType::Dash),
    constant("dashed", ConstantType::Dash),
    constant("dotted", ConstantType::Dash),
    constant("line", ConstantType::PlotKind),
    constant("histogram", ConstantType::PlotKind),
    constant("area", ConstantType::PlotKind),
    constant("dots", ConstantType::PlotKind),
    constant("steps", ConstantType::PlotKind),
    constant("circle", ConstantType::Shape),
    constant("square", ConstantType::Shape),
    constant("diamond", ConstantType::Shape),
    constant("plus", ConstantType::Shape),
    constant("triangle_up", ConstantType::Shape),
    constant("triangle_down", ConstantType::Shape),
    constant("arrow_up", ConstantType::Shape),
    constant("arrow_down", ConstantType::Shape),
    constant("above", ConstantType::Place),
    constant("below", ConstantType::Place),
    constant("long", ConstantType::Side),
    constant("short", ConstantType::Side),
    constant("flat", ConstantType::Side),
    reserved("all", ReservedUse::InExit),
    // §4. The bar.
    value("open", 4, Number),
    value("high", 4, Number),
    value("low", 4, Number),
    value("close", 4, Number),
    value("volume", 4, Number),
    value("hl2", 4, Number),
    value("hlc3", 4, Number),
    value("ohlc4", 4, Number),
    value("time", 4, Number),
    value("bar_index", 4, Number),
    value("is_closed", 4, Bool),
    function(
        "heikin_ashi",
        4,
        &[],
        Returns::Record(&[
            ("open", Number),
            ("high", Number),
            ("low", Number),
            ("close", Number),
        ]),
    )
    .stateful(),
    // §5. Maths, and colours.
    function("abs", 5, &[X], GIVES_NUMBER),
    function(
        "min",
        5,
        &[arg("a", NUMBER), arg("b", NUMBER)],
        GIVES_NUMBER,
    )
    .repeating(),
    function(
        "max",
        5,
        &[arg("a", NUMBER), arg("b", NUMBER)],
        GIVES_NUMBER,
    )
    .repeating(),
    function(
        "round",
        5,
        &[X, optional("digits", NUMBER, "0")],
        GIVES_NUMBER,
    ),
    function("floor", 5, &[X], GIVES_NUMBER),
    function("ceil", 5, &[X], GIVES_NUMBER),
    function("sqrt", 5, &[X], GIVES_NUMBER),
    function("pow", 5, &[X, arg("y", NUMBER)], GIVES_NUMBER),
    function("log", 5, &[X], GIVES_NUMBER),
    function("exp", 5, &[X], GIVES_NUMBER),
    function(
        "clamp",
        5,
        &[X, arg("low", NUMBER), arg("high", NUMBER)],
        GIVES_NUMBER,
    ),
    function(
        "fade",
        5,
        &[
            arg("color", COLOR),
            arg("opacity", FRACTION).taking(Constancy::Share),
        ],
        GIVES_COLOR,
    ),
    function(
        "mix",
        5,
        &[
            arg("a", COLOR),
            arg("b", COLOR),
            arg("share", FRACTION).taking(Constancy::Share),
        ],
        GIVES_COLOR,
    ),
    // §6. Averages.
    function("sma", 6, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function("ema", 6, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function("rma", 6, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function("wma", 6, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function("vwma", 6, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function("hma", 6, &[SRC, LENGTH.length_from(2)], GIVES_NUMBER).stateful(),
    function(
        "vwap",
        6,
        &[
            optional("src", NUMBER, "hlc3"),
            optional("anchor", TIMEFRAME, "1d"),
        ],
        GIVES_NUMBER,
    )
    .stateful(),
    // §7. Oscillators.
    function("rsi", 7, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function(
        "stoch",
        7,
        &[
            optional("length", NUMBER, "14").length(),
            optional("k", NUMBER, "1").length(),
            optional("d", NUMBER, "3").length(),
        ],
        Returns::Record(&[("k", Number), ("d", Number)]),
    )
    .stateful(),
    function(
        "macd",
        7,
        &[
            SRC,
            optional("fast", NUMBER, "12").length(),
            optional("slow", NUMBER, "26").length(),
            optional("signal", NUMBER, "9").length(),
        ],
        Returns::Record(&[("macd", Number), ("signal", Number), ("hist", Number)]),
    )
    .stateful(),
    function(
        "cci",
        7,
        &[
            optional("src", NUMBER, "hlc3"),
            optional("length", NUMBER, "20").length(),
        ],
        GIVES_NUMBER,
    )
    .stateful(),
    function(
        "mfi",
        7,
        &[optional("length", NUMBER, "14").length()],
        GIVES_NUMBER,
    )
    .stateful(),
    function("roc", 7, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    // §8. Trend and volatility.
    function("tr", 8, &[], GIVES_NUMBER),
    function("atr", 8, &[LENGTH], GIVES_NUMBER).stateful(),
    function("stdev", 8, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function(
        "bbands",
        8,
        &[
            SRC,
            optional("length", NUMBER, "20").length(),
            optional("mult", NUMBER, "2").taking(Constancy::Constant),
        ],
        CHANNEL,
    )
    .stateful(),
    function(
        "keltner",
        8,
        &[
            SRC,
            optional("length", NUMBER, "20").length(),
            optional("mult", NUMBER, "2").taking(Constancy::Constant),
            optional("atr_length", NUMBER, "10").length(),
        ],
        CHANNEL,
    )
    .stateful(),
    function(
        "donchian",
        8,
        &[optional("length", NUMBER, "20").length()],
        CHANNEL,
    )
    .stateful(),
    function(
        "adx",
        8,
        &[
            optional("length", NUMBER, "14").length(),
            optional("smoothing", NUMBER, "14").length(),
        ],
        Returns::Record(&[("adx", Number), ("plus", Number), ("minus", Number)]),
    )
    .stateful(),
    function(
        "supertrend",
        8,
        &[
            optional("factor", NUMBER, "3").taking(Constancy::Constant),
            optional("atr_length", NUMBER, "10").length(),
        ],
        Returns::Record(&[("line", Number), ("side", Side)]),
    )
    .stateful(),
    function(
        "ichimoku",
        8,
        &[
            optional("conversion", NUMBER, "9").length(),
            optional("base", NUMBER, "26").length(),
            optional("span_b", NUMBER, "52").length(),
            optional("shift", NUMBER, "26").length(),
        ],
        Returns::Record(&[
            ("conversion", Number),
            ("base", Number),
            ("span_a", Number),
            ("span_b", Number),
            ("lagging", Number),
        ]),
    )
    .stateful(),
    // §9. Windows.
    function("highest", 9, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function("lowest", 9, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function("sum", 9, &[SRC, LENGTH], GIVES_NUMBER).stateful(),
    function(
        "change",
        9,
        &[SRC, optional("length", NUMBER, "1").length()],
        GIVES_NUMBER,
    )
    .stateful(),
    function(
        "linreg",
        9,
        &[
            SRC,
            LENGTH.length_from(2),
            optional("offset", NUMBER, "0").length_from(0),
        ],
        GIVES_NUMBER,
    )
    .stateful(),
    function("bars_since", 9, &[arg("cond", BOOL)], GIVES_NUMBER).stateful(),
    function(
        "value_when",
        9,
        &[
            arg("cond", BOOL),
            arg("src", Series),
            optional("occurrence", NUMBER, "0").length_from(0),
        ],
        Returns::SameAsArgument(1),
    )
    .stateful(),
    // §10. Events.
    function(
        "crossover",
        10,
        &[arg("a", NUMBER), arg("b", NUMBER)],
        GIVES_BOOL,
    )
    .stateful(),
    function(
        "crossunder",
        10,
        &[arg("a", NUMBER), arg("b", NUMBER)],
        GIVES_BOOL,
    )
    .stateful(),
    function(
        "cross",
        10,
        &[arg("a", NUMBER), arg("b", NUMBER)],
        GIVES_BOOL,
    )
    .stateful(),
    function("rising", 10, &[SRC, LENGTH], GIVES_BOOL).stateful(),
    function("falling", 10, &[SRC, LENGTH], GIVES_BOOL).stateful(),
    function(
        "pivot_high",
        10,
        &[
            SRC,
            optional("left", NUMBER, "5").length(),
            optional("right", NUMBER, "5").length(),
        ],
        GIVES_BOOL,
    )
    .stateful(),
    function(
        "pivot_low",
        10,
        &[
            SRC,
            optional("left", NUMBER, "5").length(),
            optional("right", NUMBER, "5").length(),
        ],
        GIVES_BOOL,
    )
    .stateful(),
    // §11. Other timeframes and markets.
    function(
        "bars",
        11,
        &[TF, SYMBOL_OF, optional("forming", BOOL, "false")],
        Returns::Record(BAR),
    ),
    function(
        "new_bar",
        11,
        &[TF, SYMBOL_OF, optional("forming", BOOL, "false")],
        GIVES_BOOL,
    ),
    function("intrabars", 11, &[TF], Returns::ListOfRecords(BAR)),
    function("intrabar_delta", 11, &[TF], GIVES_NUMBER),
    function("intrabar_high_time", 11, &[TF], GIVES_NUMBER),
    function("symbol", 11, &[arg("text", TEXT)], Returns::Value(Symbol)),
    // §12. Lists.
    function(
        "list",
        12,
        &[required("capacity", NUMBER).length()],
        Returns::NewList,
    ),
    method("push", &[arg("item", Item)], GIVES_NOTHING),
    method("at", &[INDEX], Returns::Item),
    method("set", &[INDEX, arg("item", Item)], GIVES_NOTHING),
    method("remove", &[INDEX], GIVES_NOTHING),
    method("size", &[], GIVES_NUMBER),
    method("clear", &[], GIVES_NOTHING),
    // §13. Output.
    function(
        "plot",
        13,
        &[
            arg("value", AMOUNT),
            TITLE,
            optional("color", COLOR, "accent"),
            optional("width", NUMBER, "1"),
            optional("kind", PLOT_KIND, "line"),
            optional("dash", DASH, "solid"),
            OFFSET,
        ],
        GIVES_NOTHING,
    )
    .output(Gap::NaValue),
    function(
        "hline",
        13,
        &[
            arg("price", NUMBER).taking(Constancy::Constant),
            TITLE,
            optional("color", COLOR, "muted"),
            optional("dash", DASH, "dashed"),
        ],
        GIVES_NOTHING,
    )
    .output(Gap::None),
    function(
        "marker",
        13,
        &[
            arg("cond", BOOL),
            TITLE,
            optional("shape", SHAPE, "circle"),
            optional("place", PLACE, "above"),
            optional("at", NUMBER, "na"),
            optional("color", COLOR, "accent"),
            optional("text", TEXT, "\"\""),
            OFFSET,
        ],
        GIVES_NOTHING,
    )
    .output(Gap::Condition),
    function(
        "fill",
        13,
        &[
            arg("a", NUMBER),
            arg("b", NUMBER),
            optional("color", COLOR, "accent"),
            optional("opacity", FRACTION, "10%").taking(Constancy::Opacity),
        ],
        GIVES_NOTHING,
    )
    .output(Gap::NaColor),
    function("paint_candles", 13, &[arg("color", COLOR)], GIVES_NOTHING).output(Gap::NaColor),
    function(
        "paint_background",
        13,
        &[
            arg("color", COLOR),
            optional("opacity", FRACTION, "8%").taking(Constancy::Opacity),
        ],
        GIVES_NOTHING,
    )
    .output(Gap::NaColor),
    function(
        "show",
        13,
        &[
            arg("row", TEXT),
            arg("column", TEXT),
            arg("value", SHOWN),
            optional("color", COLOR, "na"),
        ],
        GIVES_NOTHING,
    )
    .output(Gap::None),
    // §14. Effects.
    function("alert", 14, &[arg("message", TEXT)], GIVES_NOTHING).effect(),
    function(
        "label",
        14,
        &[
            arg("text", TEXT),
            OFFSET,
            optional("at", NUMBER, "close"),
            optional("color", COLOR, "accent"),
        ],
        GIVES_NOTHING,
    )
    .effect(),
    function(
        "segment",
        14,
        &[
            arg("from_bar", NUMBER),
            arg("from", NUMBER),
            arg("to_bar", NUMBER),
            arg("to", NUMBER),
            optional("color", COLOR, "accent"),
            optional("dash", DASH, "solid"),
            optional("width", NUMBER, "1"),
            KEY,
        ],
        GIVES_NOTHING,
    )
    .effect(),
    function(
        "box",
        14,
        &[
            arg("from_bar", NUMBER),
            arg("top", NUMBER),
            arg("to_bar", NUMBER),
            arg("bottom", NUMBER),
            optional("color", COLOR, "accent"),
            optional("opacity", FRACTION, "15%").taking(Constancy::Opacity),
            KEY,
        ],
        GIVES_NOTHING,
    )
    .effect(),
    function(
        "enter",
        14,
        &[
            arg("side", SIDE),
            required("size", AMOUNT),
            optional("stop", AMOUNT, "na"),
            optional("take", TARGET, "na"),
            optional("stop_price", NUMBER, "na"),
            optional("take_price", NUMBER, "na"),
            optional("trail", TARGET, "na"),
            optional("limit", NUMBER, "na"),
        ],
        GIVES_NOTHING,
    )
    .effect()
    .strategy_only(),
    function(
        "exit",
        14,
        &[
            arg("side", ParamType::Constant(&["long", "short", "all"])),
            optional("size", AMOUNT, "100%"),
        ],
        GIVES_NOTHING,
    )
    .effect()
    .strategy_only(),
    function("cancel", 14, &[], GIVES_NOTHING)
        .effect()
        .strategy_only(),
    // §15. Strategy values.
    v1(
        "position",
        BuiltinKind::Value,
        15,
        Signature {
            params: &[],
            repeats_last: false,
            returns: Returns::Record(&[
                ("side", Side),
                ("size", Number),
                ("entry", Number),
                ("pnl", Number),
            ]),
        },
    )
    .strategy_only(),
    value("equity", 15, Number).strategy_only(),
    // LANGUAGE.md §7: records (ADR 0007).
    Builtin {
        name: "record",
        kind: BuiltinKind::Function,
        doc: DocSection {
            file: DocFile::Language,
            section: 7,
        },
        since: LanguageVersion::V1,
        until: None,
        signature: Some(Signature {
            params: &[],
            repeats_last: false,
            returns: Returns::NewRecord,
        }),
        role: Role::Plain,
        scripts: Scripts::All,
    },
    // One of each kind that only the tests have, and that no script finds, because version 1 has
    // removed it. A lookup that doesn't ask for the script's version would find it.
    #[cfg(test)]
    function("removed_function", 5, &[arg("x", NUMBER)], GIVES_NUMBER).removed_in_1(),
    #[cfg(test)]
    value("removed_value", 4, Number).removed_in_1(),
    #[cfg(test)]
    constant("removed_colour", ConstantType::Color).removed_in_1(),
    #[cfg(test)]
    method("removed_method", &[], GIVES_NUMBER).removed_in_1(),
];

#[cfg(test)]
mod tests {
    use alloc::collections::BTreeSet;
    use alloc::string::{String, ToString};
    use alloc::vec::Vec;

    use chartscript_syntax::{LanguageVersion, parse};

    use super::{
        BUILTINS, Builtin, BuiltinKind, ConstantType, DocFile, DocSection, Returns, TYPE_KEYWORDS,
        ValueType, builtin,
    };
    use crate::check;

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

    /// The messages of the errors in `code`, after a version line and a header.
    fn messages(code: &str) -> Vec<String> {
        let source = alloc::format!("chartscript 1\nindicator \"x\"\n{code}\n");
        let tree = parse(&source).unwrap();
        check(&tree)
            .errors()
            .iter()
            .map(|error| error.message(&source).to_string())
            .collect()
    }

    // ADR 0016, "In the compiler": every pass looks built-ins up by the script's version. The tests'
    // four that version 1 removed aren't there for a version 1 script: not to use, not to stand in
    // the way of its own names, and not in a suggestion.
    #[test]
    fn a_script_finds_only_its_version_s_builtins() {
        for name in ["removed_function", "removed_value", "removed_colour"] {
            assert_eq!(
                messages(&alloc::format!("let a = {name}")),
                [alloc::format!(
                    "`{name}` isn't declared; declare it above this line, as in `let {name} = …`"
                )],
                "using it"
            );
            let near = name.replace("removed", "removd");
            let suggested = messages(&alloc::format!("let a = {near}"));
            assert!(!suggested[0].contains(name), "not suggested: {suggested:?}");
            assert_eq!(
                messages(&alloc::format!("let {name} = close\nlet a = {name} + 1")),
                Vec::<String>::new(),
                "declaring it"
            );
        }
        let as_colour =
            messages("let removed_colour = close\nplot(close, \"C\", color: removed_colour)");
        assert!(
            as_colour[0].contains("this is a number"),
            "the script's own, where a colour goes: {as_colour:?}"
        );
        let as_default = messages("input c = removed_colour \"C\"");
        assert!(
            as_default
                .iter()
                .any(|message| message.contains("default is written out")),
            "not a constant to write out: {as_default:?}"
        );
        let list = "state xs = list(capacity: 5)\nxs.push(close)\nlet a = xs.";
        for name in ["removed_method", "removd_method"] {
            assert_eq!(
                messages(&alloc::format!("{list}{name}()")),
                [alloc::format!(
                    "a list has no `{name}`; its methods are `push`, `at`, `set`, `remove`, `size` \
                     and `clear`"
                )],
                "a method"
            );
        }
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

    // BUILTINS.md §3: each constant is a value of its type, and the reserved names have none.
    #[test]
    fn constants_have_their_types() {
        let cases = [
            ("up", ValueType::Color),
            ("dashed", ValueType::Dash),
            ("line", ValueType::PlotKind),
            ("circle", ValueType::Shape),
            ("above", ValueType::Place),
            ("long", ValueType::Side),
        ];
        for (name, ty) in cases {
            let entry = builtin(name, LanguageVersion::V1).unwrap();
            let signature = entry.signature.unwrap();
            assert_eq!(
                signature.returns,
                Returns::Value(ty),
                "the type of `{name}`"
            );
            assert!(signature.params.is_empty(), "`{name}` takes nothing");
        }
        for name in ["all", "live"] {
            let entry = builtin(name, LanguageVersion::V1).unwrap();
            assert_eq!(entry.signature, None, "`{name}` has no type of its own");
        }
    }

    // LANGUAGE.md §5: each value type has one keyword.
    #[test]
    fn each_type_has_one_keyword() {
        let types: BTreeSet<ValueType> = TYPE_KEYWORDS.iter().map(|(_, ty)| *ty).collect();
        let names: BTreeSet<&str> = TYPE_KEYWORDS.iter().map(|(name, _)| *name).collect();
        assert_eq!(types.len(), TYPE_KEYWORDS.len(), "every type once");
        assert_eq!(names.len(), TYPE_KEYWORDS.len(), "every keyword once");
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
