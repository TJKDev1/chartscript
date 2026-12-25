# 0023: What an operation costs

- Status: accepted, amended by [ADR 0027](0027-which-colours-a-script-can-make.md) (at most 256 colours
  in a script, not 4,096) and on 2026-12-24 (#24: the run that changes a `state` list pays for its copy; #28:
  `pow` costs 2 more than its call) and on 2026-12-25 (#24: an operation that gives a list counts one item)
- Date: 2026-12-23
- Issue: #120

## Context

[ADR 0014](0014-the-vm.md) bounds a script with two numbers: 250,000 operations once every function
call is expanded, and 1,000,000 units of fuel for each run of a bar. The first is meant to bound the
time to compile and the size of the program, and the second the time of a run. Both hold only if
everything a script can write costs something, in proportion to the work.

ADR 0014's prices leave these free:

- `if`, `else if` and `when`, whose condition may be a bare name, and `return`;
- the arguments of a call, so `min(a, a, …)` costs 1 with a thousand of them;
- the fields of a `record(…)`, and copying a record, which can have 64;
- a `{…}` whose value prints as nothing, because text is charged only for its bytes;
- saving the `state` a run changed, when a list of 10,000 items is copied for one `set`.

A script of 1 MiB can put about 100,000 `if b {}` in one function. Nested calls expand that function
up to 250,000 times within the limit, because each call counts 1. That is 25,000,000,000 steps to
compile, and as many in every run. The compiler and the VM would hang on a script that both accept.

## Options

1. **Limit the source instead:** at most so many statements in a function, arguments in a call and
   parts in a text. Each limit is one more error to explain, and the products of the limits still
   have to be worked out and kept small.
2. **Charge for every value an operation touches.** Simple to state. It charges a record copy per
   field, though the VM copies fields that sit side by side in one step. The Lorentzian script in the
   corpus copies three-field records in its inner loop, and at its largest settings it would pass
   1,000,000 units.
3. **Charge by the work:** 1 for each condition, `return`, argument and `{…}`, and 1 for every 8
   values copied in one go.

For calls, a price of 1 with exceptions for functions, `record`, `min` and `max` was considered too.
It saves the Lorentzian script about 110,000 units, and leaves the reader to look up which call is an
exception.

## Decision

Option 3, with one price for every call. The prices below replace ADR 0014's table under "Fuel", the
paragraph after it, its extras for text and lists, and its statement that copying the carried state,
writing the rings and saving lists cost nothing. The rest of that section stands.

| What runs | Units |
|---|---|
| An operator: arithmetic (a leading `-` included, so `-5` costs 1), comparison, `and`, `or`, `not`, `??`, `is na`, `is not na`, an `if … then … else` expression, `+` on text | 1 |
| The condition of an `if` statement, its `else if` or a `when` | 1, besides the operations in it |
| A history read, `x[n]` | 1 |
| A call, of a built-in, a list method or a function | 1, 1 for each argument written, and what a function's body runs |
| An assignment: `let` or `state` with a value, `=`, `+=` and the other compound forms | 1 |
| A `return`, and the `= …` of a one-line function | 1 |
| A `for` loop | 1 to start, and for each pass 1 and what its body runs |
| A text with `{…}` in it | 1 for each `{…}` |

Inputs, names, literals, brackets and reading a field cost nothing. A `state`'s first value is worked out on
every run, because it may hold a stateful call, so it costs the same on every run. So do the
operators in a constant, as in `sma(close, n * 2)`. The condition of a `when` is worked out on every
tick, also for a `when` that acts only when the bar closes.

The extras:

- **Copies:** an operation that copies a record or a list adds 1 for every 8 values it copies,
  rounded down for each operation. A record's values are its fields, with a record inside it counted
  as its own fields. A list's are its items times their fields.
  - An assignment, a `return`, an `if` expression, a history read and `value_when` copy the record
    they give, and `record(…)` each record given to it as a field.
  - `push`, `at`, `set` and each pass of `for item in xs` copy one item, whether or not the place is
    in the list.
  - `let copy = xs` copies the whole list, and `remove` the items older than the place. `state copy = xs`
    pays for the whole list on every run, as any `state` does for its first value, though only the first
    bar copies it.
  - Passing a value to a function copies nothing, because the call is expanded in place and a
    parameter can't be assigned. Reading a field, as in `p[1].price` or `xs.at(0).price`, copies
    that field alone.
  - A list that a `return` or an `if` expression gives isn't copied either, because nothing can
    change it before it's read. The one exception is a `for` written directly over a call of a
    function the script or a library declares, or over an `if` expression, as in
    `for x in pick(c, xs, ys)`. Its body could change the original, so it copies the list first, and
    pays for it. A `for` over a name doesn't copy: the body can't change that list, and a function
    can't change a list it was passed. Nor does one over `intrabars(…)`, which no script can change.
- **Text:** a join or a text with `{…}` adds 1 for every 16 bytes of the text it gives, rounded up. `==`
  and `!=` on text add 1 for every 16 bytes of the shorter side, rounded down, also when both sides are
  the same text. A drawing with a `key:` adds 1 for every 16 bytes of the key, rounded down.
- **`pow`:** 2 more than its call, so `pow(x, y)` costs 5. No operation should take more than about 1 µs in WASM
  for each unit it costs (#157). At its slowest, for a result close to the middle between two numbers, `pow`
  takes 4.9 µs, and nothing in the script says when that happens. So the price is the same for every `pow`,
  though an ordinary one takes 1 µs. `exp` and `log` take 0.7 µs at most, so the 2 for their call covers them.
- **Windows, inner bars and drawings taken back:** unchanged. ADR 0014 gives them under "Window
  built-ins", "`intrabar_delta` and `intrabar_high_time`" and "Drawings". `sma(close, 50)` costs 53:
  the call, two arguments and the window.

**Keeping state.** Each run, and each pass over a bar of a `bars(…)` clock, starts by paying for the
state it keeps:

- 1, and 1 for every 8 values, rounded down once for the total. The values are those of its `state`
  variables that aren't lists, one for each `when`, and those of each series whose history the script
  reads. A series counts once however often it's read, and a record counts only the fields read with
  history. A `state` read with history counts as both. `equity` and the fields of `position` count too,
  because the script keeps their history. Bar fields and fields of `bars(…)` don't count, because the
  engine keeps theirs, and neither do constants such as `long`, which are the same on every bar. A
  parameter read with history counts in each call, even when it's passed a bar field, because each call
  keeps its own copy (LANGUAGE.md §9). A run counts what's on the
  chart's clock, and a pass what's on its own. This price is the same on every run. The 250,000
  operations keep it below 250,000 units, because an operation declares or reads fewer than 8 values
  for each unit it costs.

**Changing a `state` list.** The first `push`, `set`, `remove` or `clear` that a run, or a pass over a bar of a
clock, makes on a `state` list adds 1 for every 8 values the list held when the last bar closed, rounded down.
It adds them whether or not the call finds an item to change, and pays before anything changes. That covers
the one copy the change causes. After a tick the saved items are copied back, and those are the ones it paid
for. When the bar closes, the items are saved. There can be more by then, but only as many as the run pushed,
and each `push` has paid at least 2, and 1 for every 8 values of its item.

Until 2026-12-24 this ADR had the next run pay. A closing run after ticks that changed a list then cost more
than the same run on a reload, which has no ticks, so it could run out of fuel where the reload doesn't. ADR
0014 promises that both stop on the same final passes. Now what a run pays depends only on its bar and on what
the last closed bar left.

A clock's second copy (ADR 0014, "Clocks") leaves its `state` lists out. A list is copied into it only
when a pass first changes that list, and that change pays for the copy.

**The 250,000 operations** are counted in the same units on the expanded code, whether or not an
operation runs. An unrolled loop counts 1 to start, and 1 and its body for each pass. Any other loop
counts 1 to start and one pass, and over a list of records that pass includes the copy of one item.
What comes after a `return` in the same block counts nothing, because it can never run and nothing is
compiled for it.
The extra for copying a record counts.

An operation that gives a list counts the copy of one item too: `list(…)`, a copy, and each branch of an `if`
expression and each `return` that gives one. A branch or a `return` that is itself an `if` expression or a call
counts it only there. A run doesn't pay for that item. The compiler works out
which colours each field of a list's items can have, so it keeps as much for such a list as for a record, and
[ADR 0027](0027-which-colours-a-script-can-make.md) promises fewer than 8 values and 8 links for each operation.
Until 2026-12-25 these counted 1, and a script of `if` expressions over lists of 64 colours could have
made the compiler keep 64 for each.

These don't count, because they aren't known before the first bar or
don't make the program larger: a window's length, inner bars, the bytes of a text, the items of a
list, drawings taken back and the price of keeping state.

**Colours.** `fade` and `mix` of a colour chosen at run time look the result up. The compiler keeps
one table for the whole script, with one entry for each colour built from others, found by how that
colour is built: for `fade`, the colour without its opacity and the new opacity, and for `mix`, the
two colours and the share. So the cap of 256 colours bounds it
([ADR 0027](0027-which-colours-a-script-can-make.md), which lowered it from 4,096). With 4,096, a table for each
call, as ADR 0014 can be read, could reach 2 GB, and one found by the colour given to `fade` could need
4,000,000 entries for 2,000 colours.

A plot offers a settings entry for each colour it can have, and a script can have thousands of plots.
So each output counts the different colours its colour argument can give, a default included and `na`
left out, and added up over all outputs they number at most 4,096. The error points at the first
output, in source order, that passes the limit:

```
Line 9, column 1: the colours of this script's outputs, counted again for each output, can come to more than 4,096, the most they can; they pass the limit here; use fewer outputs, or give them fewer colours
```

So every statement and every operation costs at least 1 each time it's expanded or runs. What stays
free (inputs, names, literals, brackets, reading a field, `else` and the braces of a block) is always part of
something that's counted. Before it expands anything, the compiler looks up every name and drops the
brackets, so neither is repeated for each copy.

## Consequences

- The compiler's time after its first pass over the source, the size of the program and the time of a
  run are each at most a fixed multiple of the units. #19 and #20 test it with functions full of each
  of the constructs above, expanded up to the limit.
- An operation takes at most 192 bytes of program and registers, not ADR 0014's 64: a copy of 7
  values costs nothing extra and takes 56 bytes for its registers alone. That's 48 MiB at the limit,
  and leaves the plugin about 107 MiB for its inputs (ADR 0014, "What the plugin holds"). The test
  of the compiler checks the new bound.
- Loading history is counted in units (ADR 0014), so a step of the load is now bounded too, however
  large the lists a script keeps.
- The Lorentzian script needs about 747,000 units at its largest settings instead of 882,000
  ([its page](../corpus/lorentzian-classification.md)).
- `at` on a list of three-field records costs 2, not 4. An `if` statement in a hot loop costs 1 more
  than before, and a call 1 more for each argument. Every script in the corpus still fits.
