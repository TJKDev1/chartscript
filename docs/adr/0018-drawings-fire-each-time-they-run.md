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

Option 3. Drawings made on the open bar roll back the way `state` does.

- **Alerts and orders keep the rule.** Each `alert`, `enter`, `exit` and `cancel` statement fires at
  most once per bar. In a loop, it fires the first time it's reached.
- **A drawing statement draws each time it runs.** A `box` in a `for` over five blocks draws five
  boxes. The cap of 500 per kind and the fuel budget bound them.
- **A key replaces from anywhere.** A drawing with a non-empty `key:` replaces this script's
  drawing of the same kind and key, whether that was drawn on an earlier bar, an earlier tick, or
  earlier in the same run. A replaced drawing counts as new for the cap, so the oldest drawings to
  go are the ones the script stopped redrawing.
- **Every run on the open bar starts from the drawings the last closed bar left,** as it starts
  from its `state` (LANGUAGE.md §3). Before any block runs, on each tick and in the final pass, the
  drawings the bar's earlier runs made are taken back, whether or not the block that made them runs
  again: new ones are removed, and the ones they replaced or pushed out past the cap come back. So
  drawings follow the latest tick, and once the bar closes they're what the final pass drew, which
  is what a reload over history draws too.
- **Which blocks run on ticks.** `on tick` and `on every tick` blocks run on ticks, and in the final
  pass too, whenever their condition allows (LANGUAGE.md §8). `on tick` can run on several ticks of
  one bar, because [ADR 0014](0014-the-vm.md) amends ADR 0002: the block runs on every tick where
  the condition holds and didn't on the last closed bar, where ADR 0002 ran it on the first only.
  Its drawings are then as provisional as those of `on every tick`: each tick takes them back and
  draws them again, so they follow the latest tick, and the final pass decides what stays. A plain
  `when`, `on close` and `on every bar` run only in the final pass. Nothing the final pass draws is
  taken back: it starts after the last undo, so every drawing it replaces or pushes out stood when
  the bar before closed, and stays gone.

**The undo log.** The script keeps one log for the open bar. A drawing added on the open bar is
logged so it can be removed, and a drawing that stood when the last bar closed is logged when it's
replaced or dropped by the cap, so it can be put back. A drawing added and then replaced or pushed
out in the same bar leaves the log again, because there's nothing to undo. So the log holds at
most 1,000 entries per kind, however many drawings a run makes: at most 500 of each kind stood
before it, and at most 500 of the new ones still stand. Undoing costs 1 unit of fuel for each
entry, charged to the run that starts with it. The final pass logs nothing, so the next bar starts
with an empty log.

The node sends the host the drawings as they stand after a run, not every call, so a key redrawn
many times in one run costs one update. Over history, when the script first loads or reruns after
a revision, the node sends the set that stands after the last bar once.

## Consequences

- Smart Money Concepts redraws each live block to the current bar with one keyed `box` in a loop.
  ZigZag's last leg follows price on the open bar.
- A loop that draws without a key adds drawings on every bar it runs, as in Pine. Over a long
  history, the cap of 500 per kind keeps the newest.
- The VM keeps one undo log for the drawings made on the open bar, at most 1,000 entries per kind.
  A run of the VM (ADR 0014) starts by undoing it, as it starts by copying back the carried state.
- The rule "each effect fires at most once per bar" now covers alerts and orders only.
  LANGUAGE.md §3 and §8 and BUILTINS.md §14 say so.
