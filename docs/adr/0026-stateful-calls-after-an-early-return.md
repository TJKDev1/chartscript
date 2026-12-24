# 0026: No stateful calls after an early `return`

- Status: accepted
- Date: 2026-12-23
- Issue: #124

## Context

A stateful call has to run on every bar (LANGUAGE.md §9), so it can't go inside an `if`. A `return`
inside an `if` skips the rest of the function just the same:

```chartscript
fn f(x, c) {
    if c { return 0 }
    return ema(x, 5)
}
```

`ema` misses each bar where `c` is true, so it averages only the other bars, though the script reads
as an average of them all. Until now the checker accepted it. A `let` below such a `return` has no
value on those bars, so its history has gaps, which is why a `let` in a block has no history at all.

## Options

1. **Treat what comes after an early `return` as a block.** A stateful call there is an error, and
   so is history on a name declared there. The fix is the one for an `if`: a `let` above it.
2. **Run the stateful calls anyway.** The function would go on after the `return` to keep its state
   up to date. What's written is then not what runs, which ADR 0021 turned down for `else if`.
3. **Allow `return` only at the end of a function.** Then the question doesn't come up, but a
   function that checks its input first has to nest its whole body in an `else`.

## Decision

Option 1. After a `return` inside an `if` or a `for`, the rest of the function counts as code that
doesn't run on every bar:

- A stateful call there is an error, and so is a read of a computed value's history.
- A `let` declared there has no history.
- A `state` can't be declared there. It would start on whichever bar first gets past the `return`,
  the reason it can't be declared in a block. Assigning one there is fine: it keeps its value on the
  bars where the line doesn't run.
- A `for` with a `return` in it may end after any pass, so a stateful call anywhere in its body is an
  error, above the `return` too. Its own header is read before the first pass, so it may hold one.

For the function above, below a script's two header lines, the error is:

```
Line 5, column 12: `ema` has to run on every bar, so it can't be called after an `if` with a `return` in it, which ends the function on some bars; put it in a `let` above that `if`
```

## Consequences

- A function with an early `return` makes its stateful calls first, in `let`s at the top.
- A `return` that isn't in a block changes nothing: it ends the function on every bar.
- The history pass and the placement pass both find early `return`s with `EarlyReturns`, so they
  agree on what comes after one.
