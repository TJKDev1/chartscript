//! The digits of whole numbers too long for an integer type.

use core::fmt;

use crate::binary::whole_parts;

/// One more than the largest chunk, which has nine digits.
const CHUNK: u64 = 1_000_000_000;

/// The largest number has 309 digits.
const MOST_CHUNKS: usize = 35;

/// How often all the chunks double in one go. What the last one carries is then below [`CHUNK`].
const DOUBLINGS: u32 = 29;

/// The exact value of `|x|` from 2^52 up, in chunks of nine digits, the lowest first.
///
/// `core` prints the same digits, but works them out one by one. For the largest number that takes 37 µs
/// on WASM, and this 2 µs, so that a text costs about as much time as a script pays for (ADR 0022).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Whole {
    chunks: [u32; MOST_CHUNKS],
    length: usize,
}

impl Whole {
    /// The exact value of `|x|`, or `None` if it's below 2^52 or `x` isn't finite.
    pub(crate) fn of(x: f64) -> Option<Self> {
        let (significand, doublings) = whole_parts(x)?;
        let mut whole = Self {
            chunks: [0; MOST_CHUNKS],
            length: 0,
        };
        let above = whole.push(significand)?;
        whole.push(above)?;
        let step = usize::try_from(DOUBLINGS).ok()?;
        for done in (0..doublings).step_by(step) {
            let carried = whole.double(doublings.saturating_sub(done).min(DOUBLINGS))?;
            if carried > 0 {
                whole.push(carried)?;
            }
        }
        Some(whole)
    }

    /// Adds the lowest nine digits of `value` as the highest chunk, and gives what's above them.
    fn push(&mut self, value: u64) -> Option<u64> {
        let (above, chunk) = split(value)?;
        *self.chunks.get_mut(self.length)? = chunk;
        self.length = self.length.saturating_add(1);
        Some(above)
    }

    /// Doubles it `times` times, at most [`DOUBLINGS`], and gives what the highest chunk carries.
    fn double(&mut self, times: u32) -> Option<u64> {
        let mut carried = 0_u64;
        for place in self.chunks.get_mut(..self.length)? {
            let doubled = u64::from(*place).checked_shl(times)?;
            (carried, *place) = split(doubled.saturating_add(carried))?;
        }
        Some(carried)
    }
}

/// The part of `value` above its lowest nine digits, and those digits.
fn split(value: u64) -> Option<(u64, u32)> {
    let chunk = u32::try_from(value.checked_rem(CHUNK)?).ok()?;
    Some((value.checked_div(CHUNK)?, chunk))
}

impl fmt::Display for Whole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut chunks = self.chunks.iter().take(self.length).rev();
        if let Some(highest) = chunks.next() {
            write!(f, "{highest}")?;
        }
        chunks.try_for_each(|chunk| write!(f, "{chunk:09}"))
    }
}
