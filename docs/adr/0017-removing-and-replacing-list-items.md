# 0017: Removing and replacing list items

- Status: accepted, amended by [ADR 0014](0014-the-vm.md) and
  [ADR 0023](0023-what-an-operation-costs.md) (what a list operation costs is now counted in the
  VM's units: 1 for the call, 1 for each argument and 1 for every 8 values it copies, and a run that changes
  a `state` list pays for the copy that rolls it back or saves it)
- Date: 2026-12-14
- Issue: #76

## Context

Lists have `push`, `at`, `size` and `clear` (BUILTINS.md §12). A script that keeps a set of live
objects needs to drop one when it's used up, or change one in place, and can do neither. Two
scripts in the second corpus batch ran into it.

Smart Money Concepts (`docs/corpus/smart-money-concepts.md`) keeps the order blocks price hasn't
closed through. To drop the used ones it copies the rest into a `let` list, clears the `state` list
and pushes them back: two loops and a second list per side for one operation. Lorentzian
classification (`docs/corpus/lorentzian-classification.md`) wants the nearest past bars. It can't
replace the farthest one kept so far, so it collects every candidate and makes one pass over all of
them per neighbour, with tie rules to tell the ones already taken from the rest.

Pine has `array.remove`, `array.set`, `array.insert`, `shift` and `pop`, and objects whose fields
can change in place.

## Options

1. **Keep lists push-only** and document the rebuild. Nothing new, but every script that keeps
   live objects pays a second list and two loops, and a nearest-k search pays a pass per neighbour.
2. **`xs.remove(i)` and `xs.set(i, item)`,** with `i` counted from the newest, like `at`. Two calls
   cover dropping, replacing and popping. Removing several items in one loop needs care, because
   removing one moves the older items up a place.
3. **A filter, `xs.keep(…)`.** It needs a condition per item, and the language has no way to pass
   one: functions aren't values and there are no lambdas. Adding either for one built-in is a
   larger change than the problem.

Option 2 also needs a rule for a list changed while `for item in xs` visits it. The loop could see
the items as they were when it started. That costs a copy of the list on every such loop, and the
script still can't say which item to remove, because `for item in xs` gives it items, not places.
Or the change could be an error.

## Decision

Option 2, and changing a list inside a `for` over that same list is an error.

```
xs.set(i, item)    Replaces the item i places back from the newest
xs.remove(i)       Removes the item i places back from the newest. Older items move up one place
```

- **Places.** `at`, `set` and `remove` take a place counted from the newest, starting at 0. A
  computed place is rounded down, as a computed history index is (ADR 0014). One that is `na`, below
  0 or past the oldest item gives the type's empty value in `at` and does nothing in `set` and
  `remove`. That matches `at` past the end, and the compiler can't check a computed place. A
  constant place that is negative or not a whole number, such as `xs.at(-1)` or `xs.remove(1.5)`, is
  a compile error, as `x[-1]` and `x[1.5]` are.
- **`set`** takes an item of the list's type, as `push` does. `push`, `set`, `remove` and `clear`
  give no value, so each is a statement of its own.
- **Which lists can change.** `push`, `set`, `remove` and `clear` work on a list declared with
  `let` or `state`. On a function's parameter, or on a call's result such as `intrabars(1m)`, they
  are an error: a function only reads its parameters (LANGUAGE.md §9), and a call's list is gone
  after the statement.
- **Copies.** A list is a value, so `let copy = pivots` copies the items, and changing one never
  changes the other. The copy has the capacity of the list it copies. No list can be assigned after
  its declaration, `let` or `state`:

  ```
  Line 12, column 5: `targets` is a list, so it can't be assigned; use `clear` and `push` to refill it
  ```

  A list's capacity is then fixed where it's declared, so the compiler lays out its memory once
  (ADR 0014), and refilling a list shows its cost in the source: a `clear`, then a `push` per item.
- **No changes inside a `for` over the same list.** Inside `for item in xs`, at any depth, `push`,
  `set`, `remove` or `clear` on `xs` is an error:

  ```
  Line 9, column 9: `blocks` can't change inside a `for` over its own items; loop over its places with `at` instead
  ```

- **Removing several items.** Loop over the places from the oldest, so removing one doesn't move
  the items not checked yet:

  ```chartscript
  let count = blocks.size()
  for n in 0..count {
      let i = count - 1 - n
      if close < blocks.at(i).bottom {
          blocks.remove(i)
      }
  }
  ```

- **Cost and rollback.** Each call costs 1 unit of fuel (LANGUAGE.md §8). A list stores a record
  as one value per field, so the extras count values (ADR 0014). `remove(i)` costs 1 more for each
  value it moves, the items older than place `i` times the fields, and `let copy = pivots` 1 more
  for each value it copies. Both are bounded by the capacity the script declared, at most 10,000
  items. On a list of records, `push`, `at`, `set` and each pass of `for item in xs` copy every
  field, so they cost 1 more for each. `push`, `set`, `remove` and `clear` mark a `state` list as
  changed, and a changed one rolls back with the rest of `state` on the open bar (LANGUAGE.md §3):
  the next run copies the saved items back and pays 1 for each value it copies.

There's no `insert`, `pop` or `shift`. `remove(0)` drops the newest item and
`remove(xs.size() - 1)` the oldest. A script that keeps the best `k` items replaces the worst with
`set`, which is what an insert into a sorted list would be used for.

## Consequences

- Smart Money Concepts drops its used blocks with one loop per side and no second list.
  Lorentzian classification keeps its nearest neighbours in one pass, replacing the farthest with
  `set`.
- The checker tracks which list each `for` visits, and rejects a change to it inside the loop. It
  also rejects assigning a list, which the old rule allowed for one declared with `let`.
- Removing from the oldest is a pattern a script has to know. The error for changing a list
  inside a `for` over it points to looping over places. A filter could still come later, on top of
  `remove`, if functions ever become values.
