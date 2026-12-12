# 0003: Write `x[1]` to read a `state` before it's assigned

- Status: accepted
- Date: 2026-12-12
- Issue: #65

## Context

A `state` carries its value from one bar to the next (LANGUAGE.md §6). In the first draft, each bar
started with the value the last closed bar left, so in

```chartscript
state stop = na
stop = if close > stop then max(stop, close - loss) else close + loss
```

every `stop` on the right is last bar's stop. Above the assignment, `stop` and `stop[1]` are the same
value; below it, they differ.

In the readability reviews of the Pine corpus (#61), the trader read this line as a circular
reference, the way a spreadsheet would. The Pine user noted that `stop` meant two things depending on
the line. The UT Bot script needed a comment to explain it.

## Options

1. **Keep it,** and explain it in hover text and the docs. Nothing in the script itself shows which
   value a read gets.
2. **Make reads before the assignment an error that suggests `x[1]`.** Every read of last bar's value
   says so with `[1]`, as Pine users already write it. The cost is the brackets.
3. **A keyword for the old value,** such as `prev stop`. Clear, but a second way to say what `[1]`
   already says.

## Decision

Option 2.

- **Before the first assignment.** In a script or function body, a bare read of a `state` that comes
  before the first statement assigning it, in the order the source is written, is an error. The error
  suggests `x[1]`.
- **After it.** A bare read gives the value assigned so far on this bar. That's last bar's value if
  the branch that assigns it didn't run.
- **History before the first bar.** On the first bar, `x[n]` for a `state` is its initial value, so
  `streak = streak[1] + 1` starts counting from the `state`'s initial value and doesn't get stuck at
  `na`.
- **Lists are exempt.** A list in `state` is changed with `push` and `clear`, can't be assigned, and
  has no history (LANGUAGE.md §5).
- **History on a name isn't a stateful call.** `x[1]` now appears inside `if` blocks and the
  branches of `if` expressions, where stateful calls are banned (LANGUAGE.md §9). The script keeps
  the history of a declared name anyway, so only history on a computed expression, such as
  `(a + b)[1]`, counts as one (#62).

The rule only looks at the order of statements, so the checker can apply it without tracing which
branches run.

## Consequences

- Every read of a previous value is visible: `stop[1]` in the script means last bar's stop.
- Pine scripts convert more directly. Pine writes `stop[1]` in the same places.
- The rule goes by source order, so `if c { x = 1 } else { y = x }` is legal, and `y` gets last bar's
  value. Writing `x[1]` there says the same thing more clearly, and the docs' examples do.
- A `state` read inside a loop body before the loop assigns it is an error too. A running total
  belongs in a `let`, which has no such rule.
- The checker records, per `state`, the position of its first assignment.
