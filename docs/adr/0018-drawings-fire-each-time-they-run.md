# 0018: Drawings fire each time they run

- Status: accepted
- Date: 2026-12-14
- Issue: #77

## Context

Each effect statement fires at most once per bar (LANGUAGE.md §3 and §8). For alerts and orders
that's right: they leave the script and can't be taken back, and a condition that holds for many
ticks should send one alert. Labels, segments and boxes can be replaced, and a key already says
"this replaces the last one" (ADR 0009).

Two scripts in the second corpus batch need drawings to do more:

- **Smart Money Concepts** (`docs/corpus/smart-money-concepts.md`) wants to stretch every live
  order block to the current bar, with one `box` call in a `for` over its list and a key per
  block. Under the rule, that statement fires once per bar, so only the first box is redrawn.
- **ZigZag** (`docs/corpus/zigzag.md`) draws its unconfirmed last leg with `key: "leg"`.
  `on every tick` fires on the first tick of a bar only, so the leg can't follow price on the open
  bar as Pine's does. It moves once per bar, at the close.

## Options

1. **Keep the rule.** A script redraws one box per bar per statement, and live legs move at the
   close.
2. **Count keyed drawings by key.** A drawing with a key fires at most once per bar for each key,
   and under `on every tick` replaces itself on every tick. Unkeyed drawings, alerts and orders
   keep the rule. An unkeyed drawing in a loop then still draws only its first item, so a script
   marking three targets on one signal has to invent keys for them, and keys replace across bars,
   which those targets don't want.
3. **Lift the limit for all drawings,** relying on the cap of 500 per kind. Loops work. On its own
   it piles up copies on the open bar: an unkeyed label under `on every tick` would be added again
   on every tick.

## Decision

Option 3, with drawings on the open bar rolled back the way `state` is.

- **Alerts and orders keep the rule.** Each `alert`, `enter`, `exit` and `cancel` statement fires at
  most once per bar. In a loop, it fires the first time it's reached.
- **A drawing statement draws each time it runs.** A `box` in a `for` over five blocks draws five
  boxes. The cap of 500 per kind and the fuel budget bound them.
- **A key replaces from anywhere.** A drawing with a non-empty `key:` replaces this script's
  drawing of the same kind and key, whether that was drawn on an earlier bar, an earlier tick, or
  earlier in the same run. A replaced drawing counts as new for the cap, so the oldest drawings to
  go are the ones the script stopped redrawing.
- **Drawings from `on every tick` are provisional.** It's the only form whose block can run on
  several ticks of one bar. Before its next run on the same bar, and in the bar's final pass whether
  the block runs there or not, the drawings its earlier runs on this bar made are taken back: new
  ones are removed, and the ones they replaced come back. So its drawings follow the latest tick,
  and once the bar closes they're what the final pass drew, which is what a reload over history
  draws too.
- **The other forms are unchanged.** A plain `when`, `on close` and `on every bar` run only in the
  final pass. `on tick` runs on one tick, and its drawings stay.

The node sends the host each bar's drawings as they stand after a run, not every call, so a key
redrawn many times in one run costs one update.

## Consequences

- Smart Money Concepts redraws each live block to the current bar with one keyed `box` in a loop.
  ZigZag's last leg follows price on the open bar.
- A loop that draws without a key adds drawings on every bar it runs, as in Pine. Over a long
  history, the cap of 500 per kind keeps the newest.
- The VM keeps, for each `on every tick` block, what its runs on the open bar drew and replaced,
  so it can take them back. That log is bounded by the drawings one run can make.
- The rule "each effect fires at most once per bar" now covers alerts and orders only.
  LANGUAGE.md §3 and §8 and BUILTINS.md §14 say so.
