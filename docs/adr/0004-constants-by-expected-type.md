# 0004: Built-in constants are found by the type a place expects

- Status: accepted
- Date: 2026-12-12
- Issue: #66

## Context

Colour roles, line styles, plot kinds and sides are bare names (BUILTINS.md §3): `up`, `down`,
`accent`, `muted`, `warning`, `paper`, `solid`, `dashed`, `dotted`, `line`, `histogram`, `area`,
`dots`, `steps`, `long`, `short` and `flat`. Built-in names couldn't be declared again, so
every one of these was taken from scripts.

The first corpus draft (#61) hit this straight away: `let line = …` for the Supertrend line is an
error. `up`, `down` and `long` are words traders want for their own values too.

## Options

1. **Keep them reserved,** with an error that suggests another name. Simple, and the list of taken
   words keeps growing with every new constant.
2. **Look them up by the expected type.** Where a place expects a `color`, a `kind`, a `style` or a
   `side`, the constant of that type wins. Elsewhere a script's own name wins, and with no such name,
   the constant does. The checker has to pass the expected type down into expressions.
3. **Prefix them,** as `.line` or `kind.line`. Never ambiguous, and noisier in every script.

## Decision

Option 2. A name in BUILTINS.md §3 is found this way:

1. Where the place expects one of the constant types, and a constant of that type has the name, it's
   the constant. Such places are a parameter of that type (`kind:`, `color:`, the side of `enter` and
   `exit`), the other side of `==` or `!=` with a value of that type, and the other branch of an `if`
   expression with a branch of that type. So are the right side of `=`, a compound assignment or a
   declaration for a name of that type, and `return` in a function whose result has that type. For an
   `if` expression with no expected type from outside,
   branches the script doesn't declare are resolved first, and give the type for the rest.
2. Otherwise, if the script declares the name, it's the script's. So it is where nothing above says yet what
   the place takes: with `let up = close > open` and `state c = na`, the `up` in `c = up` is the script's.
3. Otherwise it's the constant.

A script may declare any of these names, except as a value of the constant's own type. Every
declaration counts: `let`, `state`, `input` and a function's parameters. `let up = #00ff00` is an
error, because `color: up` would then be ambiguous. The error suggests another name.

`all`, which only appears in `exit(all)`, stays reserved.

The constant names are all different, so rule 3 never has two to pick from. The bar's fields
(`open`, `high`, `low`, `close`, `volume` …) and the built-in functions stay reserved.

## Consequences

- `let line = …`, `let up = close > open` and `let long = …` are allowed.
- `plot(line, "Line", kind: line)` reads the script's `line` for the value and the constant for
  `kind:`. That's legal but confusing to read, so the checker warns when one call uses the same word
  both ways.
- The checker passes an expected type into expressions where it knows one. The rules above list
  every such place.
- New constants no longer take names away from existing scripts unless they share a type with them.
