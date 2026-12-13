# 0017: Removing and replacing list items

- Status: accepted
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

- **Places.** `at`, `set` and `remove` take a place counted from the newest, starting at 0. A place
  that isn't a whole number from 0 to `size() - 1`, `na` included, gives the type's empty value in
  `at` and does nothing in `set` and `remove`. That matches `at` past the end, and the compiler
  can't check a computed place. It also settles `at(-1)` and `at(1.5)`, which BUILTINS.md §12
  didn't cover.
- **`set`** takes an item of the list's type, as `push` does. `push`, `set`, `remove` and `clear`
  give no value, so each is a statement of its own.
- **Which lists can change.** `push`, `set`, `remove` and `clear` work on a list declared with
  `let` or `state`. On a function's parameter, or on a call's result such as `intrabars(1m)`, they
  are an error: a function only reads its parameters (LANGUAGE.md §9), and a call's list is gone
  after the statement. A list is a value, so `let copy = pivots` copies the items, and changing
  one never changes the other.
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

- **Cost and rollback.** A `state` list changed on the open bar rolls back with the rest of
  `state` (LANGUAGE.md §3). `remove` moves at most `capacity` items, and the copy rollback keeps
  holds at most `capacity`, so both stay bounded by the capacity the script declared.

There's no `insert`, `pop` or `shift`. `remove(0)` drops the newest item and
`remove(xs.size() - 1)` the oldest. A script that keeps the best `k` items replaces the worst with
`set`, which is what an insert into a sorted list would be used for.

## Consequences

- Smart Money Concepts drops its used blocks with one loop per side and no second list.
  Lorentzian classification keeps its nearest neighbours in one pass, replacing the farthest with
  `set`.
- The checker tracks which list each `for` visits, and rejects a change to it inside the loop.
- Removing from the oldest is a pattern a script has to know. The error for changing a list
  inside a `for` over it points to looping over places. A filter could still come later, on top of
  `remove`, if functions ever become values.
