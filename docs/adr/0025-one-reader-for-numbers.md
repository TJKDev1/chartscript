# 0025: One reader for numbers

- Status: accepted
- Date: 2026-12-24
- Issue: #125

## Context

A `NUMBER` is the 64-bit float nearest its decimal value (GRAMMAR.md §2). Two pieces of code worked
that value out: the lexer, for its error on a number that's too large and for the checker, and
`read_literal` in `chartscript-maths`, for the rest. Both hand the digits to `core`'s `f64::from_str`,
which stops reading an exponent once it passes 65,536. `read_literal` avoids that by making the exponent
small first. The lexer didn't, so it got two kinds of literal wrong. With 700,000 zeros, which fit in
a script:

| Literal | Value | The lexer's |
|---|---|---|
| `1000…000e-700000` | 1 | Too large |
| `0.000…0001e700001` | 1 | 0 |

`chartscript-syntax` couldn't call `read_literal`, because ADR 0011 lets it depend on nothing, and
ADR 0013 lets only the checker and the VM use the maths crate.

## Options

1. **Fix the lexer's copy.** `chartscript-syntax` keeps no dependencies, and the rule for reading a
   number stays in two places that have disagreed once already.
2. **Let `chartscript-syntax` depend on `chartscript-maths`** and drop its copy. Whatever uses the
   syntax alone, such as a formatter, compiles the maths crate too. That one is small, and has `libm`
   as its only dependency.
3. **Move `read_literal` to `chartscript-syntax`.** The checker and the VM can reach it there. But
   ADR 0013 keeps every rule for numbers in the maths crate, and the engine could then share this one
   only by taking in the whole parser.

## Decision

Option 2. `chartscript-syntax` may depend on `chartscript-maths`, and on nothing else. Its line in the
table of ADR 0011 becomes:

| Crate | What it holds | May depend on |
|---|---|---|
| `chartscript-syntax` | Tokens, the lexer, the parser, the syntax tree, spans and syntax errors | `chartscript-maths` |

The lexer still decides where a number ends and what its unit is, and `read_literal` gives its value.

## Consequences

- Every crate reads a number with the same function, so they agree on each literal.
- `chartscript-maths` is now the bottom layer. It still depends on nothing in this repository.
- The lexer keeps some integer arithmetic for one error: the timeframe it suggests, such as `90m` for
  `1.5h`, is worked out exactly.
