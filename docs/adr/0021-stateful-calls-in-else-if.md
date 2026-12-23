# 0021: No stateful calls in an `else if` condition

- Status: accepted
- Date: 2026-12-14
- Issue: #75

## Context

LANGUAGE.md §9 and GRAMMAR.md §5 let the condition of an `if` hold a stateful call, "because the
conditions of `if` and `when` run on every bar". The condition of an `else if` doesn't: it runs
only when the conditions before it were false. GRAMMAR.md §4 parses `else if` as an `if_stmt`
inside the `else`, so it was also unclear whether its condition counts as being inside a block,
where stateful calls are banned.

QQE MOD in the corpus (`docs/corpus/qqe-mod.md`) wanted to write:

```chartscript
if crossover(index, upper[1]) {
    trend = long
} else if crossunder(index, lower[1]) {
    trend = short
}
```

Read literally, `crossunder` skips every bar where `crossover` was true, so its own "bar before"
goes stale and it can miss a cross.

## Options

1. **Only the first condition may hold one.** A stateful call in an `else if` condition is an
   error that suggests a `let` above the `if`. This matches `if … then … else if …` expressions,
   where the second condition is in a branch and already banned.
2. **Run every condition in the chain on every bar.** The code stays as written, but conditions
   the reader expects to be skipped run anyway.
3. **Hoist them silently.** The compiler runs each stateful call in a chain before the chain. Same
   result as option 2, with nothing in the source to show it.

## Decision

Option 1. A condition is checked where its `if` statement sits, and an `else if` sits inside the
`else` of the `if` before it. So the condition of the first `if` in a chain may hold a stateful
call wherever the `if` statement itself may, and every `else if` condition is inside a branch,
under the same ban as the rest of the branch. The error:

```
Line 7, column 15: `crossunder` has to run on every bar, so it can't be called in an `else if` condition, which only runs when the conditions before it were false; put it in a `let` above the `if`
```

Options 2 and 3 break the rule that what's written is what runs, which the stateful-call rules
exist to keep (LANGUAGE.md §9).

## Consequences

- QQE MOD keeps both crosses in `let`s above the `if`, which is now the only form.
- The rule is the same for `if` statements and `if` expressions, and for an `if` nested in an
  `else { … }` block and an `else if`.
- The checker treats an `else if` condition as part of the `else` branch.
