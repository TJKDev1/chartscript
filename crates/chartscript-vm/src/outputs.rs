//! What a script draws (LANGUAGE.md §8, BUILTINS.md §13): its outputs, which are fixed when it's
//! compiled, and the values that each run gives them.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use chartscript_syntax::Span;

use crate::colors::ColorId;
use crate::registers::Size;

/// An output of a script: a call of `plot`, `hline`, `marker`, `fill`, `paint_candles`,
/// `paint_background` or `show`.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Output {
    /// The call.
    pub span: Span,
    /// Which it is, and what doesn't change from bar to bar.
    pub kind: OutputKind,
    /// Every colour it can have, each with an entry in the settings window (ADR 0027).
    pub colors: Vec<ColorId>,
    /// Its texts, which [`Machine::drawn`](crate::Machine::drawn) gives with its values.
    pub(crate) texts: Texts,
    /// Where its values start among all the outputs' in each file.
    pub(crate) first: Size,
}

/// The texts of an [`Output`]. They're literals: no output takes any other text yet (#25).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Texts {
    None,
    /// The text beside a marker.
    Marker(String),
    Show {
        row: String,
        column: String,
        value: ShownAs,
    },
}

/// What the value of a cell is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShownAs {
    Number,
    Bool,
    Text(String),
}

/// What an [`Output`] is, with what stays the same on every bar. What can change from bar to bar, such as a
/// plot's kind, width and dash, a marker's text and a cell's row and column, is in [`Drawn`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum OutputKind {
    /// `plot(…)`, a series.
    Plot {
        /// The name of its entry in the settings window.
        title: String,
        /// How many bars to the right each value is drawn, or to the left below 0. The host moves
        /// them: [`Machine::drawn`](crate::Machine::drawn) gives each value on its own bar. It's at most
        /// 4,294,967,295 either way.
        offset: i64,
    },
    /// `hline(…)`, a horizontal line.
    Hline {
        /// The name of its entry in the settings window.
        title: String,
        /// Its price.
        price: f64,
    },
    /// `marker(…)`, a shape on the bars where a condition holds.
    Marker {
        /// The name of its entry in the settings window.
        title: String,
        /// How many bars to the right it's drawn, as for a plot.
        offset: i64,
    },
    /// `fill(…)`, the area between two series. It has no title: its settings entry is named after the
    /// script, and numbered when there are several (BUILTINS.md §13).
    Fill,
    /// `paint_candles(…)`, a layer of candle colours. It has no title, as for a [`Fill`](Self::Fill).
    PaintCandles,
    /// `paint_background(…)`, a layer of background colours. It has no title, as for a
    /// [`Fill`](Self::Fill).
    PaintBackground,
    /// `show(…)`, a cell of the readout table.
    Show,
}

/// What an [`Output`] draws on a bar. A colour of `None` is `na`, which draws nothing, and in a layer
/// lets the one below show through. In a [`Show`](Self::Show) it's the table's own colour.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Drawn<'a> {
    /// A point of a plot.
    Plot {
        /// `na`, which is NaN, leaves a gap.
        value: f64,
        /// Its colour. `na` leaves a gap too.
        color: Option<ColorId>,
        /// The width of the line in logical pixels. 0, which draws nothing, for `na` and below 0.
        width: f64,
        /// How it's drawn.
        kind: PlotKind,
        /// How its line is drawn.
        dash: Dash,
    },
    /// A horizontal line. It's one line, so the colour and the dash of the newest bar hold for all of it.
    Hline {
        /// Its colour.
        color: Option<ColorId>,
        /// How it's drawn.
        dash: Dash,
    },
    /// A marker.
    Marker {
        /// Whether it's on this bar.
        shown: bool,
        /// The value it's drawn at. NaN if there's none, and then `place` says where.
        at: f64,
        /// Its colour.
        color: Option<ColorId>,
        /// Its shape.
        shape: Shape,
        /// Where it sits when `at` is NaN.
        place: Place,
        /// The text beside it.
        text: &'a str,
    },
    /// A piece of a filled area.
    Fill {
        /// One side. `na` leaves a gap.
        a: f64,
        /// The other side.
        b: f64,
        /// Its colour.
        color: Option<ColorId>,
        /// The opacity of the area, multiplied by the colour's own: from 0 to 1, and 0 for `na`.
        opacity: f64,
    },
    /// The colour of the candle.
    PaintCandles {
        /// The colour.
        color: Option<ColorId>,
    },
    /// The colour behind the candle.
    PaintBackground {
        /// The colour.
        color: Option<ColorId>,
        /// The opacity of the layer, multiplied by the colour's own: from 0 to 1, and 0 for `na`.
        opacity: f64,
    },
    /// A cell of the readout table.
    Show {
        /// The name of its row.
        row: &'a str,
        /// The name of its column.
        column: &'a str,
        /// What it shows.
        value: Shown<'a>,
        /// Its colour, or `None` for that of the table.
        color: Option<ColorId>,
    },
}

/// What a cell of the readout table shows.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Shown<'a> {
    /// A number. `na` is NaN.
    Number(f64),
    /// A bool.
    Bool(bool),
    /// Text.
    Text(&'a str),
}

/// A set of names a script picks from, which is a word at run time: the place of the name in
/// BUILTINS.md §3, from 0.
pub(crate) trait Named: Copy + PartialEq + 'static {
    /// Each with its name, in that order.
    const ALL: &'static [(Self, &'static str)];

    /// The one a script calls `name`.
    fn named(name: &str) -> Option<Self> {
        let found = Self::ALL.iter().find(|(_, known)| *known == name);
        found.map(|(value, _)| *value)
    }

    /// The word it is.
    fn word(self) -> u32 {
        let place = Self::ALL.iter().position(|(value, _)| *value == self);
        place
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or_default()
    }

    /// The one that `word` is.
    fn of_word(word: u32) -> Option<Self> {
        let found = Self::ALL.get(usize::try_from(word).ok()?);
        found.map(|(value, _)| *value)
    }
}

/// How a line is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Dash {
    /// `solid`
    #[default]
    Solid,
    /// `dashed`
    Dashed,
    /// `dotted`
    Dotted,
}

impl Named for Dash {
    const ALL: &'static [(Self, &'static str)] = &[
        (Self::Solid, "solid"),
        (Self::Dashed, "dashed"),
        (Self::Dotted, "dotted"),
    ];
}

/// How a plot is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PlotKind {
    /// `line`
    #[default]
    Line,
    /// `histogram`
    Histogram,
    /// `area`
    Area,
    /// `dots`
    Dots,
    /// `steps`
    Steps,
}

impl Named for PlotKind {
    const ALL: &'static [(Self, &'static str)] = &[
        (Self::Line, "line"),
        (Self::Histogram, "histogram"),
        (Self::Area, "area"),
        (Self::Dots, "dots"),
        (Self::Steps, "steps"),
    ];
}

/// The shape of a marker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Shape {
    /// `circle`
    #[default]
    Circle,
    /// `square`
    Square,
    /// `diamond`
    Diamond,
    /// `plus`
    Plus,
    /// `triangle_up`
    TriangleUp,
    /// `triangle_down`
    TriangleDown,
    /// `arrow_up`
    ArrowUp,
    /// `arrow_down`
    ArrowDown,
}

impl Named for Shape {
    const ALL: &'static [(Self, &'static str)] = &[
        (Self::Circle, "circle"),
        (Self::Square, "square"),
        (Self::Diamond, "diamond"),
        (Self::Plus, "plus"),
        (Self::TriangleUp, "triangle_up"),
        (Self::TriangleDown, "triangle_down"),
        (Self::ArrowUp, "arrow_up"),
        (Self::ArrowDown, "arrow_down"),
    ];
}

/// Where a marker sits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Place {
    /// `above` the bar's high, or at the top of a pane.
    #[default]
    Above,
    /// `below` the bar's low, or at the bottom of a pane.
    Below,
}

impl Named for Place {
    const ALL: &'static [(Self, &'static str)] = &[(Self::Above, "above"), (Self::Below, "below")];
}

/// The values that a run gives the outputs, one after another in each file.
#[derive(Clone, Debug, Default)]
pub(crate) struct Values {
    pub(crate) nums: Vec<f64>,
    pub(crate) words: Vec<u32>,
}

impl Values {
    /// Room for `count` values.
    pub(crate) fn new(count: Size) -> Self {
        let length = |values: u32| usize::try_from(values).unwrap_or(usize::MAX);
        Self {
            nums: vec![chartscript_maths::NA; length(count.nums)],
            words: vec![0; length(count.words)],
        }
    }
}

/// Reads the values of one output, each file in the order of the built-in's parameters.
struct Reader<'a> {
    nums: core::slice::Iter<'a, f64>,
    words: core::slice::Iter<'a, u32>,
}

impl Reader<'_> {
    fn num(&mut self) -> f64 {
        self.nums.next().copied().unwrap_or(chartscript_maths::NA)
    }

    /// An opacity that the host can draw. What a script gives can be any number, and it can change from bar
    /// to bar.
    fn opacity(&mut self) -> f64 {
        self.width().min(1.0)
    }

    /// A width that the host can draw.
    fn width(&mut self) -> f64 {
        // The other one if it's NaN.
        self.num().max(0.0)
    }

    fn word(&mut self) -> u32 {
        self.words.next().copied().unwrap_or_default()
    }

    fn color(&mut self) -> Option<ColorId> {
        ColorId::of_word(self.word())
    }

    fn named<N: Named + Default>(&mut self) -> N {
        N::of_word(self.word()).unwrap_or_default()
    }
}

impl Output {
    /// What it draws, from the values of every output.
    pub(crate) fn drawn<'a>(&'a self, values: &'a Values) -> Drawn<'a> {
        let mut read = Reader {
            nums: from(&values.nums, self.first.nums).iter(),
            words: from(&values.words, self.first.words).iter(),
        };
        match self.kind {
            OutputKind::Plot { .. } => Drawn::Plot {
                value: read.num(),
                color: read.color(),
                width: read.width(),
                kind: read.named(),
                dash: read.named(),
            },
            OutputKind::Hline { .. } => Drawn::Hline {
                color: read.color(),
                dash: read.named(),
            },
            OutputKind::Marker { .. } => {
                let shown = read.word() != 0;
                let (shape, place) = (read.named(), read.named());
                Drawn::Marker {
                    shown,
                    at: read.num(),
                    color: read.color(),
                    shape,
                    place,
                    text: match &self.texts {
                        Texts::Marker(text) => text,
                        Texts::None | Texts::Show { .. } => "",
                    },
                }
            }
            OutputKind::Fill => Drawn::Fill {
                a: read.num(),
                b: read.num(),
                color: read.color(),
                opacity: read.opacity(),
            },
            OutputKind::PaintCandles => Drawn::PaintCandles {
                color: read.color(),
            },
            OutputKind::PaintBackground => Drawn::PaintBackground {
                color: read.color(),
                opacity: read.opacity(),
            },
            OutputKind::Show => self.cell(&mut read),
        }
    }

    fn cell<'a>(&'a self, read: &mut Reader<'a>) -> Drawn<'a> {
        let (row, column, value) = match &self.texts {
            Texts::Show { row, column, value } => (row.as_str(), column.as_str(), value),
            Texts::None | Texts::Marker(_) => ("", "", &ShownAs::Number),
        };
        Drawn::Show {
            row,
            column,
            value: match value {
                ShownAs::Number => Shown::Number(read.num()),
                ShownAs::Bool => Shown::Bool(read.word() != 0),
                ShownAs::Text(text) => Shown::Text(text),
            },
            color: read.color(),
        }
    }

    /// How many values it has in each file.
    pub(crate) const fn size(&self) -> Size {
        let (nums, words) = match self.kind {
            OutputKind::Plot { .. } => (2, 3),
            OutputKind::Hline { .. } => (0, 2),
            OutputKind::Marker { .. } => (1, 4),
            OutputKind::Fill => (3, 1),
            OutputKind::PaintCandles => (0, 1),
            OutputKind::PaintBackground => (1, 1),
            OutputKind::Show => match self.texts {
                Texts::Show {
                    value: ShownAs::Number,
                    ..
                } => (1, 1),
                Texts::Show {
                    value: ShownAs::Bool,
                    ..
                } => (0, 2),
                Texts::Show {
                    value: ShownAs::Text(_),
                    ..
                }
                | Texts::None
                | Texts::Marker(_) => (0, 1),
            },
        };
        Size {
            nums,
            words,
            texts: 0,
        }
    }
}

/// `values` from the one at `first` on.
pub(crate) fn from<V>(values: &[V], first: u32) -> &[V] {
    let start = usize::try_from(first).unwrap_or(usize::MAX);
    values.get(start..).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{Dash, Named, Place, PlotKind, Shape};
    use chartscript_check::builtins::{BUILTINS, BuiltinKind, ConstantType};

    /// The names of the built-in constants of type `ty`.
    fn names(ty: ConstantType) -> Vec<&'static str> {
        let constants = BUILTINS.iter();
        constants
            .filter(|builtin| builtin.kind == BuiltinKind::Constant(ty))
            .map(|builtin| builtin.name)
            .collect()
    }

    fn check<N: Named + core::fmt::Debug>(ty: ConstantType) {
        assert_eq!(
            N::ALL.iter().map(|(_, name)| *name).collect::<Vec<_>>(),
            names(ty)
        );
        for (word, (value, name)) in (0..).zip(N::ALL) {
            assert_eq!(N::named(name), Some(*value));
            assert_eq!(value.word(), word, "{name}");
            assert_eq!(N::of_word(word), Some(*value));
        }
        assert_eq!(N::named("close"), None);
        assert_eq!(N::of_word(8), None);
    }

    // BUILTINS.md §3: each name has a value, in the order of the table.
    #[test]
    fn each_constant_has_a_word() {
        check::<Dash>(ConstantType::Dash);
        check::<PlotKind>(ConstantType::PlotKind);
        check::<Shape>(ConstantType::Shape);
        check::<Place>(ConstantType::Place);
    }
}
