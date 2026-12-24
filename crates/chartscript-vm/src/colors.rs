//! Colours, and the table of every one a script can make (ADR 0014, "Values", and ADR 0027).
//!
//! A colour is a recipe that the host turns into pixels, because a theme decides what a role such as
//! `up` looks like. At run time it's a word: 0 for `na`, or the place of the colour in the table,
//! counted from 1. Two colours built the same way are one entry, so comparing words compares colours.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

/// The most colours a script can make (ADR 0027).
pub const MAX_COLORS: usize = 256;

/// A colour of a script: how to make it, and not what it looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Color {
    /// One the script or a setting writes.
    Written(WrittenColor),
    /// `mix(a, b, share)`: `share` of the way from `a` to `b`, mixed in OKLCH.
    Mix {
        /// The colour a `share` of 0 gives.
        a: ColorId,
        /// The colour a `share` of 1 gives.
        b: ColorId,
        /// From 0 to 1.
        share: f64,
        /// The opacity a `fade` gives the mix, from 0 to 1. `None` if none does, and then the opacity is
        /// mixed too: `share` of the way from `a`'s to `b`'s.
        opacity: Option<f64>,
    },
}

/// A theme role or an RGB colour, and its opacity.
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "a host makes one for a colour setting, and a written colour has nothing else"
)]
pub struct WrittenColor {
    /// The colour itself.
    pub paint: Paint,
    /// From 0, which can't be seen, to 1, which is opaque.
    pub opacity: f64,
}

/// A colour without its opacity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Paint {
    /// A colour of the theme.
    Role(Role),
    /// Red, green and blue, as in `#7c5cff`.
    Rgb([u8; 3]),
}

/// A role in the theme (BUILTINS.md §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Role {
    /// `up`
    Up,
    /// `down`
    Down,
    /// `accent`
    Accent,
    /// `muted`
    Muted,
    /// `warning`
    Warning,
    /// `paper`
    Paper,
}

/// A colour of a [`Program`](crate::Program): its place in
/// [`Program::colors`](crate::Program::colors).
///
/// Compiling again, even with only other settings, can number the colours differently. So save a user's
/// choice by how the colour is built, and not by this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ColorId(u32);

impl ColorId {
    /// The place, from 0.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0
    }

    /// The colour that the word `word` is, or `None` for `na`.
    pub(crate) fn of_word(word: u32) -> Option<Self> {
        word.checked_sub(1).map(Self)
    }

    /// The word it is.
    pub(crate) const fn word(self) -> u32 {
        self.0.saturating_add(1)
    }
}

impl Role {
    /// The role a script calls `name`.
    pub(crate) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "up" => Self::Up,
            "down" => Self::Down,
            "accent" => Self::Accent,
            "muted" => Self::Muted,
            "warning" => Self::Warning,
            "paper" => Self::Paper,
            _ => return None,
        })
    }
}

impl WrittenColor {
    /// The opaque colour of a theme role.
    #[must_use]
    pub const fn role(role: Role) -> Self {
        Self {
            paint: Paint::Role(role),
            opacity: 1.0,
        }
    }

    /// The colour of a literal: `#7c5cff`, or `#7c5cff80` with an opacity from 0 to 255.
    pub(crate) fn literal(text: &str) -> Option<Self> {
        let mut bytes = [0, 0, 0, u8::MAX];
        let digits = text.strip_prefix('#')?;
        for (index, place) in bytes.iter_mut().enumerate() {
            let start = index.checked_mul(2)?;
            match digits.get(start..start.checked_add(2)?) {
                Some(pair) => *place = u8::from_str_radix(pair, 16).ok()?,
                // The opacity is the only one that can be left out.
                None if index == 3 => {}
                None => return None,
            }
        }
        let [red, green, blue, alpha] = bytes;
        Some(Self {
            paint: Paint::Rgb([red, green, blue]),
            opacity: chartscript_maths::divide(f64::from(alpha), f64::from(u8::MAX)),
        })
    }
}

/// What tells one colour from another: how it's built, with numbers as their bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Recipe {
    Written(Paint, u64),
    Mix {
        a: ColorId,
        b: ColorId,
        share: u64,
        opacity: Option<u64>,
    },
}

impl Recipe {
    fn of(color: Color) -> Self {
        match color {
            Color::Written(WrittenColor { paint, opacity }) => {
                Self::Written(paint, key_of(opacity))
            }
            Color::Mix {
                a,
                b,
                share,
                opacity,
            } => Self::Mix {
                a,
                b,
                share: key_of(share),
                opacity: opacity.map(key_of),
            },
        }
    }
}

/// The bits of `number`, with one zero: `-0%` is `0%`.
fn key_of(number: f64) -> u64 {
    if number == 0.0 {
        return 0;
    }
    number.to_bits()
}

/// Every colour of a script.
#[derive(Clone, Debug, Default)]
pub(crate) struct ColorTable {
    colors: Vec<Color>,
    places: BTreeMap<Recipe, ColorId>,
}

impl ColorTable {
    pub(crate) fn colors(&self) -> &[Color] {
        &self.colors
    }

    /// The place of `color`, which gets one if it has none. `None` if the table is full.
    pub(crate) fn place(&mut self, color: Color) -> Option<ColorId> {
        let recipe = Recipe::of(color);
        if let Some(found) = self.places.get(&recipe) {
            return Some(*found);
        }
        if self.colors.len() >= MAX_COLORS {
            return None;
        }
        let id = ColorId(u32::try_from(self.colors.len()).ok()?);
        self.colors.push(color);
        self.places.insert(recipe, id);
        Some(id)
    }

    /// The colour `id` at the opacity `given`, or at the nearest from 0 to 1. `None`, which is `na`, at an
    /// opacity of `na`, and for a colour that isn't in the table.
    pub(crate) fn faded(&self, id: ColorId, given: f64) -> Option<Color> {
        if given.is_nan() {
            return None;
        }
        let opacity = given.clamp(0.0, 1.0);
        let index = usize::try_from(id.0).ok()?;
        Some(match *self.colors.get(index)? {
            Color::Written(WrittenColor { paint, .. }) => {
                Color::Written(WrittenColor { paint, opacity })
            }
            Color::Mix { a, b, share, .. } => Color::Mix {
                a,
                b,
                share,
                opacity: Some(opacity),
            },
        })
    }

    /// The colours of the table that `mix` makes of one of `a` and one of `b` with `share`.
    pub(crate) fn mixes_of(&self, a: ColorSet, b: ColorSet, share: f64) -> ColorSet {
        let mut found = ColorSet::default();
        for (place, color) in (0..).zip(&self.colors) {
            if let Color::Mix {
                a: first,
                b: second,
                share: known,
                opacity: None,
            } = *color
                && key_of(known) == key_of(share)
                && a.has(first)
                && b.has(second)
            {
                found.insert(ColorId(place));
            }
        }
        found
    }

    /// The word that `fade(color, opacity)` gives. `na` stays `na`. `None` for a colour that isn't in the
    /// table, as for [`Self::word_of`].
    pub(crate) fn fade(&self, color: u32, opacity: f64) -> Option<u32> {
        let Some(id) = ColorId::of_word(color).filter(|_| !opacity.is_nan()) else {
            return Some(0);
        };
        self.word_of(Some(self.faded(id, opacity)?))
    }

    /// The word that `mix(a, b, share)` gives: `na` if one of them is. `None` for a colour that isn't in the
    /// table.
    pub(crate) fn mix(&self, a: u32, b: u32, share: f64) -> Option<u32> {
        let pair = ColorId::of_word(a).zip(ColorId::of_word(b));
        self.word_of(pair.map(|(first, second)| Color::Mix {
            a: first,
            b: second,
            share,
            opacity: None,
        }))
    }

    /// The word of `color`, or 0 for `na`. The compiler puts every colour a run can make in the table, so
    /// `None`, for one that isn't there, is a bug.
    pub(crate) fn word_of(&self, color: Option<Color>) -> Option<u32> {
        let Some(found) = color else {
            return Some(0);
        };
        self.places.get(&Recipe::of(found)).map(|id| id.word())
    }
}

/// A set of colours of one table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ColorSet([u128; 2]);

impl ColorSet {
    /// Adds `id`.
    pub(crate) fn insert(&mut self, id: ColorId) {
        let [low, high] = &mut self.0;
        if let Some(bit) = 1_u128.checked_shl(id.0) {
            *low |= bit;
        } else if let Some(bit) =
            id.0.checked_sub(u128::BITS)
                .and_then(|above| 1_u128.checked_shl(above))
        {
            *high |= bit;
        }
    }

    /// Adds everything in `other`.
    pub(crate) fn add_all(&mut self, other: Self) {
        let [low, high] = &mut self.0;
        let [other_low, other_high] = other.0;
        *low |= other_low;
        *high |= other_high;
    }

    pub(crate) const fn has(self, id: ColorId) -> bool {
        let [low, high] = self.0;
        let bits = match id.0.checked_sub(u128::BITS) {
            Some(above) => high.checked_shr(above),
            None => low.checked_shr(id.0),
        };
        match bits {
            Some(from) => from & 1 == 1,
            None => false,
        }
    }

    pub(crate) const fn len(self) -> u32 {
        let [low, high] = self.0;
        low.count_ones().saturating_add(high.count_ones())
    }

    /// Its colours, in the order of the table.
    pub(crate) fn iter(self) -> impl Iterator<Item = ColorId> {
        let ids = (0..).take(MAX_COLORS).map(ColorId);
        ids.filter(move |id| self.has(*id))
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec::Vec;

    use super::{Color, ColorId, ColorSet, ColorTable, MAX_COLORS, Paint, Role, WrittenColor};

    fn written(paint: Paint, opacity: f64) -> Color {
        Color::Written(WrittenColor { paint, opacity })
    }

    // LANGUAGE.md §5: a colour is a role or `#7c5cff`, or `#7c5cff80` with an opacity.
    #[test]
    fn a_literal_is_its_bytes() {
        for (text, rgb, opacity) in [
            ("#7c5cff", [0x7c, 0x5c, 0xff], 1.0),
            ("#7C5CFF00", [0x7c, 0x5c, 0xff], 0.0),
            ("#01020333", [1, 2, 3], 0.2),
        ] {
            let paint = Paint::Rgb(rgb);
            assert_eq!(
                WrittenColor::literal(text),
                Some(WrittenColor { paint, opacity }),
                "{text}"
            );
        }
        for text in ["7c5cff", "#7c5c", "#7c5cfg", ""] {
            assert_eq!(WrittenColor::literal(text), None, "{text}");
        }
    }

    // BUILTINS.md §3.
    #[test]
    fn each_role_has_its_name() {
        for (name, role) in [
            ("up", Role::Up),
            ("down", Role::Down),
            ("accent", Role::Accent),
            ("muted", Role::Muted),
            ("warning", Role::Warning),
            ("paper", Role::Paper),
        ] {
            assert_eq!(Role::named(name), Some(role), "{name}");
        }
        assert_eq!(Role::named("live"), None, "the host's own");
    }

    #[test]
    fn the_mixes_of_two_sets_are_found() {
        let mut table = ColorTable::default();
        let [up, down, muted] = [Role::Up, Role::Down, Role::Muted].map(|role| {
            table
                .place(Color::Written(WrittenColor::role(role)))
                .unwrap()
        });
        let mut mix = |a, b, share, opacity| {
            let color = Color::Mix {
                a,
                b,
                share,
                opacity,
            };
            table.place(color).unwrap()
        };
        let first = mix(up, muted, 0.5, None);
        let second = mix(down, muted, 0.5, None);
        for (a, b, share, opacity) in [
            (up, muted, 0.25, None),
            (up, muted, 0.5, Some(0.5)),
            (muted, up, 0.5, None),
            (up, up, 0.5, None),
        ] {
            mix(a, b, share, opacity);
        }
        let set_of = |ids: &[ColorId]| {
            let mut set = ColorSet::default();
            for id in ids {
                set.insert(*id);
            }
            set
        };
        let found = table.mixes_of(set_of(&[up, down]), set_of(&[muted]), 0.5);
        assert_eq!(found, set_of(&[first, second]));
    }

    // ADR 0005: two colours are equal when they're built the same way.
    #[test]
    fn a_colour_has_one_place() {
        let mut table = ColorTable::default();
        let opaque = Color::Written(WrittenColor::role(Role::Up));
        let up = table.place(opaque).unwrap();
        let faded = table.place(written(Paint::Role(Role::Up), 0.0)).unwrap();
        assert_ne!(up, faded, "another opacity");
        let negative = table.place(written(Paint::Role(Role::Up), -0.0));
        assert_eq!(negative, Some(faded), "-0% is 0%");
        let mix = |a, b, share, opacity| Color::Mix {
            a,
            b,
            share,
            opacity,
        };
        let mixed = table.place(mix(up, faded, 0.5, None)).unwrap();
        for other in [
            mix(faded, up, 0.5, None),
            mix(up, faded, 0.25, None),
            mix(up, faded, 0.5, Some(1.0)),
        ] {
            assert_ne!(table.place(other), Some(mixed), "{other:?}");
        }
        assert_eq!(table.place(mix(up, faded, 0.5, None)), Some(mixed));
        assert_eq!(table.colors().len(), 6);
        assert_eq!(table.mix(up.word(), faded.word(), 0.5), Some(mixed.word()));
        assert_eq!(table.mix(0, up.word(), 0.5), Some(0), "`na` in, `na` out");
        assert_eq!(table.mix(up.word(), 0, 0.5), Some(0), "on either side");
        assert_eq!(table.fade(0, 1.0), Some(0));
        for (from, opacity, to, why) in [
            (up, 0.0, faded, "it fades"),
            (faded, 1.0, up, "it replaces"),
            (up, -0.5, faded, "0% at least"),
            (faded, 1.5, up, "100% at most"),
        ] {
            assert_eq!(table.fade(from.word(), opacity), Some(to.word()), "{why}");
        }
        assert_eq!(
            table.fade(up.word(), f64::NAN),
            Some(0),
            "no opacity, no colour"
        );
        assert_eq!(
            table.fade(up.word(), 0.7),
            None,
            "one the script can't make"
        );
        assert_eq!(table.mix(up.word(), up.word(), 0.5), None, "nor this one");
    }

    // ADR 0027: at most 256.
    #[test]
    fn the_table_holds_256() {
        let mut table = ColorTable::default();
        let color = |blue| written(Paint::Rgb([0, 0, blue]), 1.0);
        for blue in 0..=u8::MAX {
            assert!(table.place(color(blue)).is_some(), "{blue}");
        }
        assert_eq!(table.colors().len(), MAX_COLORS);
        assert_eq!(table.place(written(Paint::Rgb([1, 0, 0]), 1.0)), None);
        assert_eq!(table.place(color(7)), Some(ColorId(7)), "one it has");
    }

    #[test]
    fn a_set_holds_any_of_the_table() {
        let ids = [0, 1, 127, 128, 200, 255].map(ColorId);
        let mut set = ColorSet::default();
        for id in ids {
            assert!(!set.has(id), "{id:?}");
            set.insert(id);
            assert!(set.has(id), "{id:?}");
        }
        assert_eq!(set.iter().collect::<Vec<_>>(), ids);
        assert_eq!(set.len(), 6);
        assert!(!set.has(ColorId(129)), "the one after");
        assert!(!set.has(ColorId(256)), "none of the table");
        let mut other = ColorSet::default();
        other.insert(ColorId(2));
        other.insert(ColorId(129));
        other.add_all(set);
        assert_eq!(other.len(), 8, "both sets");
    }
}
