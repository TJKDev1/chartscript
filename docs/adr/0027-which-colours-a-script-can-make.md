# 0027: Which colours a script can make

- Status: accepted
- Date: 2026-12-24
- Issue: #35

## Context

The compiler builds a table of every colour a script can make ([ADR 0014](0014-the-vm.md)). `fade` and
`mix` look their results up in it, and it gives each output one settings entry for each colour it can
have (LANGUAGE.md §8). ADR 0014 and [ADR 0023](0023-what-an-operation-costs.md) leave three things
open:

- **A colour that fades its own history.** ADR 0014 refuses one that's mixed from its own history,
  because each bar would make a new colour. Its text says the same of `fade`, but a `fade` replaces the
  opacity and doesn't multiply it, so this script makes two colours, `up` and `up` at 40%:

  ```chartscript
  let tint = up
  tint = if flip then up else fade(tint[1], 40%)
  ```

- **Which colours count.** A script sees them through two limits and through the settings window, so
  two compilers have to count the same ones.
- **The memory that takes.** The compiler needs the set of colours that can reach each colour value of
  the expanded code, and a hostile script can have a million such values: a choice between two records
  makes one for each of their 64 fields. With a table of 4,096 colours a set takes 512 bytes, 512 MB in
  all, and the plugin has 256 MiB.

## Options

For a colour that feeds back:

1. **Refuse every one,** as ADR 0014 says. Simple, and it refuses scripts that make a few colours.
2. **Allow `fade` and refuse `mix`.** A `fade` gives at most one new colour for each colour without its
   opacity, so the set is always finite.
3. **Allow `mix` too, until the table is full.** Almost every such script fills it.

For the memory:

1. **Keep 4,096 colours** and compress the sets, or work them out in parts. Every way we found needs
   far more code, or time that grows with the square of the script.
2. **At most 256 colours.** A set takes 32 bytes, 32 MB for a million.

## Decision

Option 2 of both.

**The limit.** A script's table holds at most 256 colours. `share` and `opacity` are constants, so a
script writes out each step of a gradient, and nobody writes hundreds. The most in the corpus is about
ten. A later version can raise the limit without breaking a script. The outputs' limit of 4,096
colours, added up over all of them, stays. The error points at a place where the script passes the
limit. If there are several, compilers may pick different ones:

```
Line 9, column 13: this script can make more than 256 colours, the most it can have; it passes the limit here
```

A setting can cause it too, as it can for the limits on operations and storage. The text is the same as
for those, whether or not a setting did it, because the limit is on the whole script.

**Which colours count.** Every colour that a value of the expanded code can have is in the table once.
Code that's never expanded makes none: the body of an unrolled loop without passes, and what follows a
`return` in the same block. Neither does a role, a hex colour or a colour input that no expanded code
reads, such as an argument the function doesn't use. Conditions aren't looked at, so both branches of an
`if` count. The sets are
the smallest that meet these rules, so it doesn't matter in which order a compiler works them out:

- A theme role or a hex colour has itself, a colour input has the colour it's set to, and `na` has
  none. An optional parameter that a call leaves out has its default.
- An `if` expression has the colours of all its branches, and `a ?? b` those of both sides.
- `fade(c, opacity)` has each colour of `c` at that opacity, and `mix(a, b, share)` one colour for each
  pair of a colour of `a` and one of `b`.
- A field of a record has the colours given to that field.
- A call has those of every `return` in its own copy of the function, and a parameter has those of its
  argument.
- A name has those of each assignment that reaches the read. An assignment, or the declaration, reaches
  a read if some way through the code leads from one to the other without another assignment to the name
  between them. A way can take any branch of an `if`, pass by an `if` without `else`, and make any number
  of passes of a loop, none included. It ends at a `return`. The copies of an unrolled loop's body
  follow each other. What follows an `if` whose branches all return never runs, but it counts, as if a
  way went past that `if`.
- `x[n]` has the colours `x` can have at the end of a run, at a `return` too, and for a `state` also
  those of its initial value. If `n` is the constant 0 it has the ones `x` has at that point, and if `n`
  isn't a constant it has both.
- A `state` starts each run with the colours of its initial value and those it can have at the end of a
  run.

So a name can be mixed with itself on the same bar, as in `c = mix(c, down, 50%)`.

**A colour that feeds back.** Through history, a `state` or an earlier pass of a loop, these rules can
lead from a value back to itself. If a way back goes through a `mix`, that's an error, also when there's a
`fade` on it. The error points at the first such `mix` that's expanded. It's one of these, the second if
only a loop leads back:

```
Line 6, column 9: this `mix` takes a colour made from its own history, so it would make a new colour on every bar; mix colours that don't depend on it
Line 8, column 13: this `mix` takes a colour that an earlier pass of the loop on line 7 made with it, so every pass would make a new colour; work out the mix before the loop, or take the colour from a name the loop doesn't assign
```

Without a `mix`, everything on the way back shares its colours, apart from the opacity that a `fade`
gives. So these sets need no repeated passes: collect the colours that come in from outside, give each
`fade` on the way those colours at its opacity, and pass both on to what's reached without another
`fade`.

**The work.** The compiler visits each colour value of the expanded code, and each way from one value to
the next, a fixed number of times. The operations don't bound them well enough. Copying 7 colours costs
1, and each place where ways through the code meet makes new values of them. The worst script we know
makes about 23 values and ways for each operation, so 250,000 operations could make more than 5,000,000.
So the compiler has a limit of its own: 1,000,000 values and ways, 4 for each operation a script can
have. The sets take at most 32 MB, and everything the compiler keeps to work them out about 100 MB.
Tests count the visits and the bytes on the worst scripts we know. The error points at the operation
that passes the limit:

```
Line 12, column 9: this script's colours take more ways through its code than the compiler can follow; it passes the limit here; choose colours in fewer places
```

A script that only chooses between records of 64 colours, 13,000 times, stays below it.

## Consequences

- [ADR 0014](0014-the-vm.md) and ADR 0023 state the new limit, and ADR 0014 no longer refuses the
  `fade`.
- An output's settings entries are the colours these rules give its colour argument. A script that
  picks a colour with a condition that never holds still gets an entry for it.
- A `mix` of a name that an ordinary loop assigns from it is refused even if the loop makes one pass,
  because the number of passes isn't known before the first bar.
- Lists of colours (#24) need a rule here: what `at` can give.
