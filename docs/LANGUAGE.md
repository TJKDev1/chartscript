# ChartScript: language draft

Status: **draft**, and partly implemented: the [README](../README.md) says what runs. Three decisions are settled: English
`if … then … else`, braces for blocks, and `when` for events. The
[decision records](adr/README.md) settle others, and the rest is a proposal. §13 records the questions answered since the first draft.

ChartScript is a language for indicators, alerts and strategies, made for AChart. A script runs
once per bar, like TradingView's Pine Script, and becomes an ordinary node in the engine's dataflow
graph. The engine terms (node, port, edge, sink, fuel) are defined in its
[DESIGN.md](https://github.com/TJKDev1/achartengine/blob/main/docs/DESIGN.md).

## 1. Goals

- **A trader can read a script before learning the language.** Names come from trading, and from Pine
  when a Pine user would otherwise have to relearn a common function (`sma`, `crossover`).
- **Every script stops within its fuel budget, and the same inputs give the same outputs bit for
  bit.** Scripts have no I/O and no clock.
- **A backtest only sees data a live script would have had at that moment.** §3 gives the rules.
- **Every error names the line and column and, where one is likely, the fix.** The AI that writes
  scripts gets these errors back and corrects its script from them.
- **A script is a node like any other**, so it can take input from built-ins and plugins, and feed
  them.

## 2. A script's shape

A script is a version line, a header and a body:

```chartscript
chartscript 1
indicator "RSI signal" in pane

input length = 14 from 2 to 200 "Length"
let r = rsi(close, length)
plot(r, "RSI")
```

**The version line.** A script starts with `chartscript` and the version of the language it's
written for, a whole number. Blank lines and comments may come before it. Every app that supports
version N compiles a version N script the same way, with the same outputs, so a script copied
anywhere keeps working ([ADR 0016](adr/0016-language-version-line.md)). A version the app supports
compiles under that version's rules. When a newer one exists, the editor offers to upgrade the
script and shows the change first. It never upgrades on its own. Any other first line is an error,
and the script's text is kept as it is:

| First line | Message |
|---|---|
| `chartscript 3` in an app that supports 1 to 2 | this script is written for ChartScript 3, and this app supports ChartScript 1 to 2; update the app to run it |
| `chartscript 2` in an app that supports only 1 | this script is written for ChartScript 2, and this app supports only ChartScript 1; update the app to run it |
| `chartscript 2.0` | the ChartScript version is a whole number from 1; write `chartscript 2` |
| `chartscript v1`, `chartscript` or `chartscript 0` | the ChartScript version is a whole number from 1; write `chartscript 1` |
| `chartscript 1 indicator "x"` | the version line holds only the version; start a new line after `chartscript 1` |
| `Chartscript 1` | write `chartscript` in lower case: `chartscript 1` |
| Anything else, such as `indicator "x"` | a script starts with the ChartScript version it's written for; add `chartscript 1` as its first line |

The version is what follows `chartscript` up to the next space, tab, comment or line end. A line
with several of these problems gets one error: for the version if it isn't a whole number, then for
the case of `chartscript`, then for code after the version, then for a version that's too new. Each
error points at the part of the line that's wrong, or at the first token when the line is missing,
and has a fix that edits only the version line:

- A wrong version that is digits and `_`, with an optional `.` and more digits, keeps the whole
  number before the `.`, without `_` or leading zeros: `2.0` and `02` become `2`, and `1_0` becomes
  `10`. Any other version, or one that comes to 0, as in `v1`, `-1`, `1a` or `0`, becomes the newest
  version the app supports. That is `1` in the messages above.
- Code after the version gets a line end before it, in the same fix when the version is wrong too.
- A missing line is inserted at the start of the file, after a byte order mark, with the line end
  the script already uses (LF if it has none). So it comes before any comments at the top.

The rest of a script whose version line is wrong or missing is still read, so its other errors are
reported too. It's read with the rules of the version the line's fix writes, so fixing the line
doesn't change them, or with the newest rules if the app doesn't support that version.

A script written for a newer version than the app supports gets that one error and no other, and no
warnings. What else looks wrong in it may be right in the newer version.

A released version never changes, and every change to the language comes in a new one. These docs
describe the newest version. At each release that ships a new version, the docs are tagged
`language-N`, and the table links the tag. Each version and what it changed:

| Version | Docs | Changes |
|---|---|---|
| 1 | Tagged `language-1` at the release (#50) | The language as these docs describe it when the first compiler is released (#50). Until then, version 1 may still change |

**The header** says what kind of script it is:

| Header | Is | Options |
|---|---|---|
| `indicator "name"` | Draws and alerts | `on chart` (over price) or `in pane` (a pane below) |
| `strategy "name"` | Places orders: in backtests and on paper, and live after an opt-in | `on chart` or `in pane`, then `capital:`, `fees:`, `slippage:` and `pyramiding:` |
| `library "name" version 1.0` | Functions for other scripts | none |

All of the header is written out, because a host reads it before the first bar. The name has no `{…}`,
and each option of a strategy is a literal, not `na`, with no name, brackets or arithmetic. A strategy
may leave any of them out, and the host then decides:

| Option | What it is | Takes |
|---|---|---|
| `capital: 10_000` | What the account starts with | A number above 0 |
| `fees: 0.05%` | The fee on each fill, as a part of its value | 0% to 100% |
| `slippage: 0.02%` | How much worse than the market price a market order fills | 0% to 100% |
| `pyramiding: 2` | The most entries a position can have, the first one included | A whole number from 1 to 1,000 |

A library has no inputs, outputs or effects. It only defines functions with `export fn`.

## 3. How a script runs

**Bars and ticks.** The script runs once per bar, oldest first. On a live chart the newest bar is still
open, and every price update to it is a **tick**. On each tick the script runs again on that bar.

**Rollback.** Each run on the open bar starts from the `state` values and the drawings the last
closed bar left, so changes on the open bar don't pile up tick after tick. When the bar closes, the script runs one final
time on its final values, and only then do those `state` values carry over to the next bar.

**Effects** are what a script does outside itself: `alert`, `label`, `segment`, `box`, `enter`, `exit`
and `cancel`. Only `when` blocks may contain them (§8). An alert or order statement fires at most
once per bar. A drawing statement draws each time it runs. Alerts and orders are only sent for bars
that arrive after the script was added. Running over history on load, or again after the data
behind a bar was revised, draws plots, markers, labels, segments and boxes but sends no alerts or
orders. A backtest fills the orders of history itself.

**No look-ahead.** These rules keep a backtest to what live trading would have known:

- `x[n]` needs `n ≥ 0`. A negative index is a compile error, or the type's empty value when `n` is
  computed. A constant index must also be a whole number: `x[1.5]` is an error too.
- `bars(4h)` on a 1-hour chart gives, for each chart bar, the newest 4-hour bar that closed at or before
  that chart bar closed. Another symbol's bars line up by the same rule.
- `intrabars(1m)` on a 1-hour chart gives the one-minute bars inside the chart bar. On the open bar it
  holds only the ones that have closed so far.
- `when` waits for the bar to close unless it says `on tick` or `on every tick` (§8), so backtests and
  live trading fire on the same bars.
- In a backtest, a market order placed when a bar closes fills at the next bar's open, plus slippage.

## 4. Words and literals

The exact syntax, token by token, is in [GRAMMAR.md](GRAMMAR.md).

- Comments run from `//` to the end of the line.
- A newline ends a statement. A line that ends in a comma, an operator or an open bracket continues on
  the next, and so does a line that starts with `then`, `else`, `and` or `or`.
- Names are letters, digits and `_`, starting with a letter: `fast_len`, `ema2`.
- Numbers: `14`, `0.5`, `10_000`, `1.5e3`.
- Text: `"RSI {length}"`. Braces put a value into the text, and `{close:2}` gives two decimals.
  Numbers print the same on every machine, with no locale: the shortest form that reads back as the
  same number ([ADR 0013](adr/0013-bit-identical-numbers.md)). Write `{{` for a brace.
- Colours: theme roles (`up`, `down`, `accent`, `muted`, `warning`, `paper`) or hex (`#7c5cff`, or `#7c5cff80` with opacity).
  The `live` role is reserved for the host.
- `true`, `false`, and `na` for a missing number or colour.

**Unit literals** are an integer or decimal with a suffix and no space:

| Literal | Type | Meaning |
|---|---|---|
| `25%` | `fraction` | 0.25, shown as a percentage |
| `1m` `5m` `4h` `1d` `1w` `1mo` | `timeframe` | Whole minutes, hours, days, weeks or months. `m` is minutes and `mo` months. No `1.5h` or `1h30m` |
| `3R` | `risk` | Three times the distance from entry to the stop. Only in `take:`, `trail:` and a risk input |

`%` only makes fractions. `x % 2` is an error that suggests `x mod 2`.

**Keywords:** `indicator strategy library version input group let state fn export return use as if
then else when on for in and or not is mod na true false`.

A few words only mean something in one place: `chartscript` on the first line, `chart` and `pane`
in the header, `from`, `to` and `step` in an `input`, and `tick`, `close`, `every` and `bar` after
`on`. `close` stays the bar's close everywhere else.

Built-in names and keywords can't be declared again: `let sum = 0` is an error. The constants for
colours, dashes, plot kinds, sides, marker shapes and places are the exception. A script may use
those names for its own values, and the constant is still found wherever its type is expected
([BUILTINS.md](BUILTINS.md) §3).

## 5. Types

| Type | Values |
|---|---|
| `number` | A finite 64-bit floating-point number, or `na` ([ADR 0013](adr/0013-bit-identical-numbers.md)) |
| `bool` | `true` or `false` |
| `text` | Text, at most 1,024 bytes of UTF-8 |
| `color` | A theme role or a hex colour, with an opacity, or a mix of two colours (BUILTINS.md §5) |
| `dash` | Line styles: `solid` `dashed` `dotted` |
| `kind` | Plot kinds: `line` `histogram` `area` `dots` `steps` |
| `shape` | Marker shapes: `circle` `square` `diamond` `plus` `triangle_up` `triangle_down` `arrow_up` `arrow_down` |
| `place` | Where a marker sits: `above` `below` |
| `side` | `long`, `short`, `flat` |
| `timeframe` | `5m`, `1d` … |
| `fraction` | From `%`. Times or divided by a constant it stays a fraction: `25% / 2` is 12.5%. Times a series it's a plain number: `atr(14) * 50%`. Compared with a number it's its plain value. Adding or subtracting a plain number is an error |
| `risk` | From `R`, or a risk input (§6) |
| `symbol` | A market, from a `symbol` input (§6) |
| record | Named fields: `bb.upper`, `daily.close`. Built-ins such as `bbands` return them, and `record(price: low, bar: bar_index)` makes one |
| `list` | Items of one type, with a fixed capacity (below) |

Types are inferred. Function parameters may also name their type, as library functions usually do:
`fn mid(a: number, b: number)`. Any type but `risk` can be named there. Type names mean a type only
there, so `state side = flat` is fine.

**How a type is inferred.** A `let` or a `state` takes the type of its first value and keeps it, so
assigning a value of another type later is an error. A list's items take the type of what the
script pushes or sets, wherever that is in the script. But an operator such as `+` on items whose type
nothing above it says makes them numbers, as it does with a parameter (below). So with a list of text, the
first `push` goes above the `+` that joins its items. A bare `na` is a number unless something
uses it as a colour ([ADR 0005](adr/0005-values-of-every-type.md)). Any other value whose type nothing in
the script says, such as an item of a list that nothing is put in, is a number, or a record of the
fields the script reads from it, with the same rules as any other record. A list can't hold lists, and a
record's field can't hold one.

A function's parameter has one type in every call. Without a written type it takes the type from
what the body does with it and what the calls pass, the first call that says more fixing it. One
used with `+`, `-`, `*`, `/`, `mod`, `<`, `<=`, `>` or `>=` is a number, except that one added to
text is text, and one added to or taken from a fraction is a fraction. So a function that divides a
fraction names the type, as in `fn half(share: fraction) = share / 2`. A bare `na` can't fix a
parameter's type, because it could be a number or a colour: a call that passes `na` to a parameter
nothing has fixed yet is an error, so the parameter names its type.

Every `return` in a function gives one type. A function whose body has no `return` gives no value,
and one with a `return` gives a value on every path: its body ends in a `return`, or in an `if`
with an `else` whose every branch does.

The condition of an `if`, an `if` expression and a `when` is a bool, and so is each side of `and`,
`or` and `not`. A number isn't a condition: write `if volume > 0`, not Pine's `if volume`.

**Fractions:** two fractions can't be multiplied or divided, a number can't be divided by a
fraction, and `mod` takes numbers only; write the fraction as a plain number, such as `0.5`. The
constant in the `fraction` row is a literal, an input whose default is a number, or arithmetic on
them (BUILTINS.md §2). A function's parameter never counts as one, so in a function a fraction
times a parameter is a plain number. That is final: a later version can't make it a fraction,
because a script that adds the result to a number would then fail.

**Every per-bar value is a series.** `close` is this bar's close and `close[1]` the bar before. Any
expression has a history: `rsi(close, 14)[3]` is the RSI three bars ago. Reading back further than the
data goes gives the type's empty value: `na` for numbers and colours, `false` for `bool`, `flat` for
`side` and `""` for `text`. A computed index is rounded down. One that is `na`, negative, or
further back than the script keeps gives the empty value too. The script keeps 5,000 bars when the
compiler can't bound the index ([ADR 0006](adr/0006-state-and-loops-in-functions.md)). A `state`'s
history before the first bar is its initial value. Dashes, kinds, timeframes and the other types
that only come from literals and inputs have no history, so `value_when` doesn't keep them either
([ADR 0005](adr/0005-values-of-every-type.md)). A record has history field by field, so one with a
field of those types is read a field at a time, as in `p[1].price`. The fields of a record that are read
with history all keep as many bars as the furthest of those reads. A name declared inside an `if`,
`when` or `for` block has no history, because it has no value on bars where the block doesn't run.
A `let` declared after an early `return`, one inside an `if` or `for` block, has none either, because
the function may end before it (§9). Nor has a loop's variable. A name in brackets is the name:
`(x)[1]` is `x[1]`.

An index written as a number, with or without `-` and brackets, is checked when the script
compiles: `x[-1]`, `x[1.5]` and `x[na]` are errors.

**`na`** is a missing `number` or `color`:

- Arithmetic with `na` gives `na`, and so does a result too large for a number, `1 / 0` or
  `sqrt(-1)`.
- `<`, `<=`, `>`, `>=` and `==` with `na` are `false`. `x != y` is `not (x == y)`.
- `x is na` and `x is not na` test for it, and `x ?? y` is `y` when `x` is `na`.
- A colour of `na` draws nothing, or lets the layer below show through (§8).
- A window function whose window holds an `na` gives `na`: `sma(x, 5)` is `na` until five values exist.
- `plot` draws nothing for `na`.
- A comparison with `na` written out, as in `x == na`, `x < -na` or `na == na`, is an error: it's
  always `false`, or always `true` for `!=`, so it never tests for `na`. Write `x is na`. Pine's
  `na(x)`, `nz(x)` and `nz(x, y)` are written `x is na`, `x ?? 0` and `x ?? y`.

**Lists** hold up to a fixed number of items, so memory and the cost of rollback have a ceiling:

```chartscript
state pivots = list(capacity: 50)

when pivot_high(high, left: 5, right: 5) {
    pivots.push(high[5])
}
let last = pivots.at(0)                 // the newest item, or na when empty
```

- `push` adds an item at the front. When the list is full, the oldest item drops out.
- `at(i)` counts from the newest, starting at 0, and gives the type's empty value past the end. Lists use `at` and never
  `[i]`, which always means bar history.
- `set(i, item)` replaces the item at place `i`, and `remove(i)` removes it, moving the older items
  up a place. A place outside the list does nothing
  ([ADR 0017](adr/0017-removing-and-replacing-list-items.md)).
- `size()` and `clear()` do what they say, and `for item in pivots` visits the items, newest first.
  Inside it, `pivots` can't change. To remove several items, loop over the places from the oldest.
- Only a list declared with `let` or `state` can change, and no list can be assigned after its
  declaration. A list is a value: `let copy = pivots` copies it, capacity included.
- A list can't be read with history: `pivots[1]` is an error. Keep a value in `state` instead.
- A list may hold records, such as `record(price: high[5], bar: bar_index - 5)` for each pivot. It can't hold a
  dash, a timeframe or another type without history, nor a record with one, because past the end `at` gives an
  empty value, which these types don't have.
- There are no maps.

The errors for history and `na`:

| Script | Message |
|---|---|
| `close[-1]` | `[…]` counts bars back from 0, so `-1` would be a bar that hasn't happened yet; write `1` for the bar before |
| `close[1.5]` | `[…]` counts whole bars back, and `1.5` isn't a whole number; write a whole number, such as `1` |
| `close[na]` | `[na]` counts no bars, so it always gives the empty value; write a whole number of bars back, such as `1` |
| `pivots[1]`, for a list `pivots` | a list has no history, so `[…]` can't read it; read an item with `pivots.at(1)`, or keep a value in a `state` to read it on later bars |
| `tf[1]`, for `input tf = 1h` | a timeframe is a setting, which has no history; remove `[1]` |
| `p[1]`, for `let p = record(price: high, style: dashed)` | this record's `style` is a dash, a setting with no history; read the history of a field that has it, as in `p[1].price` |
| `value_when(close > open, dashed)` | a dash is a setting, which has no history; pass `value_when` a number, bool, text, colour or side |
| `value_when(close > open, p)`, for the same `p` | this record's `style` is a dash, a setting with no history; pass `value_when` a record without it |
| `xs.push(dashed)`, for a list `xs` | a dash is a setting, which has no history; pass `push` a number, bool, text, colour or side |
| `xs.push(p)`, for the same `p` | this record's `style` is a dash, a setting with no history; pass `push` a record without it |
| `list(capacity: 2)`, whose items are only used as `dash: xs.at(0)` | a list can't hold a dash, which is a setting without history |
| `list(capacity: 2)`, whose items are only used as such a `p` | a list can't hold a record whose `style` is a dash, which is a setting without history |
| `y[1]`, for a `let y` inside an `if` block | `y` is declared inside `if`, so it has no history; declare it above the `if` with `let`, and assign it in the block |
| `y[1]`, for a `let y` after `if c { return 0 }` | `y` is declared after an `if` with a `return` in it, which ends the function on some bars, so `y` has no history; declare it above that `if` |
| `i[1]`, for `for i in 0..3` | `i` is a loop variable, which has no history; use it as an index instead, as in `close[i]` |
| `close == na` | `==` with `na` is always false, because `na` equals nothing, not even `na`; write `close is na` |
| `close != na` | `!=` with `na` is always true, because `na` equals nothing, not even `na`; write `close is not na` |
| `close < na` | `<` with `na` is always false; to test for `na`, write `close is na` |
| `na == na` | both sides of `==` are `na`, so it's always `false`; write `false` |
| `na(close)` | `na` isn't a function; to test for it, write `close is na` |
| `nz(close)` | `nz` isn't built in; to replace `na` with 0, write `close ?? 0` |
| `nz(close, open)` | `nz` isn't built in; to replace `na` with `open`, write `close ?? open` |

A `when` block gets `when` in place of `if`, and a `for` block `for`. `!=` with `na` on both sides
is always `true`, and its fix is `true`. A record's fix reads the first field that has history, by
name, inside another record if need be, as in `p[1].inner.price`, and a record with none gets
"remove `[1]`", as a timeframe does. A fix quotes at most 40
bytes of the script, on one line, and writes `x` for anything longer.

## 6. Declarations

```chartscript
input length = 14 from 2 to 200 step 1 "Length"
input kind   = "EMA" from ["SMA", "EMA", "WMA"] "Average"
input source = close "Source"
input tf     = 1h "Timeframe"
input band   = up "Band colour"
input other  = symbol("ETH/USD") "Compare with"

group "Levels" {
    input upper = 70 "Overbought"
    input lower = 30 "Oversold"
}

let mid = (upper + lower) / 2       // starts fresh on every bar
state peak = na                     // carries over from bar to bar
peak = max(peak[1] ?? high, high)
```

- **`input`** takes its type from the default. `from a to b` and `step` bound a number, a fraction
  or a risk multiple (`3R from 1R to 10R step 0.5R`), both ends included. `from [...]` lists
  choices, and a series default such as `close` lets the user pick a column. A `symbol(...)` default
  lets the user pick a market. The text at the end is the label in the settings window, and `group`
  puts inputs in a section.
- An input's default is written out: a literal such as `14`, `25%`, `3R`, `"EMA"`, `1h`, `true` or
  `#7c5cff`, a negative number, a built-in constant such as `up`, a bar field (`open`, `high`,
  `low`, `close`, `volume`, `hl2`, `hlc3` or `ohlc4`), or `symbol("…")`. Only a number, a fraction
  or a risk input has `from … to` and `step`, and only a number, a text or a risk input has choices.
  Each bound, step and choice has the default's type, and is written out too: a literal, a negative
  number, or text without a `{…}`. A name, brackets, arithmetic and `na` aren't. A part
  that isn't written out gives that error, and one for a text that's too long (§5), but none for an
  undeclared name in it, because declaring the name wouldn't help. An input whose default is a bar
  field has no range, step or choices.
- An input can't contradict itself: `from` isn't above `to`, `step` is above 0, and the default is in
  the range, or one of the choices. The default needn't be a whole number of steps from `from`:
  `14 from 2 to 200 step 5` starts at 14. Nor does `step` limit the value. It's what the settings
  window offers, so with `step 1` a host may still set 14.5, and an input passed as a length has to
  be whole all the same ([BUILTINS.md](BUILTINS.md) §2).
- **`let`** declares a variable that starts fresh on every bar. It can be assigned later in the same
  bar, which loops need.
- **`state`** starts at its initial value on the first bar and carries what it was assigned over to the
  next (§3). Before the first line that assigns it, read last bar's value as `peak[1]`; a bare `peak`
  there is an error ([ADR 0003](adr/0003-state-reads-before-assignment.md)). After that line, `peak` is
  the value assigned so far on this bar, or last bar's value if the branch that assigns it didn't run.
  On the first bar, `peak[1]` is the initial value.
- Both are assigned with `=`, or with `+=`, `-=`, `*=` and `/=`: `total += x` is `total = total + x`.
  On a `state` before its first assignment that read is an error too, so write
  `streak = streak[1] + 1` ([ADR 0010](adr/0010-naming-from-the-corpus.md)).
- Before a `state`'s first assignment, `peak[0]` is this bar's value, so it's an error as a bare
  `peak` is. A field's history, `peak.price[1]`, is `peak[1].price`, so it's fine. A `state` that
  nothing assigns keeps its initial value on every bar, so reading it bare is fine:
  `state first = time` is the first bar's time.
- A name can't be declared twice in one scope, and inner scopes can't hide outer names.

The errors for an input that contradicts itself, one at most for each input. They come before any
about what a built-in it's passed to takes ([BUILTINS.md](BUILTINS.md) §2):

| Script | Message |
|---|---|
| `input n = 5 from 10 to 20` | `n` defaults to 5, but it goes from 10 to 20; write a default in that range |
| `input n = 15 from 20 to 10` | `n` goes from 20 to 10, so no value fits; write `from 10 to 20` |
| `input n = 14 step 0` | `n` has a `step` of 0, and a step has to be above 0; write one such as `step 1` |
| `input kind = "EMA" from ["SMA", "WMA"]` | `kind` defaults to "EMA", which isn't one of its choices; add it to them, or make one of them the default |

**Scopes.** The script is a scope, each function's parameters and body are one, and so is each
block. A name is visible from its declaration to the end of its scope, so a use goes below the
declaration. A `let`, `state` or `input` is declared at the end of its statement and can't read
itself. A function's name is visible from the `fn` on, and a `for` loop's variable only inside its
block. A function can't see the script's `let` and `state` (§9), so its own parameters and locals
may use their names, and in it such a name means the built-in if there is one. The header comes
before every declaration, and takes no names (§2). Only a `let` or a `state` can be
assigned.

The errors for names:

| Script | Message |
|---|---|
| `rsii(close, 14)` | `rsii` isn't declared; did you mean `rsi`? |
| `plot(fastt, "Fast")`, with no name near it | `fastt` isn't declared; declare it above this line, as in `let fastt = …` |
| `let a = b`, with `let b = 1` on line 9 | `b` is used before its declaration on line 9; move the declaration above this line |
| `let x = x + 1` | `x` is read in its own declaration, where it has no value yet; read last bar's value with `x[1]` after the declaration, or use another name |
| `let r = 1`, with `let r` on line 3 in the same scope | `r` is already declared on line 3; to change it, write `r = …` |
| `fn f(a, a)` on line 3 | `a` is already declared on line 3; pick another name |
| `let length = 2` in a block, with `input length` on line 3 | `length` is already declared on line 3, outside this block or function; pick another name |
| `let sum = 0` | `sum` is a built-in function (BUILTINS.md §9); pick another name |
| `let close = 0` | `close` is a built-in value (BUILTINS.md §4); pick another name |
| `let all = 0` | `all` is reserved (BUILTINS.md §3); pick another name |
| `return x` outside a function | `return` only goes in a function's body |
| `r` in a function, for the script's `let r` | `r` is the script's `let`, which a function can't read; pass it in as a parameter |
| `peak = high` in a function, for the script's `state peak` | `peak` is the script's `state`, which a function can't change; return the new value and assign it outside the function |
| `let a = peak`, above `peak = high` on line 5, for `state peak` | `peak` is a `state`, and this reads it before line 5 assigns it; write `peak[1]` for its value on the bar before |
| `streak += 1` as the first assignment of `state streak` | `streak` is a `state`, and `+=` reads it before it's first assigned; write `streak = streak[1] + 1` |
| `length = 3`, for `input length` | `length` is an input, so it can't be assigned; declare a `let` for the new value |
| `close = 3` | `close` is built in, so it can't be assigned; declare a `let` for the new value |

Assigning a parameter, a loop variable, a function or a library gives the same message as an input,
with `a parameter`, `a loop variable`, `a function` or `a library` in place of `an input`. The
suggestion is the closest in spelling, ignoring case, of the built-ins and the 500 visible names
declared nearest above, at most a third of the name's letters away, rounded down, and at least one.
A name longer than 32 letters gets none.

## 7. Expressions

Operators, from tightest to loosest:

| Operators | |
|---|---|
| `x[n]` `x.field` `f(…)` | History, field, call |
| `-x` | Negation |
| `*` `/` `mod` | `mod` is the remainder, with the sign of the left side: `-7 mod 3` is `-1` |
| `+` `-` | `+` also joins text |
| `??` | `na` fallback |
| `<` `<=` `>` `>=` `==` `!=` `is na` `is not na` | Comparison |
| `not` | |
| `and` | |
| `or` | |
| `if … then … else …` | Conditional |

Every argument list works the same way: positional arguments, then named ones written `name: value`,
all separated by commas. A name followed by `:` starts a named argument. Built-ins pass each
parameter as BUILTINS.md §1 says. A function the script declares takes every parameter in order.

A call that gives a value can't stand on its own line: assign the value with `let` or pass it on.
One that gives no value, such as `plot` or `push`, only stands on its own line.

`+` joins text only to text. To put a value in text, write it in braces: `"RSI {r}"`. A value in
braces is a number, text, a bool or a timeframe, and `{r:2}` sets the decimals of a number.

```chartscript
let found = pivot_high(high, left: 5, right: 5)
plot(r, "RSI", color: tint, width: 2)
```

`if` as an expression needs `else`, and both sides have the same type:

```chartscript
let tint = if r > upper then down else if r < lower then up else muted
```

`==` and `!=` compare two values of the same type, except lists and records. A fraction and a number
are different types. Two colours are equal when they're built the same way: the same role or hex
value, the same opacity, and the same mix. A role never equals a hex value. Two texts are equal when
they have exactly the same characters, so `"a"` isn't `"A"`, and `é` written as one character isn't `e`
with an accent after it. `<`, `<=`, `>` and `>=`
compare numbers and fractions, and a fraction compared with a number is its plain value. `??` takes
two numbers or two colours, and `is na` a number or a colour, the types that can be `na`. Both
sides of `??` run on every bar, as with Pine's `nz()`, so a stateful call may go on its right
(§9).

`record(name: value, …)` makes a record from named fields. Two records have the same type when they
have the same field names and field types. History on a record is per field: `p[1].price` is
`p.price[1]`. On a `bars(…)` record each field counts `tf` bars, so `daily[1].close` is the daily
close before ([ADR 0007](adr/0007-record-values.md)). A record has at most 64 fields, counting
those of the records inside it ([ADR 0014](adr/0014-the-vm.md)).

In a `for` loop, ranges are `a..b`, which excludes `b`, and `a..=b`, which includes it. The loop
starts at `a` and counts up by 1. A bound that is `na` runs it zero times.

The errors for types and calls:

| Script | Message |
|---|---|
| `plot(close, "Close", color: 1)` | `plot`'s `color:` takes a colour; this is a number |
| `fill(a, b, opacity: 10)` | `fill`'s `opacity:` takes a fraction; this is a number; write a fraction with `%`, such as `10%` |
| `sma(close, 50%)` | `sma`'s `length` takes a number; this is a fraction; write it as the plain number `0.5` |
| `sma(close, share)`, for `input share = 50%` | `sma`'s `length` takes a number; this is a fraction; write it as a plain number, such as `0.5` for `50%` |
| `alert(r)`, for a number `r` | `alert`'s `message` takes text; this is a number; put it in text with braces, as in `"{x}"` |
| `bars_since(close)` | `bars_since`'s `cond` takes a bool; this is a number; compare it, as in `x > 0` |
| `bars("D")` | `bars`'s `tf` takes a timeframe; this is text; write a timeframe such as `1d` or `4h` |
| `paint_candles("red")` | `paint_candles`'s `color` takes a colour; this is text; write a colour such as `up` or `#7c5cff` |
| `show("RSI", "Now", up)` | `show`'s `value` takes a number, text or a bool; this is a colour |
| `strategy "s", fees: 0.1` | `strategy`'s `fees:` takes a fraction; this is a number; write a fraction with `%`, such as `10%` |
| `if volume {` | the condition of `if` is a bool, such as `close > open`; this is a number |
| `when 1 {` | the condition of `when` is a bool, such as `close > open`; this is a number |
| `close > open and 1` | `and` takes bools, such as `close > open`; this is a number |
| `up * 2` | `*` takes numbers; this is a colour |
| `5% mod 2` | `mod` takes numbers; this is a fraction |
| `close < "a"` | `<` compares numbers and fractions; this is text |
| `"RSI " + r` | `+` joins text only to text; to put a value in text, write it in braces, as in `"RSI {r}"` |
| `close + 2%` | a fraction and a plain number can't be added or subtracted; for 2% more than `x`, write `x + x * 2%` |
| `50% * 50%` | two fractions can't be multiplied or divided; write one as a plain number, such as `0.5` |
| `close / 50%` | `/` can't divide by a fraction; write it as a plain number, such as `0.5` |
| `side == 1`, for `state side = flat` | `==` compares two values of the same type; the sides are a side and a number |
| `bb == bb`, for `let bb = bbands(close)` | `==` doesn't compare records; compare their fields, as in `a.price == b.price` |
| `xs != xs`, for a list `xs` | `!=` doesn't compare lists |
| `close ?? up` | both sides of `??` have one type; the sides are a number and a colour |
| `true ?? false` | `??` replaces `na`, which only a number or a colour can be; this is a bool |
| `hit is na`, for a bool `hit` | `is na` checks a number or a colour, which can be `na`; this is a bool |
| `if c then 1 else "x"` | the branches of an `if` give one type; this one is text, and the first is a number |
| `if c then "x" else na` | the branches of an `if` give one type; this one is `na`, and the first is text; `na` is a missing number or colour, so write `""` for empty text instead |
| `x = "a"`, for `let x = 1` | `x` holds a number, so it can't hold text |
| `hit = true`, for `state hit = na` | `hit` holds `na`, so it can't hold a bool; `na` is a missing number or colour, so write `false` instead |
| `return "x"` after `return 1` | an earlier `return` gives a number, so this one can't give text |
| `fn f(a)` whose body returns only inside an `if` | `f` doesn't return a value on every path; end its body with a `return` |
| `twice(up)`, after `twice(1)` on line 4, for `fn twice(a)` | `twice`'s `a` takes a number (fixed as a number by the call on line 4); this is a colour; write the parameter's type, or write a second function |
| `same(na)`, for `fn same(a) = a` | `same`'s `a` has no type yet, and `na` could be a number or a colour; write the parameter's type, as in `a: number` |
| `value_when(close > open, xs)`, for a list `xs` | `value_when`'s `src` keeps values from earlier bars, which a list has none of; pass one of its items |
| `exit(flat)` | `exit`'s `side` is `long`, `short` or `all`, written out |
| `xs.push("a")` after `xs.push(1)` | this list holds numbers; this is text |
| `xs.push(record(bar: "a"))`, after `xs.at(0).bar` is used as a number | this list holds records with `bar` (a number); this is a record with `bar` (text) |
| `let p = plot(close, "Close")` | `plot` gives no value; call it on its own line, without `let` |
| `sma(close, 14)` on its own line | this call's value is never used; assign it with `let`, or pass it to a function such as `plot` |
| `close(1)` | this is a number, so it can't be called |
| `let t = tr` | `tr` is a function; call it, as in `tr()` |
| `let s = sma` | `sma` is a function; call it, as in `sma(…)` |
| `let l = lv`, for `use "levels" 1.x as lv` | `lv` is a library; call one of its functions, as in `lv.name(…)` |
| `bb.lowr`, for `let bb = bbands(close)` | this record has no field `lowr`; did you mean `lower`? |
| `bb.top`, for `let bb = bbands(close)` | this record has no field `top`; its fields are `lower`, `mid` and `upper` |
| `close.high` | this is a number, which has no fields |
| `x.price`, for `let x = na` | this is `na`, which has no fields |
| `xs.size`, for a list `xs` | `size` is a list method; call it with brackets, as in `xs.size()` |
| `xs.get(0)` | a list has no `get`; did you mean `at`? |
| `xs.first()` | a list has no `first`; its methods are `push`, `at`, `set`, `remove`, `size` and `clear` |
| `close.push(1)` | `push` is a list method, and this is a number |
| `xs.push(1)`, for `state xs = na` | `push` is a list method, and this is `na` |
| `plot(r, "RSI", linewidth: 2)` | `plot` has no `linewidth:`; did you mean `width:`? |
| `plot(r, "RSI", style: histogram)` | `plot` has no `style:`; did you mean `kind:`? |
| `sma(close, 14, offset: 1)` | `sma` has no `offset:`; it takes `(src, length)` |
| `sma(close)` | `sma` needs `length`; it takes `(src, length)` |
| `enter(long)` | `enter` needs `size:`; it takes `(side, size:, stop: na, take: na, stop_price: na, take_price: na, trail: na, limit: na)` |
| `sma(close, 14, 2)` | `sma` takes `(src, length)`; remove this value |
| `bbands(close, 20)` | `bbands` has more than one optional parameter, so it takes `length:` by name; write `length: 20` |
| `list(5)` | `list` takes `capacity:` by name; write `capacity: 5` |
| `sma(close, length: 14)` | `sma` takes `length` in order, without its name; write `14` |
| `plot(r, "RSI", color: up, color: down)` | `color:` is given twice; remove one |
| `plot(r, color: up, "RSI")` | values in order come before named ones; move this one before `color:` |
| `let x = 3R` | `3R` is a multiple of the stop, so it can only be the value of `take:` or `trail:` |
| `"Target {reward}"`, for `input reward = 3R` | `reward` is a multiple of the stop, so it can only be the value of `take:` or `trail:` |
| `enter(long, size: 25%, take: 3R)` | `3R` is a multiple of the stop, so this call needs `stop:` or `stop_price:` too |
| `enter(long, size: 25%, stop: 10, stop_price: 90)` | `stop:` and `stop_price:` are two ways to set one thing; keep one |
| `label("Up")` in a script `in pane` | `label` in a pane needs `at:`, because its default, `close`, is on the chart's price scale |
| `indicator "RSI {n}"` | a script's name can't change, so it can't have a `{…}`; for plain braces, write `{{` and `}}` |
| `strategy "s", capital: cap` | `capital:` has to be a plain value, such as `10_000`, because it's read before the script runs; it can't be `na`, and it can't have a name, brackets or arithmetic |
| `strategy "s", capital: 0` | `capital:` has to be above 0, because the account starts with it; this one is 0 |
| `strategy "s", slippage: -1%` | `slippage:` has to be from 0% to 100%; this one is -1% |
| `strategy "s", pyramiding: 0` | `pyramiding:` has to be a whole number from 1 to 1,000, because it's the most entries a position can have, the first one included; this one is 0; write `1` to never add to a position |
| `input n = 2 * 7 "N"` | an input's default is written out, such as `14`, `25%`, `"EMA"`, `up` or `close`; work out other values in a `let` below the input |
| `input n = 15 from lo to 20 "N"`, for `let lo = 10` | the `from` of a number input is written out, such as `14`; write the value itself, without a name, brackets or arithmetic |
| `input src = close from [1, 2] "Source"` | an input whose default is a bar field lets the user pick another one, so it has no range, step or choices; leave them out |
| `input n = 14 from 1% to 50 "N"` | the `from` of a number input is a number; this is a fraction |
| `input reward = 3R from 1R to 10R step 0.5 "Target"` | the `step` of a risk input is a multiple of R; write `0.5R` |
| `input reward = 3R from 1R to 10R step 1% "Target"` | the `step` of a risk input is a multiple of the stop; this is a fraction |
| `input share = 5% from 1% to 50% step 0.1 "Share"` | the `step` of a fraction input is a fraction; write it with `%`, as in `0.1%` |
| `input kind = "EMA" from ["SMA", 2] "Average"` | each choice of a text input is text; this is a number |
| `input kind = "EMA" from 1 to 2 "Average"` | a text input has no range; list its choices instead, as in `from ["A", "B"]` |
| `input tint = up from [up, down] "Colour"` | a colour input has no choices |
| `input enabled = true from 0 to 1 "On"` | a bool input has no range |
| `"{hit:2}"`, for a bool `hit` | `:2` sets how many decimals a number prints with; this is a bool |
| `"{up}"` | `{…}` in text prints a number, text, a bool or a timeframe; this is a colour |
| A text, name, title or label with 1,025 bytes, not counting its `{…}` | this text has 1,025 bytes written out; text can be at most 1,024 bytes |
| `let up = #00ff00` | `up` is a built-in colour (BUILTINS.md §3), so a colour can't have that name; pick another name |
| `fn f(long: side)` | `long` is a built-in side (BUILTINS.md §3), so a side can't have that name; pick another name |
| `xs = list(capacity: 5)`, for a list `xs` | `xs` is a list, so it can't be assigned after its declaration; change it with `push`, `set`, `remove` or `clear` |
| `xs.push(x)` in `for x in xs { … }` | `xs` can't change inside a `for` over its own items; loop over its places with `at` instead |
| `xs.push(1)`, for a parameter `xs` | `xs` is a parameter, and a function can't change a list it's passed; change a copy, as in `let copy = xs` |
| `list(capacity: 5).push(1)` | `push` only changes a list declared with `let` or `state`, by its name; a `let` of this one is a new list, so changing it changes no other |
| `for i in close {` | `for` goes over a range, as in `0..length`, or over a list; this is a number |
| `for i in 0.."a" {` | the ends of a range are numbers; this is text |
| `close["a"]` | `[…]` counts bars back with a number; this is text |
| `record(1)` or `record()` | `record` takes named fields, as in `record(price: high, bar: bar_index)` |
| `record(items: xs)`, for a list `xs`, or `record(a: v)` in a function that a call passes a list as `v` | a record's field can't hold a list |
| `xs.push(ys)`, for lists `xs` and `ys`, or `xs.push(v)` in a function that a call passes a list as `v` | a list can't hold lists |
| `record(a: 1, a: 2)` | `a:` is given twice; remove one |
| A record with 65 fields, counting those of the records inside it | a record has at most 64 fields, counting those of the records inside it |
| `fn f(a: float)` | `float` isn't a type; write `number` |
| `fn f(a: string)` | `string` isn't a type; write `text` |
| `fn f(a: list)` | a parameter's type can't be `list`; leave it out, and it's worked out from the calls |
| `fn f(a: price)` | `price` isn't a type; the types are `number`, `bool`, `text`, `color`, `dash`, `kind`, `shape`, `place`, `side`, `timeframe`, `fraction` and `symbol` |
| `fn f(r: risk)` | a parameter's type can't be `risk`, because a multiple of the stop only goes in `take:` and `trail:`; pass it to `enter` there |

Pine's `int`, `series` and `simple` get `number` as their fix, as `float` does. A value passed to
a function the script declares gets the argument message with the function's name, as in
`` `mid`'s `a` takes a number; this is text ``. A message lists at most 8 parameters: past that,
the first two, `…` and the last.

Some of Pine's argument names get the one they stand for:

| Pine | Fix |
|---|---|
| `linewidth:` | `width:` |
| `linestyle:` | `dash:` |
| `location:` | `place:` |
| `transp:` | `opacity:` |
| `source:` | `src:` |
| `style:` | `kind:`, `shape:` or `dash:`, whichever the function takes |

Any other argument or field gets the closest in spelling, as for names (§6). A list's `length`,
`len` and `count` get `size`, and `unshift`, `append` and `add` get `push`.

## 8. Statements

### Output

Outputs are calls to built-ins:

```chartscript
plot(r, "RSI", color: tint, width: 2, kind: line)
hline(upper, "Overbought", dash: dashed, color: muted)
fill(r, mid, color: accent, opacity: 10%)
paint_candles(tint)
paint_background(tint, opacity: 8%)
marker(crossover(r, lower), "Up", shape: triangle_up, at: lower, color: up)
show("RSI", "1h", r, color: tint)
```

Each plot, level and marker gets an entry in the settings window, and so does each colour an output can
have. Users can restyle a script there without editing it. A name counts with every colour assigned to it
anywhere in the script, so one used for two colours can give an entry that never shows. A second name
removes it (BUILTINS.md §5).

The `title` of a `plot`, `hline` or `marker` names its entry, so it's written out and no two match, not
even those of a `plot` and a `marker`:

| Script | Message |
|---|---|
| `plot(close, "Close at {close}")` | `plot`'s `title` names its entry in the settings window, so it can't change; write a text without a `{…}`, such as `"Average"` |
| `plot(high, "Price")`, after `plot(low, "Price")` on line 3 | the `plot` on line 3 already has this title, and each title names one entry in the settings window; give this one a title of its own |

**Candle and background colours are layers.** Each script that calls `paint_candles` gets a layer in
the chart's layer list. The top layer decides a candle's colour, and a new script's layer goes on top
until the user drags it elsewhere. A layer that gives `na` for a bar has no opinion, so the layer below
shows through. Scripts that colour some bars and scripts that colour others then combine. Each layer can
be switched off without hiding the script's plots, and inspecting a candle shows which layer coloured
it. `paint_background` layers blend by their opacity instead.

**Markers** put a small shape on every bar where a condition holds, like Pine's `plotshape`. A
marker is one entry in the settings window, however many bars it shows on, besides those of its colours
([ADR 0008](adr/0008-markers.md)).

**Readouts.** `show(row, column, value)` fills one cell of the script's readout table, with an optional
`color:`. The script supplies the values only. Where the table sits, as a chart corner, a panel or a
floating box, and how it looks are user settings, and the first-party `panel.readout` plugin draws it.

### Control flow

```chartscript
state streak = 0
if close > open {
    streak = streak[1] + 1
} else {
    streak = 0
}

let total = 0
for i in 0..length {
    total += close[i]
}
```

`for` loops over a range, whose bounds are fixed before the loop starts, or over a list. Each run of
a bar gets 1,000,000 units of fuel, and everything it runs uses some
([ADR 0023](adr/0023-what-an-operation-costs.md)):

| What runs | Units |
|---|---|
| An operator (the `-` in `-5` included), an `if … then … else` expression or a history read | 1 |
| The condition of an `if` statement, an `else if` or a `when` | 1, besides the operations in it |
| An assignment, `+=` and the like included, or a `return` | 1 |
| A call | 1, 1 for each argument, and what a function's body runs |
| A `for` loop | 1 to start, and for each pass 1 and what its body runs |
| A text with `{…}` in it | 1 for each `{…}` |

Some of these cost more when they handle a lot of data:

| Extra work | Units added |
|---|---|
| A built-in that looks back over a window or reads inner bars | The bars it counts: `sma(close, 50)` adds 50. A running one such as `ema` or `rsi` adds nothing (BUILTINS.md §2) |
| `pow` | 2 |
| Copying a record or a list, as `let a = b` does | 1 for every 8 values, rounded down. A record's values are its fields, and a list's are its items times their fields (BUILTINS.md §12) |
| Making a text with `+` or `{…}` | 1 for every 16 bytes of it, rounded up, also when a `+` adds an empty text |
| Comparing two texts, or drawing with a `key:` | 1 for every 16 bytes of the shorter text or of the key, rounded down |
| Taking back what the last tick drew | 1 for each drawing removed or put back |

A run also starts by paying for what the script keeps from bar to bar: 1, and 1 for every 8 values
of its `state` (lists aside), its `when` conditions and the series of its own that it reads with
history, `position` and `equity` included. Bar fields such as `close` and constants such as `long` are
free here.

The first `push`, `set`, `remove` or `clear` that a run makes on a `state` list adds 1 for every 8 values the
list held when the last bar closed, for the copy that lets the next run start from there. A `state` list that
a run leaves alone adds nothing here. But `state kept = xs` pays for the copy of `xs` on every run, though
only the first bar uses it, because a `state`'s first value is worked out on every run.

Inputs, names, literals, brackets and reading a field cost nothing. A one-line function's `= …` counts as
its `return`. Code on a `bars(…)` timeframe pays again for each of that timeframe's bars that arrived
(BUILTINS.md §11). The loop above costs 1 + 3 × `length`: each pass costs 1, `close[i]` 1 and `+=` 1.
A loop inside another pays its whole cost on every pass of the outer one, so nested loops are the
usual reason a script runs out.

A script that runs out of fuel in a bar's final
pass stops, and the error names the line it was on. A tick that runs out is skipped, and the open
bar keeps what the last tick gave ([ADR 0014](adr/0014-the-vm.md)). The same goes for a run that makes a
text longer than 1,024 bytes.

### Events: `when`

```chartscript
when r > upper {
    alert("RSI above {upper}")
}

when crossunder(r, upper) on tick {
    alert("RSI fell below {upper}")
}
```

A `when` block runs on the bar where its condition turns true: true now, and not on the bar before
([ADR 0002](adr/0002-when-fires-on-the-change.md)). The first alert above fires once, on the bar RSI
goes above `upper`. Before the first bar the condition counts as false. `when` is only allowed at the
top level of a script.

It otherwise runs like an `if` block, and its `state` changes roll back the same way (§3). The
differences:

- **It may contain effects.** `alert`, `label`, `segment`, `box`, `enter`, `exit` and `cancel`
  anywhere else are a compile error that suggests `when`.
- **Each alert and order statement fires at most once per bar**, even when the condition stays
  true for many ticks or the statement sits in a loop. A drawing (`label`, `segment`, `box`) is
  drawn each time its statement runs ([ADR 0018](adr/0018-drawings-fire-each-time-they-run.md)).
- **It waits for the bar to close** by default: the condition is worked out on every tick, but it
  only counts, and the block only runs, in the bar's final pass. `on` changes that:

| Form | Runs |
|---|---|
| none, or `on close` | In the final pass of a bar where the condition turned true |
| `on tick` | On every tick, and in the final pass, where the condition is true and wasn't on the last closed bar. Alerts and orders fire on the first of these |
| `on every bar` | In the final pass of every bar where the condition is true |
| `on every tick` | On every tick, and in the final pass, where the condition is true. Alerts and orders fire on the first of these in each bar |

"The bar before" is always the last closed bar, so a condition that flickers on the open bar sends
an `on tick` alert once at most. The tick forms suit alerts more than orders. `on every bar` suits
a strategy that should enter again whenever its condition still holds after an exit. ADR 0002 ran
an `on tick` block on the first such tick only; [ADR 0014](adr/0014-the-vm.md) runs it on each of
them, so what it does besides alerts and orders follows the latest tick.

Over history there are no ticks, so `on tick` runs like a plain `when`, and `on every tick` like
`on every bar`.

Drawings made on the open bar roll back like `state` (§3). Each run, the final pass included, first
takes back what the bar's earlier runs drew, and brings back what they replaced or pushed out past
the cap. Once the bar closes, its drawings are what the final pass drew
([ADR 0018](adr/0018-drawings-fire-each-time-they-run.md)).

## 9. Functions and libraries

```chartscript
fn mid(a, b) = (a + b) / 2

fn trend_age(len) {
    state age = 0
    age = if close > ema(close, len) then age[1] + 1 else 0
    return age
}
```

A function can read its parameters, the inputs and the built-ins, but not the script's `let` and
`state`. It can't call itself, and it can't call outputs or effects: it returns a value, and the
script draws it.

**Stateful calls.** A function with `state` keeps separate state for each place it's called, so
`trend_age(20)` and `trend_age(50)` count separately. `ema` and the other window built-ins work the same
way. For that state to stay correct, a stateful call has to run on every bar:

- Inside an `if` or `when` block, the branches of `if … then … else`, or the right side of `and` and
  `or`, a stateful call is an error. The condition of a `when` runs on every bar, so it may hold
  one. So may the condition of the first `if` in a chain, wherever the `if` statement itself may: an
  `if` inside another block is in a branch too. An `else if` condition runs only when the ones
  before it were false, so it's part of the `else` branch and may not
  ([ADR 0021](adr/0021-stateful-calls-in-else-if.md)). The fix the error suggests is a `let` before
  the `if`.
- Inside `for`, the loop's bounds must be constants, so the number of copies is fixed.
- An early `return`, one inside an `if` or a `for`, may end the function, so what comes after it
  doesn't run on every bar. A stateful call there is an error, and so is declaring a `state`.
  Assigning a `state` declared above it is fine. A `for` with a `return` in it may stop after any
  pass, and the later passes then miss that bar. So a stateful call anywhere in that loop's body is
  an error, even above the `return` ([ADR 0026](adr/0026-stateful-calls-after-an-early-return.md)).

A function is stateful when it declares `state`, calls something stateful, or reads the history of a
parameter, of its own `let` or `state`, or of a computed expression, even with `[0]`, because each
call keeps its own copy of that history. A loop's bounds and a length take the same constants
([BUILTINS.md](BUILTINS.md) §2), and a parameter counts as one when every call passes a constant
for it. When every index into a series is bounded by constants, the script keeps just that much
history. Otherwise it keeps 5,000 bars, and the checker will warn about it (#128)
([ADR 0006](adr/0006-state-and-loops-in-functions.md)). An index is bounded when it's a constant, the
variable of a loop whose start and end are bounded, `+`, `-` or `*` on those, or a `let` or parameter
that holds one and is never assigned again. A call isn't, so `src[min(i, 10)]` keeps 5,000 bars, and
a loop that ends at 10 keeps 10
([ADR 0024](adr/0024-how-far-back-an-index-reads.md)).

```chartscript
fn rate(src, length) {
    let total = 0
    for i in 0..length {
        total += src[i] - src[i + 1]
    }
    return total / length
}
let r = rate(close, 10)                 // keeps the 10 bars of close before this one
```

A `for` over a list has no constant bounds, so a stateful call can't go in one. A parameter that
bounds a `for` holding a stateful call needs a constant from every call, and so does a parameter
passed on to one, so the error is at the call that passes something else. A loop's own variable
isn't a constant either, even in a loop that's unrolled, where each copy has a value of its own:
with a `rate` whose loop holds `total += ema(src, 3)`, `for i in 1..4 { t += rate(close, i) }` is
an error. This rule may be loosened later.

Reading the history of a computed value, such as `(a + b)[1]`, keeps that value from bar to bar,
so it goes where a stateful call goes, even with `[0]`. History on the script's names doesn't: a
bar field, an input, a `let` or `state`, or a field of `bars(…)`, as in `bars(1d).close[1]`, which
the script keeps anyway ([ADR 0003](adr/0003-state-reads-before-assignment.md)).

A function can only call the functions declared above it (§6), so two functions can't call each
other. A call of a library's function is checked once the compiler reads the library (#41).

The errors for where things go:

| Script | Message |
|---|---|
| `alert("Up")` at the top level | `alert` can only be used inside `when`; put it in a `when` block, with the condition it should run on |
| `alert("Up")` in an `if` block | `alert` can only be used inside `when`, not `if`; write `when` in place of `if`, and add `on every bar` to run it on every bar where the condition holds |
| `alert("Up")` in a `for` block | `alert` can only be used inside `when`; put the `for` inside a `when` block |
| `alert("x")` in a function | `alert` is an effect, which a function can't call; return a value, and call `alert` in a `when` outside the function |
| `plot(a, "A")` in a function | `plot` is an output, which a function can't call; return the value, and call `plot` outside the function |
| `plot(close, "Close")` in an `if` block | `plot` goes outside every block, because it's a fixed entry in the settings window; move it out of the `if`, and give it `na` on the bars it shouldn't draw, as in `if c then x else na` |
| `marker(true, "Up")` in an `if` block | `marker` goes outside every block, because it's a fixed entry in the settings window; move it out of the `if`, and pass the condition as its first value |
| `paint_candles(up)` in an `if` block (also `fill`, `paint_background`) | `paint_candles` goes outside every block, because it's a fixed entry in the settings window; move it out of the `if`, and give its colour `na` on the bars it shouldn't paint |
| `hline(50, "Mid")` in an `if` block (also `show`) | `hline` goes outside every block, because it's a fixed entry in the settings window; move it out of the `if` |
| `when` in an `if` or `when` block | `when` only goes at the top level of a script, because each one remembers its condition from the bar before; move it out of the `if`, and join the conditions with `and`, as in `when a and b` |
| `when` in a `for` block | `when` only goes at the top level of a script, because each one remembers its condition from the bar before; move it out of the `for` |
| `when` in a function | `when` only goes at the top level of a script, because each one remembers its condition from the bar before; return a value, and use it in a `when` outside the function |
| `state s = 0` in an `if` block | `state` only goes at the top level of a script or of a function, because a `state` in a block would start on whichever bar the block first runs; declare it above the `if`, and assign it in the block |
| `fn f(a) = f(a)` | `f` can't call itself; loop with `for`, or keep a running value in a `state` |
| `ema(close, 10)` in an `if` block | `ema` has to run on every bar, so it can't be called inside `if`, which doesn't run on every bar; put it in a `let` above the `if` |
| `atr(14)` in a `when` block | `atr` has to run on every bar, so it can't be called inside `when`, which doesn't run on every bar; put it in a `let` above the `when` |
| `else if crossunder(close, open) {` | `crossunder` has to run on every bar, so it can't be called in an `else if` condition, which only runs when the conditions before it were false; put it in a `let` above the `if` |
| `if c then ema(close, 5) else 0` | `ema` has to run on every bar, so it can't be called in a branch of `if … then … else`, which only runs when it's chosen; put it in a `let` above this line |
| `c and crossover(close, open)` | `crossover` has to run on every bar, so it can't be called on the right of `and`, which only runs when the left side is true; put it in a `let` above this line |
| `c or crossover(close, open)` | `crossover` has to run on every bar, so it can't be called on the right of `or`, which only runs when the left side is false; put it in a `let` above this line |
| `ema(close, 3)` in `for i in 0..n`, for `let n = bar_index` | `ema` has to run on every bar, so it can't be called inside a `for` whose bounds aren't constants, which can't be unrolled; put it in a `let` above the `for`, or make the bounds constants |
| `ema(x, 3)` in `for x in xs`, for a list `xs` | `ema` has to run on every bar, so it can't be called inside a `for` over a list, whose number of items changes from bar to bar; put it in a `let` above the `for`, or loop over a range with constant bounds |
| `ema(x, 5)` after `if c { return 0 }` | `ema` has to run on every bar, so it can't be called after an `if` with a `return` in it, which ends the function on some bars; put it in a `let` above that `if` |
| `ema(x, 5)` in `for i in 0..3`, with a `return` in the loop | `ema` has to run on every bar, so it can't be called inside a `for` with a `return` in it, which ends the loop early on some bars; put it in a `let` above the `for`, or assign the result to a `let` declared above the `for`, and `return` it below the loop |
| `state s = 0` after `if c { return 0 }` | `state` can't be declared after an `if` with a `return` in it, because it would only start on the first bar that gets past the `return`; declare it above that `if` |
| `(close + open)[1]` in an `if` block | `(close + open)[1]` reads the history of a computed value, which is kept from bar to bar, so it can't be read inside `if`, which doesn't run on every bar; put the value in a `let` above the `if`, and read that name's history |
| `rate(close, bar_index)`, where `rate`'s loop holds `total += ema(src, 3)` | `rate`'s `length` sets the bounds of a `for` that keeps state, so every call must pass a constant for it, such as a literal or an input; `bar_index` isn't one |
| `let a = all` | `all` only goes in `exit(all)`, where it means both sides |
| `plot(close, "Close", color: live)` | `live` is the host's colour for live values, which a script can't use; pick another colour, such as `accent` |

A stateful call nested in another's arguments, as in `ema(rsi(close, 14), 5)`, gets no error of its
own, because moving the outer call moves it too. The same goes for any other placement error in
those arguments, such as the `rsi` in `ema(if c then rsi(close, 14) else 50, 5)`: it appears once
the outer call is moved.

Libraries share functions:

```chartscript
chartscript 1
library "levels" version 1.0
export fn mid(a: number, b: number) = (a + b) / 2
```

```chartscript
use "levels" 1.x as lv
plot(lv.mid(high, low), "Mid")
```

After `version` and `use "…"`, `1.0`, `1.10` and `1.x` are read as versions, not numbers. The library's
code is compiled into each script that uses it, so it isn't a node of its own.

A library's `version 1.0` is the library's own version, under the language version on its own
first line. Each file compiles under its own language version. A script may use a library written
for the same language version or an older one. A library written for a newer one is an error:

```
Line 3, column 5: the library "levels" is written for ChartScript 3, and this script for ChartScript 2; upgrade this script to use it
```

After `.`, any word is a name, even one that a later language version made a keyword, so every
function a library exports stays callable from scripts of later versions.

## 10. Built-ins

The indicator built-ins run the same code as AChart's indicator plugins (`ind.rsi` and so on), so
both give the same values ([ADR 0012](adr/0012-indicator-maths-in-the-engine.md)).
[BUILTINS.md](BUILTINS.md) gives every signature, its `na` handling and which calls keep state.

| Group | Names |
|---|---|
| Bar | `open` `high` `low` `close` `volume` `hl2` `hlc3` `ohlc4` `time` `bar_index` `is_closed` `heikin_ashi` |
| Math | `abs` `min` `max` `round` `floor` `ceil` `sqrt` `pow` `log` `exp` `clamp` |
| Colours | `fade` `mix` |
| Records | `record` |
| Averages | `sma` `ema` `rma` `wma` `vwma` `hma` `vwap` |
| Oscillators | `rsi` `stoch` `macd` `cci` `mfi` `roc` |
| Trend and volatility | `tr` `atr` `adx` `bbands` `keltner` `donchian` `supertrend` `ichimoku` `stdev` |
| Windows | `highest` `lowest` `sum` `change` `linreg` `bars_since` `value_when` |
| Events | `crossover` `crossunder` `cross` `rising` `falling` `pivot_high` `pivot_low` |
| Other data | `bars(tf)` `bars(tf, symbol: s)` `new_bar(tf)` `intrabars(tf)` `intrabar_delta(tf)` `intrabar_high_time(tf)` |
| Lists | `list(capacity: n)` and its `push` `at` `set` `remove` `size` `clear` |
| Output | `plot` `hline` `fill` `marker` `paint_candles` `paint_background` `show` |
| Effects | `alert` `label` `segment` `box` `enter` `exit` `cancel` |
| Strategy | `position` `equity` |

`bars(tf)` returns a record of series (`open` … `volume`, `time`) on the chart's timeframe or a higher one,
aligned as §3 says. With `symbol:` it reads another market, which must come from a `symbol` input so the
user can see and change every market a script reads. A script reads at most 8 symbols; scanning more is
a screener's job.

A built-in given a `bars` field steps on that timeframe's bars, as history on the field does:
`sma(bars(1d).close, 20)` is the mean of the last 20 daily closes. [BUILTINS.md](BUILTINS.md) §11
says which values step on which bars, and `new_bar(1d)` tells the chart bar where a new daily bar
arrives.

`intrabars(tf)` returns a list of records, one per bar of the lower timeframe `tf` inside the chart
bar:

```chartscript
let up_volume = 0
for b in intrabars(1m) {
    if b.close > b.open {
        up_volume = up_volume + b.volume
    }
}
```

`intrabar_delta(tf)` is that same up-minus-down volume, and `intrabar_high_time(tf)` the time of the
inner bar that made the high, so most scripts never loop over intrabars themselves.

`tf` and `symbol:` must be literals or inputs, because the chart loads each before the first bar.

Lengths, offsets, `mix`'s share, `fade`'s opacity and a few other arguments are constants, worked out before the
first bar ([BUILTINS.md](BUILTINS.md) §2). The errors for constants:

| Script | Message |
|---|---|
| `sma(close, bar_index)` | `sma`'s `length` must be a constant: a literal, an input, or a `let` or arithmetic on them; `bar_index` isn't one |
| `bbands(close, mult: volume / 1000)` | `bbands`'s `mult` must be a constant: a literal, an input, or a `let` or arithmetic on them; `volume / 1000` isn't one; for a width that changes from bar to bar, work out the bands yourself: the upper one is `sma(src, length) + mult * stdev(src, length)`, and the lower one has `-` in place of `+` |
| `ema(close, length)`, for `let length = 14` and `length = 20` on line 4 | `ema`'s `length` must be a constant, and `length` is assigned on line 4, so it isn't one; give the new value its own `let` |
| `sma(close, 0)` | `sma` needs `length` from 1 to 10,000; this one is 0 |
| `sma(close, 2.5)` | `sma` needs a whole number for `length`; this one is 2.5 |
| `sma(close, 0.1 * 3 * 10)` | `sma` needs a whole number for `length`; this one isn't a whole number after rounding |
| `sma(close, length * 2)`, for `input length = 10_000` | `sma` needs `length` from 1 to 10,000; these settings make it 20,000 |
| `plot(close, "C", offset: 2.5)` | `plot` needs a whole number for `offset`; this one is 2.5 |
| `hline(1e300 * 1e300, "H")` | `hline`'s `price` can't be `na`; this one is na |
| `mix(down, up, 150%)` | `mix` needs `share` from 0% to 100%; this one is 150% |
| `fade(up, 150%)` | `fade` needs `opacity` from 0% to 100%; this one is 150% |
| `fill(high, low, opacity: 150%)` | `fill` needs `opacity` from 0% to 100%; this one is 150% |
| `mix(down, up, 100% - 90% - 10%)` | `mix` needs `share` from 0% to 100%; this one falls just outside after rounding |
| `mix(down, up, s * 2)`, for `input s = 60%` | `mix` needs `share` from 0% to 100%; these settings make it 120% |
| `bars(tf)`, for `let tf = 1d` | `bars`'s `tf` must be a literal or an input, because the chart loads it before the first bar; `tf` isn't one |
| `xs.at(-1)` | `at` counts places from the newest item, at 0, so `i` can't be below 0; this one is -1 |
| `input length = 14 from 1 to 20_000` on line 3, passed to `sma` on line 4 | `length` goes to 20,000, but `sma` on line 4 takes at most 10,000; write `to 10_000` |
| `input length = 14 from 1 to 100` on line 3, passed to `hma` on line 4 | `length` starts at 1, but `hma` on line 4 needs at least 2; write `from 2` |
| `input length = 0` on line 3, passed to `sma` on line 4 | `length` defaults to 0, but `sma` on line 4 needs at least 1; write `= 1` |
| `input length = 20_000` on line 3, passed to `sma` on line 4 | `length` defaults to 20,000, but `sma` on line 4 takes at most 10,000; write `= 10_000` |
| `input s = 150%` on line 3, passed to `mix` on line 4 | `s` defaults to 150%, but `mix` on line 4 takes at most 100%; write `= 100%` |
| `input s = 50% from 0% to 150%` on line 3, passed to `mix` on line 4 | `s` goes to 150%, but `mix` on line 4 takes at most 100%; write `to 100%` |
| `input s = 50% from -10% to 100%` on line 3, passed to `mix` on line 4 | `s` starts at -10%, but `mix` on line 4 needs at least 0%; write `from 0%` |
| `input length = 14.5` on line 3, passed to `sma` on line 4 | `length` is a length for `sma` on line 4, so its default must be a whole number; this one is 14.5 |
| `input n = 1 from -1 to 5` on line 3, read as `close[n]` on line 4 | `n` starts at -1, but `[…]` on line 4 needs at least 0; write `from 0` |
| `input n = -1` on line 3, read as `close[n]` on line 4 | `n` defaults to -1, but `[…]` on line 4 needs at least 0; write `= 0` |
| `f(bar_index)`, for `fn f(n) = ema(close, n)` on line 3 | `f`'s `n` sets `ema`'s `length` on line 3, so every call must pass a constant for it, such as a literal or an input; `bar_index` isn't one |
| `f(0)`, for `fn f(n) = ema(close, n)` on line 3 | `f`'s `n` sets `ema`'s `length` on line 3, which goes from 1 to 10,000; this one is 0 |
| `f(2.5)`, for `fn f(n) = ema(close, n)` on line 3 | `f`'s `n` sets `ema`'s `length` on line 3, which must be a whole number; this one is 2.5 |
| `blend(150%)`, for `fn blend(p) = mix(down, up, p)` on line 3 | `blend`'s `p` sets `mix`'s `share` on line 3, which goes from 0% to 100%; this one is 150% |

Other lengths, input parts and functions give the same messages with their names. A constant
index `x[n]` below 0, not whole or `na` gives the errors for `x[-1]`, `x[1.5]` and `x[na]` (§5),
whether it's a number, a `let` or arithmetic; an input passed as an index has its error at the
input. A parameter used as several lengths takes what they all accept, as an input does, and so
does a `let` that holds a parameter or an input as it is. A parameter passed on through
arithmetic, as in `f(n * 2)`, only has to be a constant; one used as an index or a list's place
doesn't. The compiler checks their values in each copy of the function
([ADR 0014](adr/0014-the-vm.md), "Compiling"). An offset and a constant index have no most of
their own: the memory a script may reserve bounds the history it keeps (ADR 0014, "Memory").

`pivot_high(src, left: 5, right: 5)` is `true` on the bar where a high is confirmed, which is `right`
bars after the high itself. It can't be confirmed earlier without looking ahead. Draw at the high with
`label("PH", offset: -5, at: high[5])`.

## 11. Strategies

```chartscript
chartscript 1
strategy "MA cross" on chart, capital: 10_000, fees: 0.05%, slippage: 0.02%

input fast = 20 "Fast"
input slow = 50 "Slow"
let f = ema(close, fast)
let s = ema(close, slow)
let stop_dist = atr(14) * 2

when crossover(f, s) {
    enter(long, size: 25%, stop: stop_dist, take: 3R)
}
when crossunder(f, s) {
    exit(long)
}
```

- `enter(long)` or `enter(short)`. `size:` is a fraction of equity (`25%`) or a quantity (`0.1`).
- `stop:` and `take:` are distances from the fill price; `stop_price:` and `take_price:` are prices.
  `trail:` sets a trailing stop distance, and `limit:` a limit price. `take:` and `trail:` also
  accept a multiple of the stop, `3R`, or a risk input such as
  `input reward = 3R from 1R to 10R step 0.5R "Target"` ([ADR 0020](adr/0020-risk-inputs.md)).
- `enter` against the open position closes it first. Adding to a position needs `pyramiding: n` in
  the header, the most entries a position can have.
- `exit(long)`, `exit(short)`, `exit(all)`, and `exit(long, size: 50%)` for part. `cancel()` removes
  waiting orders.
- `position` has `side`, `size`, `entry` and `pnl`.

[BUILTINS.md](BUILTINS.md) §14 has the details.

`atr(14)` sits in a `let` above the `when`, because a stateful call can't run inside one (§9).

`enter`, `exit`, `cancel`, `position` and `equity` are for strategies only (BUILTINS.md §14 and
§15). A Pine script that calls `strategy.entry` therefore needs a `strategy` header here, not
`indicator`. A library can't use them either, because indicators call its functions too. The
messages, which are the same for the other names:

| Script | Message |
|---|---|
| `enter(long, size: 25%)` in an indicator | `enter` is for strategies only; start the script with `strategy "…"` in place of `indicator "…"` |
| `cancel()` in a library's function | `cancel` is for strategies only, so a library can't call it; return a value from the function, and call `cancel` in a `when` in the strategy |
| `position.size` in a library's function | `position` is for strategies only, so a library can't read it; give the function a parameter, and pass the value in from the strategy |

A strategy runs against the backtest broker or a paper account by default. Live trading needs the
user to opt in, and each live order goes through the host's confirmation
and maximum order value.

## 12. In the engine

A compiled script becomes one node:

| Script | Engine |
|---|---|
| `indicator`, `strategy` | A `compute` node, or a `strategy` node (engine #19) |
| `input`, `group` | The node's settings schema (engine #96) |
| `plot`, `hline`, `fill`, `marker`, `paint_*` | Output ports, drawn by a `series` plugin |
| `bars(tf)`, `intrabars(tf)` | An edge from a resample node, or from the source itself when `tf` is lower than the chart's |
| `bars(tf, symbol: s)` | An edge from a source node for that market |
| `show` | An output port holding a table, drawn by `panel.readout` |
| `paint_candles`, `paint_background` | A layer in the chart's layer list |
| `alert` | A message to a `sink` |
| `label`, `segment`, `box` | A drawing the user can edit afterwards |
| Colours | Theme tokens (engine #100) |
| `use` | Compiled in; no extra node |

The engine sends a node changes. `update_last` is a tick: the script reruns the open bar. `append` adds
a bar: the script first runs the final pass on the bar that just closed, then runs on the new one.

**Compiling.** Source → parse → type check → bytecode for a register machine. The compiler expands
every function call in place and lays out the script's memory before the first bar
([ADR 0014](adr/0014-the-vm.md)). The bytecode runs in a VM inside the `script.chartscript` WASM
plugin, which gives scripts the plugin sandbox. This repo builds the plugin
([ADR 0011](adr/0011-crates-and-the-plugin.md)). The VM counts its own fuel, so a script stops at
the same place on every machine. The same compiler feeds the language server (LSP) and the app's
editor for completion, hover and errors, from the same syntax tree
([ADR 0015](adr/0015-hand-written-parser.md)). After a syntax error the parser reads on, so one
pass reports errors in several statements (GRAMMAR.md §7).

Errors look like this:

```
Line 5, column 10: `ema` needs `length`; it takes `(src, length)`
Line 9, column 5: `alert` can only be used inside `when`; put it in a `when` block, with the condition it should run on
Line 12, column 9: `atr` has to run on every bar, so it can't be called inside `when`, which doesn't run on every bar; put it in a `let` above the `when`
Line 14, column 5: this `(` is never closed; add `)` after `"RSI"`
```

**Warnings** point at code that's legal but likely a mistake or hard to read. A script with
warnings still compiles. They come in a list of their own, apart from the errors (GRAMMAR.md §7):

| Script | Warning |
|---|---|
| `plot(line, "Line", kind: line)`, for `let line = hl2` | `line` means two things in this call: here it's the `line` this script declares, and elsewhere the built-in plot kind (BUILTINS.md §3); rename the script's `line` |

That warning is for one call that uses a word both for a name the script declares and for a built-in
constant of the type a place expects ([ADR 0004](adr/0004-constants-by-expected-type.md)). It points
at the first use of the script's name, once for each such word. The calls inside a call's arguments
are part of it, and so is what it calls, so `plot(sma(line, 3), "Line", kind: line)` gets the warning
too.

Later warnings are for a script that keeps 5,000 bars because an index has no bound (§9,
[#128](https://github.com/TJKDev1/chartscript/issues/128)), for a market without volume (BUILTINS.md
§2, [#129](https://github.com/TJKDev1/chartscript/issues/129)), and for values on two clocks
(BUILTINS.md §11, [#130](https://github.com/TJKDev1/chartscript/issues/130)).

## 13. Answered questions

1. **Arrays and maps.** Lists with a fixed capacity, and no maps (§5). Without some kind of list, many
   popular Pine scripts (zigzags, order blocks, lists of pivots) can't be converted. A required capacity
   keeps the memory and rollback cost bounded.
2. **Lower timeframes.** `intrabars(tf)`, a function of its own that returns a list per chart bar,
   plus built-ins for the common uses (§10).
3. **Other symbols.** Allowed through `symbol` inputs only, at most 8 per script (§10).
4. **Tables.** The script fills cells with `show`, and a plugin draws the table where the user puts it
   (§8).
5. **Two scripts colouring the candles.** Layers in an order the user sets, with `na` letting lower
   layers through (§8).
6. **The name.** It stays ChartScript.
