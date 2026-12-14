# 0002: `when` fires on the bar its condition turns true

- Status: accepted, amended by [ADR 0014](0014-the-vm.md) (an `on tick` block runs on every tick
  where its condition turned true)
- Date: 2026-12-12
- Issue: #64

## Context

`when cond { … }` holds a script's effects: alerts, labels and orders (LANGUAGE.md §8). As first
drafted, it checked `cond` in each bar's final pass and ran on every bar where it held. A condition
that stayed true for ten bars sent ten alerts.

Both readability reviews of the Pine corpus (#61) read `when` as "when this becomes true" and expected
one alert. Five of the six corpus scripts wrote the change by hand to get that:
`when panic and not panic[1]`, `when side == long and side[1] == short`. Alerts are nearly always
meant this way: "tell me when RSI goes above 70".

`crossover`, `pivot_high` and the other event built-ins are already true on one bar at a time, so
scripts built on them behave the same either way.

## Options

1. **Keep running on every bar.** Explain it more loudly, and accept the hand-written `[1]` checks
   in most scripts.
2. **Run on the change, with a form for the old behaviour.** `when` runs on the bar where its
   condition turns true. `on every bar` keeps the level behaviour for the rarer case, such as a
   strategy that re-enters while a trend holds. Each `when` stores whether its condition held on the
   last closed bar.
3. **Add a word.** Keep `when` as it is and add `becomes`: `when panic becomes true`. Two forms that
   differ by one word, and the shorter form would be the rarer use.

## Decision

Option 2. `when` runs on the bar where its condition is true and wasn't on the bar before. Before the
first bar, the condition counts as false, so a condition already true on the first bar runs it.

The `on` part of a `when` takes one of:

| Form | Runs |
|---|---|
| none, or `on close` | In the final pass of a bar where the condition turned true |
| `on tick` | On the first tick where the condition is true and wasn't on the last closed bar |
| `on every bar` | In the final pass of every bar where the condition is true |
| `on every tick` | On every tick where the condition is true, so effects fire on the first such tick of each bar |

"The bar before" is always the last closed bar. A condition that flickers on the open bar doesn't
count as a new change each time it turns true, so `on tick` still fires once per bar at most.

`when` is only allowed at the top level of a script. Inside an `if` or a `for`, it wouldn't be
reached on every bar, or would be reached several times on one, and "the bar before" would mean
nothing.

## Consequences

- Scripts lose the `and not x[1]` boilerplate.
- Each `when` keeps one bool, updated in each bar's final pass, so the cost is fixed and small.
- Converting from Pine needs care. Pine's `if cond` with `alert()` runs on every bar, so a converter
  that wants exactly Pine's behaviour writes `on every bar`. Most conversions want the change.
- `every` and `bar` become words with a meaning only after `on`, like `tick` and `close`.
