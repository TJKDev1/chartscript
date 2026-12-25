//! What comes after a value: the fields, the indexes, and the `at` and `size` of a list, as in `xs.at(0).price[1]`.

use alloc::boxed::Box;

use chartscript_check::Type;
use chartscript_syntax::Span;
use chartscript_syntax::ast::{IndexSuffix, Suffix};

use super::calls::{Shape, Start, Started, moved};
use super::chain::Link;
use super::history::{HistoryOf, Read};
use super::lists::ListRead;
use super::{Lowered, Lowerer, Stop};
use crate::ir::Address;
use crate::registers::{Registers, Size};

/// Where the walk over the suffixes after a value is.
struct Walk<'a, 's> {
    /// The value so far, and what it is.
    place: Registers<Address>,
    shape: Shape<'a>,
    /// The name whose history an index reads, if it's one with nothing but fields after it.
    of: Option<HistoryOf>,
    /// Where the value is in what `of` names.
    offset: Size,
    left: &'s [Link<'a>],
}

/// A suffix that reads something, with the fields right after it.
enum SuffixRead<'a> {
    /// An item of a list, or its size.
    Item(ListRead<'a>),
    /// The history of a value, for an index at this place.
    History(Read, IndexSuffix<'a>, Span),
}

impl<'a> Lowerer<'a> {
    /// What the suffixes after the start of `started` give after `value`, which the start gave. The last may use
    /// `hint` for its result.
    ///
    /// Places in lists and indexes nest through here, and each level takes this function's native stack again. So what
    /// a suffix means is worked out in `next_read`, whose stack is free again by then, and what's kept meanwhile is in
    /// boxes.
    pub(super) fn suffixes(
        &mut self,
        value: Registers<Address>,
        started: &Started<'a>,
        hint: Option<Registers<Address>>,
    ) -> Lowered<Registers<Address>> {
        let Some(mut walk) = self.walk_from(value, started) else {
            return Ok(value);
        };
        while let Some(read) = self.next_read(&mut walk)? {
            let for_read = if walk.left.is_empty() { hint } else { None };
            walk.place = match read.as_ref() {
                SuffixRead::Item(item) => self.read_list(walk.place, item, for_read)?,
                SuffixRead::History(past, index, at) => self.read_history(past, *index, *at)?,
            };
        }
        Ok(walk.place)
    }

    /// The walk over the suffixes after the start of `started`, which gave `value`, if there are any.
    fn walk_from<'s>(
        &self,
        value: Registers<Address>,
        started: &'s Started<'a>,
    ) -> Option<Box<Walk<'a, 's>>> {
        let all = &started.chain.links;
        let first = all.len().saturating_sub(started.others);
        let left = all.get(first..).filter(|left| !left.is_empty())?;
        let of = match &started.start {
            Start::Value(base) => self.name_read(*base),
            Start::Account(field) => Some(HistoryOf::Account(*field)),
            Start::Call(..) | Start::Change(_) => None,
        };
        Some(Box::new(Walk {
            place: value,
            shape: self.start_shape(&started.start),
            of,
            offset: Size::default(),
            left,
        }))
    }

    /// Goes on with `walk` up to the next suffix that reads something. Gives that read, with `walk` at what comes after
    /// it, or `None` at the end.
    fn next_read(&mut self, walk: &mut Walk<'a, '_>) -> Lowered<Option<Box<SuffixRead<'a>>>> {
        while let Some((Link { suffix, span: at }, after)) = walk.left.split_first() {
            walk.left = after;
            let read = match suffix {
                Suffix::Field(_) if let Some(item) = self.item_of_shape(walk.shape) => {
                    let (found, rest) = self.parse_list_read((suffix, after), item, *at)?;
                    walk.left = rest;
                    walk.shape = found.shape;
                    SuffixRead::Item(found)
                }
                Suffix::Field(field) => {
                    let (by, shape) = self.field(walk.shape, *field)?;
                    walk.place = moved(walk.place, by);
                    walk.offset = walk.offset.plus(by);
                    walk.shape = shape;
                    continue;
                }
                Suffix::Index(index) => {
                    // `p[1].price` is `p.price[1]`, so only that field is read.
                    let (by, shape, rest) = self.fields(walk.shape, after)?;
                    walk.left = rest;
                    walk.shape = shape;
                    let past = Read {
                        of: walk.of.unwrap_or(HistoryOf::Computed),
                        now: moved(walk.place, by),
                        offset: walk.offset.plus(by),
                        size: self.size_of_shape(shape, *at)?,
                    };
                    SuffixRead::History(past, *index, *at)
                }
                // Only a list's methods are called after a `.`.
                Suffix::Call(_) | _ => return Err(Stop::Bug(*at)),
            };
            walk.of = None;
            walk.offset = Size::default();
            return Ok(Some(Box::new(read)));
        }
        Ok(None)
    }

    /// The type of the items of a value of `shape`, if it's a list.
    fn item_of_shape(&self, shape: Shape<'a>) -> Option<Type> {
        if let Shape::Type(ty) = shape {
            self.item_type(ty)
        } else {
            None
        }
    }

    /// Where the fields that `links` start with lead in a value of `shape`, what's there, and the links after them.
    pub(super) fn fields<'l>(
        &mut self,
        shape: Shape<'a>,
        links: &'l [Link<'a>],
    ) -> Lowered<(Size, Shape<'a>, &'l [Link<'a>])> {
        let (mut offset, mut found, mut left) = (Size::default(), shape, links);
        while let Some((
            Link {
                suffix: Suffix::Field(field),
                ..
            },
            after,
        )) = left.split_first()
        {
            let (by, field_shape) = self.field(found, *field)?;
            offset = offset.plus(by);
            found = field_shape;
            left = after;
        }
        Ok((offset, found, left))
    }
}
