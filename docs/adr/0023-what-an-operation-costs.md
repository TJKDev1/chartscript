# 0023: What an operation costs

- Status: accepted
- Date: 2026-12-23
- Issue: #120

## Context

[ADR 0014](0014-the-vm.md) bounds a script with two numbers: 250,000 operations once every function
call is expanded, and 1,000,000 units of fuel for each run of a bar. The first is meant to bound the
time to compile and the size of the program, and the second the time of a run. Both hold only if
everything a script can write inside a function or a loop costs something, in proportion to the
work.

ADR 0014's prices leave these free:

- `if`, `else if` and `when`, whose condition may be a bare name, and `return`;
- the arguments of a call, so `min(a, a, …)` costs 1 with a thousand of them;
- the fields of a `record(…)`, and copying a record, which can have 64;
- a `{…}` in a text that prints as nothing.

A script of 1 MiB can put about 100,000 `if b {}` in one function. Nested calls expand that function
up to 250,000 times within the limit, because each call counts 1. That is 25,000,000,000 steps to
compile, and as many in every run. The compiler and the VM would hang on a script that both accept.

## Options

1. **Limit the source instead:** at most so many statements in a function, arguments in a call and
   parts in a text. Each limit is one more error to explain, and the products of the limits still
   have to be worked out and kept small.
2. **Charge for every value an operation touches.** Simple to state. It charges a record copy per
   field, though the VM copies fields that sit side by side in one step. The Lorentzian script in the
   corpus copies three-field records in its inner loop, and at its largest settings it would pass
   1,000,000 units.
3. **Charge by the work:** 1 for each condition, each `return` and each value written out on its own,
   and 1 for every 8 values copied in one go.

## Decision

Option 3. This table replaces the one in ADR 0014, "Fuel":

| What runs | Units |
|---|---|
| An operator: arithmetic, comparison, `and`, `or`, `not`, `??`, `is na`, an `if` expression, `+` on text | 1 |
| The condition of an `if`, an `else if` or a `when` | 1, besides the operations in it |
| A history read, `x[n]` | 1 |
| A call of a built-in or a list method | 1, plus the extras below |
| A call of a function the script or a library declares | 1, and 1 for each argument |
| `record(…)` | 1, and 1 for each field written in it |
| `min(…)` and `max(…)` | 1 for each argument after the first, so `min(a, b)` costs 1 |
| An assignment: `let` or `state` with a value, `=`, `+=` and the other compound forms | 1 |
| A `return` with a value, and the `= …` of a one-line function | 1 |
| A `for` loop | 1 to start, and 1 for each pass |
| A text with `{…}` in it | 1 for each `{…}` |

Names, literals, brackets and fields still cost nothing. An `else if` whose condition isn't reached
costs nothing, as with any code that doesn't run.

The extras:

- **Copies:** an operation that copies a record or a list adds 1 for every 8 values it copies,
  rounded down. The values are the fields of a record, counting those of the records inside it, and
  for a list its items times their fields. This goes for an assignment, a `return`, an `if`
  expression and a history read that give a record, for `value_when` on a record, and for `push`,
  `at`, `set` and each pass of `for item in xs` on a list of records. `remove` counts the values it
  moves: the items older than the place, times their fields. Restoring a `state` list at the start
  of a run counts its values too. Reading one field, as in `p[1].price` or `xs.at(0).price`, copies
  one value, so it adds nothing.
- **Text:** a join or a text with `{…}` adds 1 for every 16 bytes it makes, rounded up.
- **Windows, inner bars and drawings:** as in ADR 0014.

**The 250,000 operations** are counted in the same units, on the expanded code: each operation once,
whether or not it runs, with the extras for copying a record. They leave out what isn't known before
the first bar or doesn't make the program larger: a window's length, the passes of a loop that isn't
unrolled, the bytes of a text and the items of a list.

So every node of the syntax tree, except names, literals, brackets and fields, costs at least 1 each
time it's expanded or runs. Those four are inside something that is counted. Brackets nest at most
256 deep (GRAMMAR.md §7), and the compiler drops them, and looks up names, once before it expands
anything.

## Consequences

- The compiler's time after its first pass over the source, the size of the program and the time of a
  run are each at most a fixed multiple of the units. #19 tests it with functions full of each of the
  constructs above, expanded up to the limit.
- Records get cheaper in lists: `at` on a list of three-field records costs 1, not 4. A record of 8
  fields or more costs a little more to assign than before.
- The Lorentzian script needs about 636,000 units at its largest settings instead of 882,000
  ([its page](../corpus/lorentzian-classification.md)).
- An `if` in a hot loop costs 1 more than before, and calling a small function costs 1 more for each
  argument and 1 for its result. The language docs and the corpus don't have a script that comes near
  the budget because of it.
- ADR 0014's bound of 64 bytes of program and registers for each operation stays, and so does its
  test. It holds for the plugin, where a reference to a text takes 8 bytes.
