# 0014: The VM

- Status: accepted, amended by [ADR 0023](0023-what-an-operation-costs.md) (what each operation
  costs, what the 250,000 operations count, the bytes an operation takes and the colours of outputs)
  and [ADR 0027](0027-which-colours-a-script-can-make.md) (which colours a script can make, at most 256),
  and on 2026-12-24 and 2026-12-25 (#24: how lists are stored and changed, and then how they're copied
  and chosen) and on 2026-12-25 (#25: how texts are held, let go of and counted)
- Date: 2026-12-14
- Issue: #7

## Context

A compiled script runs once per bar, and again on every tick of the open bar, each time starting
from the `state` the last closed bar left (LANGUAGE.md §3). A chart loads tens of thousands of bars
of history, and a live chart sends several ticks a second, so a run must be cheap and so must
starting a run over. The VM runs inside the `script.chartscript` WASM plugin, in `no_std` and safe
Rust, on scripts that strangers write.

What the language already fixes:

- Types are known at compile time, including every record's fields (ADR 0007).
- A function can't call itself, directly or through others (LANGUAGE.md §9).
- A stateful call keeps its own state for each place it's called, and inside a `for` it needs
  constant bounds, so the number of copies is fixed (§9, ADR 0006).
- A parameter that every call passes a constant for is a constant, so a function compiles to one
  copy per set of constants (ADR 0006).
- `na` belongs to numbers and colours; the other types have an empty value instead (ADR 0005).
- Lists have a fixed capacity of at most 10,000 (BUILTINS.md §12).
- Numbers are finite binary64 or the canonical NaN (ADR 0013).
- Each stateful built-in call holds a kernel from the engine's `achart-indicator-maths`. `peek`
  gives the open bar's output without changing the kernel, and `push` takes a closed bar
  (ADR 0012).
- A value on a `bars(…)` clock steps once per bar of that clock (ADR 0019).
- Labels, segments and boxes draw each time they run, and roll back on the open bar (ADR 0018).

The script becomes one node of the engine's graph (LANGUAGE.md §12). The engine's fuel counts differ
between WASM backends (engine ADR 0005), so the engine's fuel can't stop a script at the same place
on every machine. A language version also promises the same outputs on every app that supports it
(ADR 0016), so no limit a script can hit may depend on how a compiler translates it.

## Options

**How code runs.**

1. **Walk the checked tree.** No compile step, but every node is a pointer chase and a match, and
   the walk recurses.
2. **A stack machine.** Easy to compile to, but `a + b` becomes three instructions, and every value
   goes through the stack.
3. **A register machine.** Each instruction names where it reads and writes, so `a + b` is one
   instruction. A register machine runs 47% fewer instructions than a stack machine for the same
   work (Shi et al., "Virtual Machine Showdown: Stack Versus Registers", 2005). Since types and
   sizes are all known at compile time, the compiler can assign every register itself.

**How values are stored.**

1. **One tagged value type** for everything, 16 bytes or more with a tag the VM checks on every
   operation.
2. **One register file per kind of value,** with typed instructions. The checker has already proved
   the types, so no tag is needed.

**How colours are stored.**

1. **As values computed at run time,** such as 32-bit RGBA. Any colour arithmetic works. But a
   theme role such as `up` is a token the host resolves when it draws (LANGUAGE.md §12), so the
   script would fix the theme's colours into its outputs, and a plot couldn't offer a settings entry
   for each of its colours (LANGUAGE.md §8).
2. **As indexes into a table** of the colours the script can make, which the compiler builds.
   Colours stay recipes the host resolves, and the table is the list of a plot's colours. A colour
   mixed from its own history would add an entry on every bar, so the table needs a cap.

**How a tick starts over.**

1. **Clone the VM's memory** before each tick. Simple, and its cost grows with history and lists.
2. **An undo log** of every write to carried state. Cost grows with the writes, but every write
   needs a check, and a bug in the log corrupts state silently.
3. **Keep carried state small and copy it.** History is only written when a bar closes, so ticks
   never touch it, and kernels only change on `push`. What a tick can change is a few hundred values
   plus the lists it changed.

**How functions run.**

1. **Call shared code** with a frame and a base for its state. Code stays small, but state, history
   and loop copies all need addresses computed at run time.
2. **Expand every call in place.** Every register, state slot and history buffer gets a fixed
   address, and the VM needs no calls or frames. Code grows with each call, so it needs a limit.

**What fuel and the limits count.**

1. **The VM's instructions and registers.** Cheap to count, but then the compiler decides which
   scripts run: a better register allocator, or one instruction fused from two, moves where a script
   runs out, and the same script could run in one app and stop in another with the same language
   version.
2. **Operations of the source,** counted on the checked tree once calls are expanded: operators,
   calls, assignments, history reads and loop passes, and for memory, the storage the script
   declares. The compiler can then change its output freely within a version, and the VM charges
   each block of instructions the units of the source it came from.

## Decision

A register machine with one register file for each kind of value, colours as indexes into a capped
table, carried state that only a run that closes the bar writes, every function call expanded in place, and fuel and
limits counted in operations and storage of the source. The sections below fix the rest.

### Values

The VM has three register files. Records are split into one register per field, recursively, so
no record exists at run time.

| File | Holds | Encoding | Empty value |
|---|---|---|---|
| `num` (`f64`) | `number`, `fraction`, `risk` | ADR 0013 | `na`: the canonical NaN |
| `word` (`u32`) | `bool`, `side`, `color`, `dash`, `kind`, `shape`, `place`, `timeframe`, `symbol` | See below | 0 |
| `text` (`Arc<str>`, or none for `""`) | `text` | UTF-8, at most 1,024 bytes | `""` |

In the `word` file, `bool` is 0 for `false` and 1 for `true`, and `side` is 0 for `flat`, 1 for
`long` and 2 for `short`. A colour is an index into the script's colour table, and 0 is `na`. The
other types are indexes into tables the compiler builds. Every type that has history has 0 as its
empty value (ADR 0005), so a fresh buffer is zeroes, NaNs or empty text.

The **colour table** lists every colour the script can produce, each built once: its role or hex
value, its opacity, and for a mix, the two colours and the share. Two colours built the same way
share an entry, so `==` on colours compares indexes, after the `na` check. A colour comes from a
role, a hex literal, an input, `fade` with a constant opacity or `mix` with a constant share
(BUILTINS.md §5), never from a number at run time. `fade` and `mix` of a colour chosen at run time
look the result up in a table the compiler builds from every colour that can reach them. The colour
table is also the list that gives a plot one settings entry per colour (LANGUAGE.md §8).

The table holds at most 256 colours. A colour mixed from itself, as in `state c = up` then
`c = mix(c[1], down, 10%)`, would make a new one on every bar, so the compiler stops at the `mix` that
feeds back. A `fade` may feed back, because it replaces the opacity.
[ADR 0027](0027-which-colours-a-script-can-make.md) says which colours count:

```
Line 6, column 9: this `mix` can take a colour it made itself, because its result goes back into a name or a list it reads; keep the result in a name of its own, as in `let mixed = mix(…)`, and don't assign that back or put it in that list
Line 9, column 13: this script can make more than 256 colours, the most it can have; it passes the limit here; a `mix` makes one for each pair of colours it can be given
```

**Records** have at most 64 fields, counting the fields of the records inside them. Each field is a
register of its own, and a list of records copies every field on each `push` and `at`:
`Line 4, column 12: this record has 70 fields, counting those of the records inside it; a record can
have at most 64`.

**Text** is immutable and shared, so copying it costs a reference count. The empty text is held as
no text at all, so there's one way to hold it, and it takes no memory. A join with an empty text
gives the other text back without a copy, and costs the same as if it had made one, so a price never
depends on how a text is held. Until 2026-12-25 the table above said `Rc<str>`. That would have made
the machine neither `Send` nor `Sync`, which its public API promises. In WASM, `Arc<str>` costs the
same. A join or interpolation whose result would pass 1,024 bytes is a run-time error (Running out,
below): `Line 7, column 12: this text would be 1,300 bytes long; text can be at most 1,024 bytes`.
The checker refuses a text with more than 1,024 bytes written out, its escapes read and its `{…}`
left aside, so such a script never runs. A run pays for the bytes of a text with a `{…}` while it
makes them, and for those of a join before it makes the text. If the fuel runs out there, the error
is at the text or at the operator. An alert that fires keeps the message it had then, so later
passes of a loop don't change it.

A run starts by dropping the texts that the run before it left in registers. A register that a run doesn't write keeps
what an earlier run put there, and a script can write other registers on each bar, in blocks that run on different
bars. Within the 250,000 operations, that could have left about 100 MiB of texts that nothing reads. The machine notes
each register the first time a run puts a text in it, so the work follows what that run paid for, and not the size of
the script. What the last finished run drew and fired keeps its own references, so it's still there while the next
run works.

### Compiling

The compiler builds the VM's program after the checker, from the script and its input values. An
input change replaces the node (engine ADR 0008), so it compiles again.

- **Every function call is expanded in place,** libraries' functions too. Each expansion gets its
  own registers, state and history, which is the state-per-call rule of LANGUAGE.md §9 by
  construction.
  Functions may call each other at most 32 deep:
  `Line 8, column 5: functions call each other 33 deep here; the limit is 32`.
- **A `for` loop whose body holds a stateful call is unrolled,** one copy of the body per pass,
  because each pass has state of its own. Its bounds are constants, so the count is known.
- **The checker lists what keeps state** (#17): every stateful call, of a built-in or a function,
  every read of a computed value's history, which functions are stateful, and each `for` over a
  range whose body holds a stateful call. The compiler gives each call its own state and unrolls
  those loops without working any of it out again. It numbers the slots itself, after expanding
  (Memory, below), because a function's slots repeat in each copy.
- **The checker works out the constants** (#18): each length, offset and other argument that
  must be a constant, and each constant index and list place, with its value when literals alone
  give it, or whether it comes from the inputs or from a function's parameters. It also gives the
  whole numbers each input passed as a length, an offset, an index or a place takes, which the
  settings window offers. The compiler reserves each window from those values. It works a value
  from the inputs out again with the node's settings, and a value from a parameter in each copy of
  the function, and it refuses one out of range with the checker's messages (BUILTINS.md §2)
  before it reserves anything.
- **`??` evaluates both sides on every bar,** like Pine's `nz()`, so a stateful call on its right
  keeps its state (LANGUAGE.md §7). Only `and`, `or` and `if` skip a side, and the checker keeps
  stateful calls out of the sides they skip.
- **A script has at most 250,000 operations** once every call is expanded and those loops are
  unrolled. Operations are what fuel counts (below): operators, history reads, calls, assignments
  and loops. An unrolled loop counts its body once per pass, and every expanded call counts at least
  1, even with an empty body. The compiler counts in the order it would expand, and stops as soon as
  the count passes the limit, so a script built to blow up, such as calls nested with a different
  constant at each level, costs no more than the limit to check. The error points at the call or
  loop in the script's own top level that it was expanding when the count passed:
  `Line 40, column 9: once its functions and loops are expanded, this script has more than 250,000
  operations; it passes the limit in the call here`.

The program's shape, its instructions and registers, is the compiler's choice within a version.
Nothing a script can see, its limits included, depends on it.

### Instructions

Each instruction reads and writes registers by index. Operands are `u32`, and jumps go to an
instruction's index. Separate tables keep where each operation a charge pays for is written, and
each instruction that can fail, with the calls it was expanded from, so a run-time error reads
`Line 5, column 9 (in rate, called on line 12): …`. Constants live in registers that the VM fills
when the node is built and nothing writes.

| Group | Examples |
|---|---|
| Arithmetic and comparison | `add_num d, a, b`, `less_num d, a, b`, `eq_word d, a, b`, `eq_text d, a, b` |
| Moves and choices | `move_num d, a`, `select_num d, cond, a, b` |
| Control | `jump t`, `jump_if_false c, t`, `loop_start i, from, to, t`, `loop_next i, t` |
| History | `history_num d, series, n` with a constant or register `n`; `bar_field d, column, n` |
| State | `load_state_num d, slot`, `store_state_num slot, a` |
| Built-ins | `call_builtin id, args, results, kernel` |
| Lists | `list l`, `list_copy l, m`, `list_choose l, m`, `list_push l, item`, `list_set l, i, item`, `list_remove l, i`, `list_clear l`, `list_at d, l, i`, `list_size d, l`, `list_next item, l, t` |
| Text | `text_join d, a, b`, `print d, template, nums, words`, where `d` is also the first of the texts it prints |
| Outputs and effects | `output col, a`, `when_check id, cond, mode, t`, `effect id, kind, args`, `draw kind, key, args` |
| Fuel | `charge units` |

`d` is the register written, `a` and `b` are registers read, and `t` is a jump target. `loop_next`
and `list_next` move a loop to its next number or item, or jump to `t` when there is none. `l` and `m`
are entries among the program's lists (Lists, below). `charge`
takes the units of the source operations up to the next jump, jump target, `print`, join or comparison of
texts, or change or copy of a list (Fuel, below).

Every number result goes through the finiteness check of ADR 0013. `and` and `or` jump past their
right side when the left decides, which is safe because a stateful call can't sit there (§9).

A range loop works out its number of passes once, before the first. For `a..b` that's the number of
whole numbers `k` from 0 up with `a + k < b`, and for `a..=b` with `a + k <= b`, both in exact
arithmetic. Pass `k` sets `i` to `a + k`, rounded to the nearest number. A bound that is `na` gives
no passes. Counting passes, instead of adding 1 to `i`, makes a loop end even where `i + 1` rounds
back to `i`.

### Memory

Memory is laid out when the node is built. It has four areas:

- **Registers,** for the values of the run in progress. The compiler may reuse a register once its
  value is dead, except a register whose series has history.
- **Carried state:** a slot for each number or word of a `state` and for each `when`'s condition, and
  the `state` lists. It holds what the last closed bar left. A run reads a `state`'s slots into
  registers where the `state` is declared and works on it there. Only a run that closes the bar
  writes the slots, so a tick has nothing to put back.
- **Kernels,** one for each stateful built-in call. A kernel keeps its own window of
  values, 8 bytes each, and its docs say how many (ADR 0012). A tick calls `peek` and the
  final pass calls `push`, so a tick never changes a kernel and kernels need no copy.
- **History rings,** one for each series whose history the script reads. A series read at most `D`
  bars back gets a ring of `D` values, and the 5,000-bar fallback of ADR 0006 gives 5,000.

The checker lists every read of history for the compiler: what it reads (a declared name or a
field of one, a built-in value such as `close`, or a computed value) and how far back. It also
gives each name's furthest read, which sizes its ring. A literal index past `u32::MAX` counts as
`u32::MAX`, more memory than any script has. A depth counts bars of the value's own clock
(ADR 0019), so `daily[1].close` sizes a ring of daily bars, not chart bars. A `state` that nothing
assigns may be read bare (ADR 0003), and the VM keeps it in a plain slot, with no ring unless a
read of its history needs one.

The few stateful built-ins that ChartScript keeps (ADR 0012) compile to `state` slots and rings, as a
library function would, except `value_when`. It has a ring of `occurrence + 1` values in each file that
its `src` has values in, and a count of the closed bars where its condition held, which gives the place
in the ring.

Nothing allocates after the node is built except text: each join or interpolation makes a new one, unless it's empty. A
machine that starts over makes its kernels again, and frees the old ones first.
Each text value lives in a register, a slot, a ring entry or a list item, and is at most 1,024
bytes, so the limits below bound it, and those in registers are at most what one run makes (Text, above).

**Slots are numbered** in the order the copies of the functions are made, and within a copy in
source order: each `state`, each stateful built-in call and each `when` takes the next free slots or
kernel. A ring is numbered where its series is kept: at the end of its copy, at the read for a computed
value, at the call for a `value_when`, and at the end of the script for an input. Numbering only has to be stable within one compiled
script, because an edited script starts from the first bar again.

**History reads.** On bar `t`, `x[n]` with `n` of 1 or more reads the ring at `(t - n) mod D`, a
position from 0 to `D - 1`. Rings start filled with the empty value, so a read from before the first
bar gives it. A computed `n` is rounded down, and an `n` that is `na`, below 0 or above `D` gives
the empty value. A constant `n` that is negative or not a whole number, such as `x[-1]` or
`x[1.5]`, is a compile error, as a constant list place is (ADR 0017).

A `state` gives its initial value before the first bar instead (ADR 0003):

- On the first bar, `x[n]` is the initial value for any `n` the script keeps. The declaration writes
  it into the slot, on a tick too, and every such `x[n]` reads the slot.
- When the first bar closes, the ring is filled with the initial value from the slot, and then gets
  the bar's own value. Only after that does the slot get this bar's value.
- From the second bar on, `x[1]` reads the slot, and `x[n]` for `n` of 2 or more reads the
  ring. A `state` read only as `x[1]` needs no ring.

The bar's own fields and the other values the engine supplies are read from the node's copy of its
inputs by row, so `close[n]` needs no ring. A field of a `bars(…)` call is read the same way, from
the rows of its own input: `htf.close[2]` is two `tf` bars back. Any other value on a `bars` clock
that's read with history gets a ring on that clock (Clocks, below).

### A run

`run(bar, pass)` runs the program once, where `pass` is `tick` or `close`:

1. Restore every `state` list that a tick changed (Lists), and take back the drawings the bar's
   earlier runs made (Drawings).
2. Run each clock's passes (Clocks), then the chart's code from its first instruction. A built-in
   call calls `peek` on a tick and `push` on `close`. On `close` only, the end of each body, a
   function's or the script's own, writes each series it declares into its ring at position
   `bar mod D`, and then each of its `state`s into its slots. On the first bar it fills a `state`'s
   ring with the initial value before that. It can't wait for the end of the run, because later code
   uses the body's registers again.
3. On `close` only: save the changed lists.

A run's outputs, its effects, its drawings and the fired flags it sets take effect only when it
finishes.

A closing run that fails stops the script for good, so nothing reads the slots and rings it has half
written.

A tick leaves the carried state, the kernels and the rings alone, so starting over costs nothing for
them. The one exception is the first bar's initial values, which every run of that bar writes again.
A `let` holds nothing between runs,
because the checker makes sure it is assigned before it is read. A new bar runs `close` on the bar
that just closed and then `tick` on the new one (LANGUAGE.md §12). A revise of history resets the
memory and runs from the first bar.

### Clocks

The code on each `bars(…)` clock (ADR 0019) compiles into a segment of its own, ahead of the chart's
code. Each clock has its own block: its carried state, its kernels, a count of the `tf` bars it has
run on, and the values the chart's code reads from it, which hold on chart bars where no `tf` bar
arrives. It also has its own rings, indexed by that count as the chart's are by the bar number, so
a fallback ring keeps 5,000 `tf` bars.

Each run runs each clock's segment once for each `tf` bar that arrived since the last closed chart
bar, oldest first, and then the chart's code. Clocks run in the order of their first `bars` call in
the source. A pass over a complete `tf` bar is a final pass of that clock: its kernels `push`, its
block keeps what the pass left, its rings take the pass's values, and its count goes up by one. A
run with `k` arrived `tf` bars pays `k` times the segment's fuel.

On a tick these passes must roll back with the rest of the run. When a tick has a `tf` bar to pass
over, the clock works on a second copy of its block, kernels included, and logs each ring entry its
passes overwrite. The next run throws the copy away and puts the entries back. For the chart's own
market that's rare, because a `tf` bar mostly arrives with the close of a chart bar. It happens when
`tf` isn't a whole multiple of the chart's timeframe, and with another market whose bars arrive
while this one is closed.

The log holds each ring position at most once per run (#95). Pass `j` of a run writes position
`(count + j) mod D` of a ring of length `D`, where `count` is the block's count when the run
started, so a position comes round again only after `D` passes, and by then the log already holds
what stood there before the run. So each ring logs the first `D` passes of a run and no more, with
no flag per position, and `count` says where the logged entries go back. However many `tf` bars
arrive during one open chart bar, the log is at most the size of the clock's rings, so the rings
count twice towards the 32 MiB, as the block does, and putting the log back is as fixed in size as
the second copy. A log of every overwrite, bounded by fuel and paid for per entry as the drawings'
undo log is, was rejected: the number of `tf` bars that arrive is the market's, not the script's,
so the market's data would move a script across the memory limit. Copying a clock's rings whole on
such a tick was rejected too: it costs the whole of a 5,000-bar fallback ring for a tick that
passes over one `tf` bar.

With `forming: true`, after the passes over complete `tf` bars, the segment runs once more on the
forming `tf` bar, as a tick of the clock: it starts from a copy of the block, calls `peek`, and
writes no ring, so `[1]` stays the last complete `tf` bar. The chart's code reads the values this
pass gives, and the next run throws away what else it did.

### Lists

Each expanded copy of the code that declares a list has one of its own, and so has each pass of an unrolled
loop. The program has an *entry* for each: what kind of list it is, how many items it has room for, the size
of an item and where its items are. The compiler adds the entries as it expands the code, and the machine makes
its lists from them. An instruction names an entry, and no register ever holds one. So
nothing a script works out can be taken for a list, and the check of the finished program proves that each
item fits where it goes.

A name and a parameter stand for the entry of the list they were given, so passing a list on takes no
instruction. An `if` expression that gives a list, and a call of a function that does, can give one of
several. Each has an entry of its own without items, and `list_choose` makes that entry stand for the list that
was chosen. One that's a branch of another `if`, or that a `return` gives, uses the entry of the `if` or call
around it. What only reads a list (`at`, `size`, `for` and a copy) takes either kind of entry. What
changes one works on a name that `let` or `state` declares (ADR 0017), which is never a chosen one.

The check proves which entries an instruction can stand for, and not that it runs after the choice. The
compiler writes the choice first. The machine notes which list each such entry stands for, and in which run that
was chosen. In any other run the entry is an empty list, so what a run reads never depends on the runs before it.

`let copy = xs` has an entry with items of its own, and `list_copy` fills it. The copy has the capacity of the
list it copies, which can be one of several, so it gets room for the largest of them. An unnamed `list(…)`, and
the copy that a `for` over an `if` expression or a call makes (ADR 0023), have entries as a `let` does.
Until 2026-12-25 this section kept lists in `word` registers, as indices. Then each instruction that read a list
would have relied on the compiler never to put another word there.

A list is a ring of rows, one for each item it can hold, with the item's numbers side by side in an array of
numbers and its words in one of words. All lists share the two arrays. With the row of its newest item and
its length, `push` and `clear` cost the same at any size. `remove` moves each older item up a row. `at(i)`
counts from the newest. A computed place is rounded down, as a computed history index is, so
`xs.at(xs.size() / 2)` is the middle item. One that is `na`, below 0 or past the oldest item gives the empty
value (ADR 0017 says what `set` and `remove` do with it).

A `let` list is emptied, or becomes a copy, where it's declared, each time that runs. A `state` list that starts as a
copy, as in `state kept = xs`, copies the items on the first bar only. A `state` list keeps a second copy, the
items as the last closed bar left them, and a flag that `push`, `set`, `remove`, `clear` and that copy set. A
run starts by copying the saved items back over a list whose flag is set, and `close` copies a
flagged list's items into the saved copy. So a run pays only for the `state` lists it changes, at
its first change of each ([ADR 0023](0023-what-an-operation-costs.md)). A list
can't change inside a `for` over the same list (ADR 0017).

### `when`, alerts and orders

Each `when` keeps a `word` slot of carried state: whether its condition held on the last closed bar.
Its condition runs on every run, and `when_check` decides from the pass and the `on` form whether
the block runs (ADR 0002):

| Form | Block runs when |
|---|---|
| none, or `on close` | `pass` is `close`, the condition holds, and it didn't on the last closed bar |
| `on tick` | The condition holds and didn't on the last closed bar |
| `on every bar` | `pass` is `close` and the condition holds |
| `on every tick` | The condition holds |

Only a run that closes the bar writes the condition into the slot, after `when_check` has read it.

The `on tick` row amends ADR 0002, which ran the block on the first such tick only. Here it runs on
every tick where the condition holds and didn't on the last closed bar, and in the final pass, while
its alerts and orders still fire once per bar through the flags below. The two readings differ only
in the rest of the block: its `state` changes roll back anyway, and its drawings follow the latest
tick, as `on every tick`'s do (ADR 0018). Telling the first such tick apart would need a flag per
`when` outside the rollback for no gain. LANGUAGE.md §8 states the new reading.

For each `alert`, `enter`, `exit` and `cancel` statement the VM keeps the bar it last fired on, outside the
carried state, so a tick's rollback leaves it alone. A statement that has fired on this bar does nothing,
and neither does `enter` with `flat`, which is no order. One that fires adds a record to the run's
effects: the statement, the kind, its evaluated arguments, and whether the run is live. The host decides
from that whether an alert or order is sent (LANGUAGE.md §3). So a run records at most one effect per
statement. An alert that has fired on this bar still makes its message, pays for it, and stops the script if
it's too long. A reload has no ticks, so its final pass makes the message, and it has to stop on the same bar
as the live run did.

A run is live if its bar arrived after the script was added. The host says from which row on that is. A host
that never says it sends nothing, and a bar that has had a run before that never becomes live. After a
restart, because a bar was revised, every bar loaded again is history, also one that was live before.

A strategy reads its account, `position` and `equity`, as the host gave it before the run. Before the first
order it has no position, and its equity is the header's `capital:`, or `na` if the header leaves that
out and the host hasn't given its default. The script keeps the history it reads
of them in rings, as for any value, because the engine doesn't keep it.

### Drawings

Labels, segments and boxes have no flags: each draws every time it runs (ADR 0018). The VM keeps the
script's drawings itself, at most 500 of each kind, with an index from each key to its drawing. A
drawing call applies at once. A keyed one replaces this script's drawing of that kind and key, and a
501st of a kind pushes out the oldest, so a loop that draws a million labels in one run holds 500 at
any moment.

On the open bar the VM also keeps ADR 0018's undo log: each drawing added, to be removed, and each
drawing that stood at the last close and was replaced or pushed out, to be put back. A drawing added
and then replaced or pushed out in the same bar leaves the log again, so it holds at most 1,000
entries per kind. Each run starts by undoing the log, and so starts from the drawings the last
closed bar left. The final pass logs nothing. After a run the node sends the host the drawings that
changed.

### Fuel

A script counts its own fuel in operations of its source, so it stops at the same place on every
backend, every machine and every compiler of its language version. Each run gets **1,000,000
units**. The language sets the budget, and the host can't change it, so a script that runs on one
machine runs on all.

| What runs | Units |
|---|---|
| An operator: arithmetic, comparison, `and`, `or`, `not`, `??`, `is na`, an `if` expression, `+` on text | 1 |
| A history read, `x[n]` | 1 |
| A call of a function, a built-in or a list method | 1, plus the extras below |
| An assignment: `let` or `state` with a value, `=`, `+=` and the other compound forms | 1 |
| A `for` loop | 1 to start, and 1 for each pass |

Names, literals and fields cost nothing, nor do `if` and `when` themselves: their conditions cost
the operations in them. A function call costs 1, and its body what it runs. The counts are taken on
the checked tree once calls are expanded, so a compiler that fuses two instructions, or splits one,
charges the same.

The extras:

- **Window built-ins,** and `rising`, `falling`, `pivot_high` and `pivot_low`, add the sum of their
  arguments that count bars: `length`, `left`, `right`, `k`, `d`, `conversion`, `base` and
  `span_b`. `sma(close, 50)` costs 51. That's a deliberate upper bound, frozen with the language
  version. A kernel's docs state the most work a `peek` or `push` does (ADR 0012). A test checks that
  it reads at most two values for each unit of the call, the call's own included. The price stays the
  same when a kernel gets faster. On a `bars` clock the call costs this on every pass, so `k` arrived
  `tf` bars cost `k × (1 + length)`.
- **`intrabar_delta` and `intrabar_high_time`** add the number of inner bars.
- **Text:** a join or interpolation adds 1 for each 16 bytes it makes.
- **Lists:** `push`, `at`, `set` and each pass of `for item in xs` add 1 for every 8 values of the
  item they copy, `remove` 1 for every 8 values it moves, and `let copy = pivots` 1 for every 8 values
  of the list. A run's first change of a `state` list adds 1 for every 8 values the list held when the
  last bar closed ([ADR 0023](0023-what-an-operation-costs.md)).
- **Drawings:** undoing the log costs 1 for each entry, charged to the run that starts with it.

Copying the carried state, the ring writes, a clock's second copy and
putting back its ring log cost nothing, because the layout fixes or bounds their size (Clocks).
The VM charges each stretch of instructions between jumps, `print`s, joins and comparisons of texts,
and changes and copies of lists at once, and when the budget runs out it reports the operation a run
in source order would have stopped at.

**Running out.** A final pass that runs out of fuel, or hits another run-time error, stops the
script for good. Some of its kernels have taken the bar and others haven't (ADR 0012), so nothing
after it would be right. Every later run gives the same error:
`Line 12, column 5: the script ran out of fuel on bar 4210; each run of a bar gets 1,000,000 units`.
A reload over history reaches the same final pass and stops on the same bar.

A tick that runs out, or hits another run-time error, is thrown away: its outputs, effects,
drawings and fired flags never take effect, the open bar keeps what the last finished tick gave, and
the node shows a warning. The bar's final pass then runs on a fresh budget. A reload has no ticks,
so a reload and a live run stop, or don't, on the same final passes.

### Loading history

Each bar gets 1,000,000 units, so loading 50,000 bars can take 5 × 10^10 units, far more than one
engine request's fuel (the desktop gives a request 100,000,000 WASM instructions). So the node runs
history in quanta of the VM's fuel. In each engine step it runs bars until the units spent in that
step pass a fixed quantum, finishes the bar it's on, sends the rows it has so far, and asks to
update again in the next step. The engine can't do that yet: TJKDev1/achartengine#459 asks for it.

The quantum is counted in the VM's units, not the engine's fuel, so a load pauses on the same bars
on every machine, and a replay that runs the node again makes the same steps. The plugin's node
(#33) sets it so a quantum fits one request's fuel on every backend. Its outputs over history go out
as a reset with the first quantum's rows, then revises that add rows at the end, as engine ADR 0065
sends a series' reset in pieces. They are never appends, so no alert fires (engine ADR 0037). Bars
that arrive meanwhile wait until the node has caught up.

A budget for the whole load was rejected: a script that loads on 10,000 bars would then stop on
100,000.

### Limits checked before the first bar

Besides the 250,000 operations, the script's storage must fit in 32 MiB. The compiler counts what
the script declares, not what it compiles the script to, so a compiler change never moves a script
across the limit. A number counts 8 bytes, a `word` 4 and a text 1,024, and the compiler adds up:

- each `state` and each `when`'s condition, twice, for the slot and the value a run works on;
- each ring, its length times its value's size;
- each list, its capacity times its item's size, twice for a `state` list. That includes an unnamed
  `list(…)` and the copy that a `for` over an `if` expression or a call makes, which the script's author can
  see too (BUILTINS.md §12);
- each kernel, the values that its docs say its windows hold, at 8 bytes each. One without a window, such
  as `ema`, holds a few numbers and counts nothing, because the operations bound how many there are;
- each clock's block, and its carried state and kernels once more for the second copy;
- each clock's rings, once more for the log of the entries a tick overwrites (#95).

The error points at the largest part:
`Line 3, column 15: this script needs 41 MiB for its state, history, lists and indicators, and a
script may use 32 MiB; this list is the largest part`.

Registers and the program aren't counted. The 250,000 operations bound them, and the compiler is
free to change them within a version. The texts in registers are bounded by a run's fuel instead (Text, above).

### What the plugin holds

The engine's desktop host gives each plugin 256 MiB (`MEMORY_BYTES`), and the app keeps that
default. A script's node holds:

| Part | At most | Bounded by |
|---|---|---|
| The script's storage | 32 MiB | The limit above, which counts the clocks' second copies and ring logs |
| Program and registers | 48 MiB | 250,000 operations, at most 192 bytes each ([ADR 0023](0023-what-an-operation-costs.md)), which a test of the compiler checks. A register for a text counts 13 bytes, as it takes in WASM |
| Texts that runs made, outside the storage | 48 MiB | Fuel: 1 unit for each 16 bytes, so 16 MiB a run. Texts of three runs can be held at once: the run in progress, the last finished run, whose drawings are shown, and the one before it, whose drawings the run in progress is replacing |
| A run's alerts and orders | 16 MiB | One record of at most 64 bytes per statement, besides its text |
| Drawings and their undo log | 5 MiB | 500 per kind and 1,000 log entries per kind, each with at most 1,024 bytes of text |
| The node's copy of its inputs | Grows with the chart | About 5 MiB per 100,000 rows of six columns |

That leaves about 107 MiB for inputs, a little over two million chart rows. The compiler's own memory
while it compiles is bounded by the source's 1 MiB (ADR 0015) and the 250,000 operations, and it
frees it before the first bar. How many rows the node keeps once a chart grows past that is the
node's to decide (#33).

## Consequences

- The VM has no call stack, no frames and no recursion. Every address is fixed when the node is
  built, and the hot loop is a `match` on the instruction.
- Starting a tick over puts back only the `state` lists and drawings the last run changed, so a live
  chart's ticks stay cheap however much history the script keeps.
- A script can hit three errors while it runs: running out of fuel, text that's too long, and a
  timeframe below the chart's (ADR 0019). A final pass that hits one of the first two stops the
  script for good; a tick that hits one is thrown away. A timeframe below the chart's stops the
  script before its first bar, until the input or the chart changes.
- Fuel and every limit follow from the source, so two compilers of one language version run and
  stop the same scripts. The VM has to map each stretch of instructions back to the operations it
  came from.
- A script with many calls of a large function compiles to a large program. The 250,000-operation
  limit bounds it, and the state-per-call rule already costs memory per call.
- A script can't build a colour from numbers, and a `mix` that can take a colour it made itself is an
  error ([ADR 0027](0027-which-colours-a-script-can-make.md)).
- Loading history can take several engine steps, and the engine needs a way for a node to continue
  in the next step (TJKDev1/achartengine#459).
- Kernels must state their memory and their most work (ADR 0012). The VM's tests check each against
  the language's price, so the engine can't make a kernel costlier than a script pays for.
