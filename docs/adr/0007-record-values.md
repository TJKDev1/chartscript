# 0007: Records a script can build

- Status: accepted
- Date: 2026-12-13
- Issue: #69

## Context

Built-ins return records (`bb.upper`, `bars(1d).close`), but a script couldn't make one, so a
function could return only one value. Pine scripts return several values all the time. The corpus
(#61) shows two cases:

- A hand-written Supertrend can't be a function that returns both the line and the side.
- RSI divergence calls `value_when` three times with the same condition, to keep a pivot's bar, RSI
  and price.

Lists of pivots, order blocks and zigzag points, which the next corpus batch needs, are lists of
records too.

## Options

1. **Braces:** `{line: lower, side: s}`. Familiar from other languages, but GRAMMAR.md relies on no
   expression containing `{`, so that an `if` condition ends at its block. Braces would need a new
   rule there.
2. **A built-in call:** `record(line: lower, side: s)`. It uses the named arguments the grammar
   already has.
3. **Declared types,** like Pine's `type Pivot`. Named and checked, and a new kind of declaration to
   learn.

## Decision

Option 2. `record(name: value, …)` makes a record with those fields. It needs at least one field,
and every argument is named.

- **Types are by shape.** Two records have the same type when they have the same field names, with
  the same types. Field order doesn't matter.
- **Fields hold any type except lists.** A record may hold another record.
- **Where records go:** in `let` and `state`, as function results and arguments, in lists, and as the
  branches of an `if` expression of the same shape. `==` doesn't compare them (ADR 0005).
- **History is per field.** `p[1].price` and `p.price[1]` are the same value. Before the data, each
  field gives its type's empty value. A `bars(…)` record's fields count `tf` bars (BUILTINS.md §11),
  so for `let daily = bars(1d)`, `daily[1].close` is the daily close before.
- **`value_when` takes a record,** so one call keeps several values from the same bar:
  `value_when(found_low, record(bar: bar_index, price: low[5]), occurrence: 1)`.

## Consequences

- Functions can return several values, and lists can hold structured items.
- `record` becomes a built-in name.
- Option 3 remains possible later, as names for shapes, if scripts repeat the same long records.
