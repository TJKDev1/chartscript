# 0006: Loops, history and state inside functions

- Status: accepted, amended by [ADR 0024](0024-how-far-back-an-index-reads.md) (which indexes are
  bounded by constants)
- Date: 2026-12-13
- Issue: #67

## Context

Squeeze Momentum in the corpus (#61) writes `linreg` by hand: a function that loops `for i in
0..length` and reads `src[i]`. Three things it relies on weren't specified:

- Whether a loop in a function may use a parameter as its bound. LANGUAGE.md §9 asks for literals or
  inputs when a loop holds a stateful call, and `length` is a parameter.
- How much history the script keeps for `src[i]` when `i` is computed.
- Whether a function with no `state` of its own is stateful when it reads history or calls `ema`.

These decide whether any hand-written window, such as `correlation`, `percent_rank` or a custom
average, compiles.

## Options

1. **Ban it.** Functions can't loop over history; only built-ins can. Safe, and it blocks the scripts
   that most need functions.
2. **Treat each call as its own copy.** A function already keeps separate state for each place it's
   called (§9). Compile each call with the constants it passes, so a parameter given a constant is a
   constant inside that copy.

## Decision

Option 2.

- **A parameter is a constant at a call that passes one.** Constants are literals, inputs, and
  arithmetic on them (BUILTINS.md §2). Inside the function, a parameter counts as a constant
  wherever one is required (a loop bound, a length, an index) only if every call passes a constant
  for it. The error for a call that doesn't names the parameter and the call.
- **A function is stateful** when it declares `state`, calls a stateful built-in or function, reads
  the history of a computed expression, or reads the history of a parameter. Its calls then follow
  the placement rules for stateful calls (§9). The history of a parameter is the history of what the
  caller passed, so the call keeps it.
- **History depth.** When every index into a series is bounded by constants, as `src[i]` is in a loop
  `for i in 0..length`, the script keeps exactly that much history. Otherwise it keeps 5,000 bars,
  and reading further back gives the type's empty value (ADR 0005). The compiler warns when it falls
  back to 5,000, and names the read.

## Consequences

- The hand-written `linreg` compiles, as do other windows written as functions.
- A function called with different constants compiles to different copies. That's the same cost as
  calling it twice, which the state-per-call rule already pays.
- The checker carries constant values from call sites into function bodies.
