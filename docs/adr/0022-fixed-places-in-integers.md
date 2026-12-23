# 0022: Fixed places in integer arithmetic

- Status: accepted
- Date: 2026-12-23
- Issue: #119

## Context

[ADR 0013](0013-bit-identical-numbers.md) says what numbers print as, and its "Printing" paragraph
says how. `{x:n}` and `round(x, n)` need the exact decimal of `x` to `n` places, halves away from
zero, and the paragraph planned a port of Ryū printf's fixed-precision conversion for it. That port
is several hundred lines and a table of powers, made for any number of places. We need at most 20.

For `{x}`, the paragraph takes the shortest digits from `core`'s `{:e}`. Those are always as few as
possible, but where two decimals are equally near `x`, `core` takes the larger one, and
ECMAScript, whose format ADR 0013 chose, recommends the even one. 2^-25 comes out of `core` as
`2.9802322387695313e-8`, and JavaScript engines print `2.9802322387695312e-8`.

## Options

For `{x:n}` and `round`:

1. **Port Ryū printf,** as planned. It's fast at any size and any number of places, and it's the
   most code to review.
2. **`core`'s `{:.n}`, with a carry for ties.** `core` rounds the exact value and takes ties to
   even. `x` is a tie at `n` places only if its lowest set bit is worth 2^-(n+1). `{:.(n+1)}` is
   then exact and ends in 5, so rounding away from zero is a carry over its digits. It needs a test
   for a tie and a carry over text.
3. **Integers.** Below 2^53, `x` is `s / 2^p` with a whole `s` below 2^53. `s × 10^n` is below 2^120
   for 20 places, so it fits a `u128`, and dividing by 2^p is a shift. Adding a half before the
   shift rounds halves up. From 2^53 up, every number is whole and there's nothing to round.

For `{x}`:

1. **Keep `core`'s digits,** and differ from JavaScript in the last digit of a few numbers.
2. **Ask `core` again for that many digits.** `{:.ke}` gives the nearest decimal with `k` digits
   after the point, and the even one of two. It's the answer if it reads back as `x`. If it doesn't,
   which can happen at a power of two, the first answer is the nearest that does.

## Decision

`{x:n}` and `round` use integers. The rounding is one multiplication, one shift and one addition,
all exact, and a tie needs no case of its own. It gave the same text as option 2 on 3,000,000 random numbers, 14,746 of them ties that `core`
rounds the other way, so both are correct, and option 3 is less code. `core` still prints whole
numbers from 2^53 up, whose digits are exact. `round` reads its decimal back with `core`'s
`f64::from_str`, as ADR 0013 has it.

`{x}` asks `core` twice. 1,000,000 random numbers and every power of two from the smallest normal
number up print as they do in Node.js.

This replaces how ADR 0013's "Printing" paragraph works these out. What numbers print as doesn't
change.

## Consequences

- There's no port of Ryū printf to write or keep.
- More than 20 places would need another method: with 23, twice `s × 10^n` no longer fits in a
  `u128`.
- That `core` takes the even one of two equally near decimals in `{:.ke}` isn't in its
  documentation. The tests compare `{x}` with exact arithmetic and pin 2^-25, so a toolchain that
  changes it fails them.
