# 0005: History, `na` and equality for every type

- Status: accepted
- Date: 2026-12-13
- Issue: #63

## Context

`na` was defined only for numbers (LANGUAGE.md §5), but scripts need answers for other types too:

- `panic[1]` on the first bar reads past the data. §5 said that gives `na`, which a `bool` can't
  hold. Every condition that looks at the bar before depends on the answer.
- A plot colour of `na` leaves a gap (BUILTINS.md §13), and `show` defaults to `color: na`, but the
  type of `if c then up else na` wasn't defined.
- `side == long` and comparing two colours weren't defined: §7 covered numbers only.
- `state side = flat` uses a type name as a variable name, and nothing said whether that's allowed.

## Options

1. **An `na` for every type.** Every type gets a missing value, and every operation says what it does
   with one. The most general, and every `if` on a `bool` then needs a rule for `na`.
2. **An empty value per type, with `na` only where a value can really be missing.** `na` stays for
   numbers and gains colours, where "no colour" is a real choice. Other types get an ordinary value
   for "before the data": `false`, `flat`, empty text.

## Decision

Option 2.

- **`na` belongs to `number` and `color`.** A colour of `na` draws nothing, or lets the layer below
  show through. `if c then up else na` is a `color`. `is na`, `is not na` and `??` work on both.
- **History before the data** gives the type's empty value: `na` for numbers and colours, `false` for
  `bool`, `flat` for `side`, and `""` for `text`. A `state` still gives its initial value
  ([ADR 0003](0003-state-reads-before-assignment.md)). The other types (`dash`, `kind`, `shape`,
  `place`, `timeframe`, `fraction`, `risk`, `symbol`) are settings rather than data, and `x[n]` on
  them is an error, even when an `if` expression picks between two of them. `value_when` reads the past
  too, so its `src` follows the same rule (added 2026-12-24). A list's items follow it as well, because a
  list gives the empty value past its end (added 2026-12-24, #169).
- **A list's `at` past the end** gives the same empty value, field by field for a record. Before,
  it stopped the script for anything but numbers.
- **A bare `na` initialiser,** as in `state c = na`, takes its type from what the name is later
  assigned or used as, and is a `number` when nothing says otherwise.
- **Any other value whose type nothing says,** such as an item of a list that nothing is put in, is a
  `number` too, or a record of the fields the script reads from it (added 2026-12-24, #24). So a script
  that reads `xs.at(0).price` before it has a `push` gets `na`. A record that would need more than 64 fields, or
  would hold itself, is an error, also in a function that's never called: no call can pass one.
- **`==` and `!=`** work on two values of the same type, except lists and records. Two colours are
  equal when they're built the same way: the same role or hex value, the same opacity, and the same
  mix. A role and a hex value are never equal, because the theme decides what the role looks like. With `na` on either
  side, `==` is `false`, as for numbers.
- **`<`, `<=`, `>` and `>=`** work on numbers and fractions, and a fraction compared with a number is
  its plain value (ADR 0010).
- **Type names aren't reserved.** `number`, `bool`, `text`, `color`, `dash`, `kind`, `side` and the
  rest only mean a type after `:` in a parameter, so `state side = flat` is fine.

## Consequences

- `when panic` and `x and not x[1]` need no special case on the first bar.
- `paint_candles(if close > open then up else na)` colours only the up bars, which is the layering
  that LANGUAGE.md §8 describes.
- `if` on a `bool` never meets a missing value.
