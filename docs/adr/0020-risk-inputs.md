# 0020: Risk multiples from an input

- Status: accepted
- Date: 2026-12-14
- Issue: #81

## Context

`3R` is only allowed as the value of `take:` or `trail:` (GRAMMAR.md §5), and an input takes its
type from its default, so `input reward = 3R "Target"` is an error. The moving-average cross
strategy in the second corpus batch (`docs/corpus/ma-cross-strategy.md`) wants the target as a
setting, and writes `take: stop_distance * reward` with a plain number input.

That gives the same order there, because the stop is a distance. With `stop_price:` the script has
to work out the distance itself first. And the settings window shows a bare number where traders
think in R.

The restriction exists because `R` only means something next to a stop. `3R + 1` or `3R > 2` would
need a meaning for R outside an order, and an order's R isn't known until the stop is.

## Options

1. **Keep it.** Multiply the stop distance by a number input. No new rule, but every strategy with
   a target in R repeats the distance arithmetic, and gets it wrong with `stop_price:`.
2. **Risk inputs.** `input reward = 3R from 0.5R to 10R step 0.5R "Target"` gives a value of type
   `risk`, usable only where `3R` is. `risk` stays out of arithmetic, so the reason for the
   restriction still holds.

## Decision

Option 2.

- **Declaring one.** An input whose default is an `R` literal has type `risk`. Its `from`, `to` and
  `step`, when given, are `R` literals too, and the bounds are inclusive, as for numbers. A plain
  number in their place is an error that suggests the `R` form:

  ```
  Line 14, column 45: the `step` of a risk input is a multiple of R; write 0.5R
  ```

  It can offer choices instead, `input reward = 2R from [1R, 2R, 3R] "Target"`, as a number input
  can, and each choice is an `R` literal too.

- **Using one.** A risk input's name is allowed exactly where an `R` literal is: as the value of
  `take:` or `trail:`. Like `3R`, it needs a stop in the same call, from `stop:` or `stop_price:`.
  Anywhere else it's an error:

  ```
  Line 30, column 9: `reward` is a multiple of the stop, so it can only be the value of `take:` or `trail:`
  ```

  That rules out arithmetic, comparisons, `if` expressions, `let` copies, passing it to a function,
  and printing it in text: `"Target {reward}"` is an error too, with the same message. `risk`
  already has no history (ADR 0005).
- **In the settings window** the value shows with its unit, `3R`, and the bounds and step apply as
  they do to a number.

## Consequences

- A strategy can offer its target or trail in R, and the order works the same with `stop:` or
  `stop_price:`.
- `risk` is still a type with no arithmetic. If scripts later need `reward * 2`, that's a new
  decision.
- The engine's settings schema (its ADR 0040) has no unit on a number. A risk input needs one
  shown, as a fraction input needs `%`, and #34 settles both when inputs become the node's
  settings.
