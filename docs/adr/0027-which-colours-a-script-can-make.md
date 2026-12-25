# 0027: Which colours a script can make

- Status: accepted, amended on 2026-12-24 (#24: the colours of lists) and on 2026-12-25 (#24:
  the colours of copied and chosen lists)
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
  the expanded code, and a hostile script can have almost 2,000,000 such values: a choice between two
  records makes one for each of their 64 fields. With a table of 4,096 colours a set takes 512 bytes,
  1 GB in all, and the plugin has 256 MiB.

## Options

For a colour that feeds back:

1. **Refuse every one,** as ADR 0014 says. Simple, and it refuses scripts that make a few colours.
2. **Allow `fade` and refuse `mix`.** A `fade` replaces the opacity, so it gives at most one new colour
   for each role, hex colour or `mix`, whatever opacity that had. So the set is always finite.
3. **Allow `mix` too, until the table is full.** Almost every such script fills it.

For a name that's assigned again, as in `let c = up` then `if flip { c = down }`:

1. **The assignments that can reach the read,** following the ways through the code. The fewest
   colours. But the rule has to say what a way is, for branches, loops, `return` and history, and the
   places where ways meet cost memory that the operations don't bound, so it needs a limit of its own.
2. **All its assignments, wherever the read is.** One sentence. A script that uses one name for two
   colours can get a settings entry that never shows.

For the memory:

1. **Keep 4,096 colours** and compress the sets, or work them out in parts. Every way we found needs
   far more code, or time that grows with the square of the script.
2. **At most 256 colours.** A set takes 32 bytes, 64 MB for 2,000,000.

## Decision

Option 2 of each.

**The limit.** A script's table holds at most 256 colours. `share` and `opacity` are constants, so a
script writes out each step of a gradient, and nobody writes hundreds. The most in the corpus is about
ten. A later version can raise the limit without breaking a script. The outputs' limit of 4,096
colours, added up over all of them, stays. The error points at a place where the script passes the
limit. If there are several, compilers may pick different ones:

```
Line 9, column 13: this script can make more than 256 colours, the most it can have; it passes the limit here; a `mix` makes one for each pair of colours it can be given
```

A setting can cause it too, as it can for the limits on operations and storage. The text is the same as
for those, whether or not a setting did it, because the limit is on the whole script.

**Which colours count.** Every colour that a value of the expanded code can have is in the table once.
Code that's never expanded makes none: a function nothing calls, the body of an unrolled loop without
passes, and what follows a `return` in the same block. Neither does a role, a hex colour or a colour
input that no expanded code reads, such as an argument the function doesn't use. Conditions aren't looked
at, so both branches of an `if` count. The sets are the smallest that meet these rules, so it doesn't
matter in which order a compiler works them out:

- A theme role or a hex colour has itself, a colour input has the colour it's set to, and `na` has
  none. An optional parameter that a call leaves out has its default.
- An `if` expression has the colours of all its branches, and `a ?? b` those of both sides.
- `fade(c, opacity)` has each colour of `c` at that opacity, and `mix(a, b, share)` one colour for each
  pair of a colour of `a` and one of `b`.
- A field of a record has the colours given to that field.
- A call has those of every `return` in its own copy of the function, and a parameter has those of its
  argument.
- A name has the colours of everything that's assigned to it, its declaration included, wherever the
  read is. A `state`'s initial value is its declaration's. Each copy of a function has names of its own,
  and so has each copy of an unrolled loop's body, for the names declared in it.
- `x[n]` has the same colours as `x`, for any `n`, and `value_when(cond, src)` the same as `src`.
- A list has, for each field of its items, the colours of everything that `push` and `set` give it, wherever
  they stand. `xs.at(i)` and the item of a `for item in xs` have the colours of the list. `remove` and `clear`
  take none away, and a place without an item gives `na`, which has none. Each copy of a function has lists of
  its own, and so has each copy of an unrolled loop's body, for the lists declared in it.
- A copy of a list has the colours of the list it copies and of everything that's put in the copy. The original
  has none of the copy's. An `if` expression or a call that gives a list has the colours of each list it can give.

Two colours are one when they're built the same way ([ADR 0005](0005-values-of-every-type.md)). That
decides the count, and what `==` gives:

- `fade(up, 100%)` is `up`, because a written colour always has an opacity. The last two digits of a hex
  colour are its opacity out of 255, so `#7c5cffff` is `#7c5cff`, and `#7c5cff80` isn't
  `fade(#7c5cff, 50%)`.
- A `mix` has no opacity of its own until a `fade` gives it one, so `fade(mix(up, down, 50%), 100%)` isn't
  the `mix`.
- `mix(a, b, 50%)` isn't `mix(b, a, 50%)`, `mix(up, up, 50%)` isn't `up`, and neither is
  `mix(up, down, 0%)`.

**A colour that feeds back.** These rules can lead from a value back to itself, in a loop, through
history or on the same bar, as in `c = mix(c, down, 50%)`. A list is such a way too, as in
`xs.push(mix(xs.at(0), down, 50%))`. If a way back goes through a `mix`, that's an
error, also when there's a `fade` on it. In a loop or through history each `mix` could make a new colour
without end. On the same bar it couldn't, but the sets don't tell the two apart, and one fix always
works: a name of its own for the mixed colour, as in `let mixed = mix(c, down, 50%)`, that isn't
assigned back to `c`. The error points at the first such `mix` that's expanded. A script that also has too
many colours gets this error:

```
Line 6, column 9: this `mix` can take a colour it made itself, because its result goes back into a name or a list it reads; keep the result in a name of its own, as in `let mixed = mix(…)`, and don't assign that back or put it in that list
```

Without a `mix`, everything on the way back shares its colours, apart from the opacity that a `fade`
gives. So these sets need no repeated passes: collect the colours that come in from outside, give each
`fade` on the way those colours at its opacity, and pass both on to what's reached without another
`fade`. With `a = fade(b[1], 50%)` and `b = a[1]`, where `a` starts as `up` and `b` as `down`, the colours
from outside are `up` and `down`. The `fade` has both at 50%. `a` has those and `up`, and `b` has what `a`
has and `down`.

**An opacity outside 0% to 100%.** The checker refuses one that's written, and the compiler one that a
setting gives, so `fade` never gets one. The `opacity:` of an output can change from bar to bar. There
the nearest of 0% and 100% counts, and `na` draws nothing. The VM does this, so a host only gets
opacities from 0 to 1.

**The work.** The compiler keeps one value for each name and field in each copy, one for each choice and
each colour that's made, and one link for each assignment. A list counts as a name for each field of its
items that something reads or writes, and a `push`, a `set` or a copy as an assignment. An `if` expression or
a call that gives a list counts as a choice for each of those fields. Each operation that gives a list also
counts the copy of one item among the 250,000. The compiler visits each value and link a fixed number of
times. The 250,000 operations bound them, because copying 8 values costs 1 more
([ADR 0023](0023-what-an-operation-costs.md)). The worst is a copy of 63 colours for 8 operations, so there are
fewer than 8 values and 8 links for each operation, and fewer than 2,000,000 of each. The sets take at
most 64 MB. A value takes 84 bytes with its set, a link, and its places in the lists of the search and in
those that follow the registers, so everything the compiler keeps to work the colours out takes at most
170 MB. A list takes 4 bytes more for each word of its items, whether or not anything reads it, which is
at most 22 MB for as many lists as the operations allow. So they need no limit of their own. Tests count
the values, links and visits on the worst scripts we know. One of them has almost 1,900,000 values that
all lead back to each other, and the compiler keeps 148 MB for it.

## Consequences

- [ADR 0014](0014-the-vm.md) and ADR 0023 state the new limit, and ADR 0014 no longer refuses the
  `fade`.
- An output's settings entries are the colours these rules give its colour argument. A script that
  picks a colour with a condition that never holds still gets an entry for it.
- A name that's used again for another colour keeps the entry of the first, as in `let c = up` then
  `c = fade(c, 50%)`, which has `up` and `up` at 50%. An entry can be too many, and is never missing. A
  name of its own for the second colour removes it. No script in the corpus does this.
- `c = mix(c, down, 50%)` needs a second name, even where it would make one colour.
- A list that holds a colour for one item gives an output a settings entry for it, also where the output only ever
  reads another item.
