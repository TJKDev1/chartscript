# 0010: Names and small syntax from the corpus reviews

- Status: accepted
- Date: 2026-12-13
- Issue: #71

## Context

The readability reviews of the Pine corpus (#61) raised several small points. Each is cheap to
change before there's a compiler and expensive after.

## Decision

- **`dash:` replaces `style:`.** `kind: dots` and `style: dotted` sat side by side and got swapped.
  The line-style type is now `dash`: `dash: dotted`.
- **`offset:` everywhere, with one sign.** `plot` had `offset:`, positive to the right, and `label`
  had `bars_ago:`, positive to the left. `label`, `marker` and `plot` now all take `offset:`, positive
  to the right as in Pine: `label("PH", offset: -5, at: high[5])`. An offset is a constant: a literal,
  an input, or arithmetic on them.
- **`at:` replaces `price:` on `label`.** In a pane, the value isn't a price. A pane script must pass
  `at:`, because the default, `close`, is on the wrong scale there.
- **Input ranges read `from 2 to 200`.** `in 2..=200` read as code to traders. `from … to …` is
  inclusive, and `from [...]` still lists choices. Loops keep `0..length`, where leaving out the end
  is what a window wants.
- **Compound assignment.** `x += y`, `-=`, `*=` and `/=` mean `x = x + y` and so on. On a `state`,
  the read follows [ADR 0003](0003-state-reads-before-assignment.md): before the first assignment,
  `x += 1` is an error that suggests `x = x[1] + 1`.
- **Fractions compare and plot as their plain values.** `highest(fix, 50) * 85%` is a fraction,
  0.85 of the highest value. It can be compared with a number and plotted, as the number it equals.
  Adding a fraction to a plain number stays an error, because `close + 2%` is ambiguous.
- **`supertrend` starts `short`,** as TradingView's does, and its `line` is the lower band while
  `long` and the upper band while `short`.

`x in a..=b` as a condition was considered and left out: `a <= x and x <= b` says the same thing
in words traders already read.

## Consequences

- The docs and corpus change to the new names now, so nothing ships with the old ones.
- `to` becomes a word with a meaning only in an `input`, like `from` and `step`.
