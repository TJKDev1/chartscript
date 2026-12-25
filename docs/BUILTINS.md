# ChartScript: built-ins

Status: **draft**. The language is in [LANGUAGE.md](LANGUAGE.md) and its syntax in
[GRAMMAR.md](GRAMMAR.md).

## 1. How to read this

```
sma(src, length) → number
plot(value, title, color: accent, width: 1)
enter(side, size:, stop: na)
```

- A parameter written `name: value` has that default and may be left out. One written `name:` with
  nothing after it is required. Both are passed by name, as in `bbands(close, length: 20)`, and a
  value passed in order for one is an error that names it. The exception is a built-in's one
  optional parameter when it comes last and none is written `name:`: it may also take the next
  value in order, as in `round(x, 2)`, `change(src, 3)` or `exit(long, 50%)`. The rest are
  required and passed by position, in order, without their names.
- `src` is any number series: `close`, `hl2`, `rsi(close, 14)`.
- Unless a row says otherwise, an `na` argument gives `na`.

A parameter's name says what it takes. A row with a call names that function's parameters, which
take what the row says instead of what the name takes elsewhere:

| Parameters | Take |
|---|---|
| `src` `x` `y` `a` `b` `low` `high` `length` `digits` `fast` `slow` `signal` `k` `d` `mult` `atr_length` `smoothing` `factor` `conversion` `base` `span_b` `shift` `left` `right` `occurrence` `offset` `capacity` `i` `width` `at` `price` `from_bar` `from` `to_bar` `to` `top` `bottom` `stop_price` `take_price` `limit` | `number` |
| `cond` `forming` | `bool` |
| `title` `text` `message` `row` `column` `key` | `text` |
| `color` `mix(a, b)` | `color` |
| `opacity` `share` | `fraction` |
| `tf` `anchor` | `timeframe` |
| `symbol` | `symbol` |
| `side` | `side` |
| `kind` | `kind` |
| `dash` | `dash` |
| `shape` | `shape` |
| `place` | `place` |
| `size` `stop` `plot(value)` | `number` or `fraction` |
| `take` `trail` | `number`, `fraction` or `risk` |
| `show(value)` | `number`, `text` or `bool` |
| `value_when(src)` | any type that has a history |
| `exit(side)` | `long`, `short` or `all`, written as itself |
| `item` | the type of the list's items |

The indicators of §6 to §10 and `heikin_ashi` are computed by the engine's
`achart-indicator-maths` crate, which AChart's indicator plugins such as `ind.rsi` use too. Built
against the same version of it, both give the same values bit for bit
([ADR 0012](adr/0012-indicator-maths-in-the-engine.md)). This page specifies what that crate
computes. Where TradingView has the same indicator, ChartScript gives TradingView's values, because
traders compare the two. Where TradingView's behaviour is unclear or awkward, such as `na` in the
middle of a series, the rule below is ChartScript's own.

This page describes the newest language version. A built-in added after version 1 says which version
added it, and one that a later version removed stays listed and says which version removed it
([ADR 0016](adr/0016-language-version-line.md)).

## 2. Rules for every built-in

**Stateful calls.** `heikin_ashi` and every built-in in §6 to §10 except `tr()` keep values from bar
to bar, so the placement rules for stateful calls apply (LANGUAGE.md §9). The others don't. `tr()`
reads `close[1]` from the bar's own history and keeps nothing of its own, so it is plain
([ADR 0012](adr/0012-indicator-maths-in-the-engine.md)).

**Constants.** Some arguments must be constants, because the script sets up its windows, its
settings and its data before the first bar. A constant is a literal, an input whose default isn't
a series, a `let` that holds a constant and that no statement assigns, or `+`, `-`, `*`, `/`,
`mod`, a leading `-` and brackets on them. So a Pine port's `let length = 14` then
`ema(close, length)` needs no input. A call such as `floor(n / 2)` isn't a constant yet. Inside a
function, a parameter is a constant when every call passes one
([ADR 0006](adr/0006-state-and-loops-in-functions.md)). The bounds of a loop that keeps state take
the same constants (LANGUAGE.md §9).

| Parameter | Takes |
|---|---|
| `length` `fast` `slow` `signal` `k` `d` `smoothing` `atr_length` `conversion` `base` `span_b` `shift` `left` `right` `capacity` | A whole number from 1 to 10,000 |
| `occurrence` and `linreg`'s `offset` | A whole number from 0 to 10,000 |
| `length` of `hma` and `linreg` | A whole number from 2 to 10,000 |
| `offset` of `plot`, `marker` and `label` | A whole number |
| `hline`'s `price` and `supertrend`'s `factor` | A constant, not `na` |
| `mult` of `bbands` and `keltner` | A constant, not `na` |
| `mix`'s `share` and `fade`'s `opacity` | A constant from 0% to 100% |
| `opacity` of `fill`, `paint_background` and `box` | Any fraction; a constant one is from 0% to 100% (§13) |
| `title` | A text written out, without a `{…}`, that no other output has (§13) |
| `tf` and `symbol` | A literal or an input, nothing worked out from it (§11) |
| `i` of `at`, `set` and `remove` | Any number; a constant one is a whole number, 0 or more (§12) |

The first three rows are the **lengths**: each counts bars, or a list's items for `capacity`.
`hma`'s starts at 2 because `hma` takes a `wma` over half of it
([ADR 0012](adr/0012-indicator-maths-in-the-engine.md)), and `linreg`'s because one value has no line
through it:

```
Line 3, column 19: `sma` needs `length` from 1 to 10,000; this one is 0
Line 3, column 19: `sma` needs a whole number for `length`; this one is 2.5
```

An input passed as a length gets that range in the settings window. An input passed as several
gets the range they all accept: one passed to `sma` and `hma` goes from 2 to 10,000. An input with
its own `from … to` keeps that range, as long as it fits inside the length's. Its default has to be
inside the length's range as well. Its default, its `from`, its `to` and its `step` must be whole
numbers too, and so must those of an input passed as an offset, an index `x[n]` or a list's
place. An index or a place starts at 0, so such an input can't start below it. An input passed
through a `let` that holds it, as in `let l = length`, counts as passed itself. Each of these is
an error at the input:

```
Line 1, column 7: `length` goes to 20,000, but `sma` on line 3 takes at most 10,000; write `to 10_000`
Line 1, column 7: `length` starts at 1, but `hma` on line 4 needs at least 2; write `from 2`
Line 1, column 7: `length` defaults to 0, but `sma` on line 3 needs at least 1; write `= 1`
Line 1, column 7: `length` is a length for `sma` on line 3, so its default must be a whole number; this one is 14.5
Line 1, column 7: `length` is a length for `sma` on line 3, so its `step` must be a whole number; this one is 0.5
```

Arithmetic on inputs, such as `length * 2` or `length / 2`, is checked when the settings change,
before the script reserves anything, and when the script compiles, with the inputs' defaults.
Settings that make it too small, too large or not a whole number are refused:

```
Line 3, column 19: `sma` needs `length` from 1 to 10,000; these settings make it 20,000
Line 3, column 19: `sma` needs a whole number for `length`; these settings make it 7.5
```

So is a setting that doesn't suit its input, such as one an app saved before the script changed:

```
Line 1, column 7: the setting for `length` is 300, and it goes from 2 to 200
Line 1, column 7: the setting for `length` is 7, which isn't one of its choices
Line 1, column 7: the setting for `length` is a bool, and it takes a number
Line 1, column 7: the setting for `share` is 3%, and it goes from 0.5% to 2%
Line 1, column 7: the setting for `length` is `na`, and an input always has a value
```

In a function, a length can depend on what a call passes. The compiler checks it in each call's copy
of the function, and the error names the calls that led there, the innermost first:

```
Line 3, column 22 (in f, called on line 4): `ema` needs `length` from 1 to 10,000; this one is 12,000
```

`mix`'s `share` goes from 0% to 100%, and so does an `opacity`. An input passed as one must stay in
that range too: its default, its `from` and its `to` are checked, and the error is at the input:

```
Line 3, column 23: `mix` needs `share` from 0% to 100%; this one is 150%
Line 1, column 7: `share` defaults to 150%, but `mix` on line 3 takes at most 100%; write `= 100%`
```

A constant is checked as it comes out after rounding ([ADR 0013](adr/0013-bit-identical-numbers.md)).
`0.1 * 3 * 10` is just past 3, so it's no length, and `100% - 90% - 10%` is just below 0%, so it's no
share. The message says so and leaves out the digits:

```
Line 3, column 19: `sma` needs a whole number for `length`; this one isn't a whole number after rounding
Line 3, column 23: `mix` needs `share` from 0% to 100%; this one falls just outside after rounding
```

**`na` handling** comes in three kinds, named in the tables below:

- **Plain:** an `na` argument gives `na`, or `false` where the result is a `bool`.
- **Window:** looks at the last `length` values. `na` until `length` values exist, and while any value
  in the window is `na`.
- **Running:** each value builds on the one before. It starts at the first value that isn't `na`. A
  later `na` gives `na` on that bar and leaves the running value as it was, so the next bar carries on
  from it.

A running value depends on where the data starts, so it matches TradingView only once both have run
over enough history to settle.

**Determinism.** Every result is the same on every machine. `sqrt`, `log`, `exp` and `pow` are
correctly rounded: each gives the number nearest the exact result. A result too large for a number
is `na`, and so is a maths function with an `na` argument: `pow(na, 0)` and `pow(1, na)` are `na`
([ADR 0013](adr/0013-bit-identical-numbers.md)).

**Fuel.** A call costs 1 unit of the run's fuel, and 1 for each argument written (LANGUAGE.md §8). A
Window built-in, and `rising`, `falling`, `pivot_high` and `pivot_low`, cost the sum of their
arguments that count bars on top: `length`, `left`, `right`, `k`, `d`, `conversion`, `base` and
`span_b`, defaults included. `sma(close, 50)` costs 53, and `donchian()` 21. `intrabar_delta` and
`intrabar_high_time` cost the number of inner bars on top, and `pow` 2: `pow(x, 2)` costs 5. These
prices are an upper bound fixed with the language version, not a measure of the work. On a `bars`
clock a call pays its price once for each `tf` bar it steps on ([ADR 0014](adr/0014-the-vm.md)).

**Markets without volume.** `vwap`, `vwma` and `mfi` need volume. On a market whose source has none,
the compiler warns, and they give `na`.

## 3. Constants

These names are built in. A script may still use one for its own value, as long as that value isn't
of the constant's type: `let line = hl2` is fine, `let up = #00ff00` is an error. Where a place
expects one of these types, such as `kind:` or the other side of `side == long`, the constant wins
([ADR 0004](adr/0004-constants-by-expected-type.md)). A call that uses one word both ways, as
`plot(line, "Line", kind: line)` does after `let line = hl2`, gets a warning (LANGUAGE.md §12).
`all` stays reserved.

| Names | Type |
|---|---|
| `up` `down` `accent` `muted` `warning` `paper` | `color`: theme roles. `live` is reserved for the host |
| `solid` `dashed` `dotted` | `dash`: how a line is drawn |
| `line` `histogram` `area` `dots` `steps` | `kind`: how a plot is drawn |
| `circle` `square` `diamond` `plus` `triangle_up` `triangle_down` `arrow_up` `arrow_down` | `shape`: how a marker is drawn |
| `above` `below` | `place`: where a marker sits |
| `long` `short` `flat` | `side` |
| `all` | Only in `exit(all)` |

## 4. The bar

| Name | Type | Value |
|---|---|---|
| `open` `high` `low` `close` | number | Prices of the chart bar |
| `volume` | number | Volume of the chart bar, `na` when the source has none |
| `hl2` `hlc3` `ohlc4` | number | `(high + low) / 2`, `(high + low + close) / 3`, `(open + high + low + close) / 4` |
| `time` | number | When the bar opened, in milliseconds since 1970 UTC |
| `bar_index` | number | 0 on the first bar, counting up |
| `is_closed` | bool | `true` in a bar's final pass, `false` on the ticks before it |
| `heikin_ashi()` | record | Heikin Ashi candle: `open`, `high`, `low`, `close`. `close` is `ohlc4`; `open` is the middle of the previous Heikin Ashi open and close, and on the first bar `(open + close) / 2`; `high` and `low` are the extremes of the bar's `high` or `low` and the Heikin Ashi open and close. Stateful |

## 5. Maths

All plain.

| Signature | Returns |
|---|---|
| `abs(x)` | number |
| `min(a, b, …)` `max(a, b, …)` | Number: the smallest or largest of two or more, `na` if any is `na` |
| `round(x, digits: 0)` | Number: the decimal with `digits` places nearest `x`, half away from zero: `round(2.5)` is 3 |
| `floor(x)` `ceil(x)` | number |
| `sqrt(x)` | Number, `na` below 0 |
| `pow(x, y)` | Number: `x` to the power `y`. 1 for any `x` when `y` is 0. `na` for an `x` below 0 with a `y` that isn't whole, and for 0 with a `y` below 0 |
| `log(x)` | Number: the natural logarithm, `na` at 0 or below |
| `exp(x)` | Number: e to the power `x` |
| `clamp(x, low, high)` | Number: `x` kept between `low` and `high` |

`round` works from the exact value of `x`, so `round(1.005, 2)` is 1: the number written `1.005` is
slightly below it. A `digits` that isn't a whole number from 0 to 20 gives `na`.

**Colours**, also plain:

| Signature | Returns |
|---|---|
| `fade(color, opacity)` | Colour: `color` at that opacity, a constant fraction from 0% to 100%: `fade(up, 40%)`. A theme role stays a role, so a restyled theme carries through |
| `mix(a, b, share)` | Colour: `share` of the way from colour `a` to `b`, mixed in OKLCH: `mix(down, up, 50%)`. `share` is a constant fraction from 0% to 100%, so each pair of colours gives one settings entry |

`fade` replaces the opacity a colour has, so `fade(fade(up, 50%), 40%)` is `fade(up, 40%)`, and
`fade(up, 100%)` is `up`. A colour can fade its own history, and the script then has two colours:

```chartscript
let tint = up
tint = if flip then up else fade(tint[1], 40%)
```

A `mix` has no opacity of its own until a `fade` gives it one, so `fade(mix(up, down, 50%), 100%)` is
another colour than the `mix` ([ADR 0027](adr/0027-which-colours-a-script-can-make.md) says when two
colours are the same).

A name has every colour that's assigned to it, wherever it's read, and `x[1]` has the colours of `x`. So
the result of a `mix` can't go back into a name it reads, directly or through other names, whether on the
same bar, in a loop or through history. That's an error at the `mix`:

```
Line 6, column 9: this `mix` can take a colour it made itself, because its result goes back into a name or a list it reads; keep the result in a name of its own, as in `let mixed = mix(…)`, and don't assign that back or put it in that list
```

A script can make at most 256 colours, those it writes included. `fade` makes one for each colour it's
given, and `mix` one for each pair, so a `mix` of two names with 16 colours each makes 256 by itself.

## 6. Averages

Each gives a number.

| Signature | Kind | Definition |
|---|---|---|
| `sma(src, length)` | Window | Mean of the last `length` values |
| `ema(src, length)` | Running | Starts at the first value, then `a × src + (1 − a) × previous`, with `a = 2 / (length + 1)` |
| `rma(src, length)` | Running | Wilder's average. Its first value is the `sma` of the first `length` values, then `a = 1 / length` |
| `wma(src, length)` | Window | Weighted mean: the newest value has weight `length`, the oldest weight 1 |
| `vwma(src, length)` | Window | `sum(src × volume, length) / sum(volume, length)` |
| `hma(src, length)` | Window | Hull: `wma(2 × wma(src, length / 2) − wma(src, length), sqrt(length))`, each length rounded down |
| `vwap(src: hlc3, anchor: 1d)` | Running | Volume-weighted mean of `src` since the current `anchor` period began |

`vwap` starts again at the start of each `anchor` period, by the market's session calendar: a new
trading day for `1d`, a new week for `1w`. `anchor` is the chart's timeframe or higher. While the
volume so far in the period is 0, it's `na`.

## 7. Oscillators

| Signature | Kind | Returns |
|---|---|---|
| `rsi(src, length)` | Running | Number from 0 to 100 |
| `stoch(length: 14, k: 1, d: 3)` | Window | Record `k`, `d` |
| `macd(src, fast: 12, slow: 26, signal: 9)` | Running | Record `macd`, `signal`, `hist` |
| `cci(src: hlc3, length: 20)` | Window | Number |
| `mfi(length: 14)` | Window | Number from 0 to 100 |
| `roc(src, length)` | Window | Number: `100 × (src − src[length]) / src[length]` |

- **`rsi`** is Wilder's: the `rma` over `length` of each bar's gain and of each bar's loss. It's 100
  when the average loss is 0 and 0 when the average gain is 0. The first change is on the second bar,
  so the first value is on bar `length`.
- **`stoch`:** the raw value is `100 × (close − lowest(low, length)) / (highest(high, length) −
  lowest(low, length))`, `na` while that range is 0. `k` is its `sma` over `k` bars, and `d` the `sma`
  of `k` over `d`. `k: 1` is the fast stochastic, and `k: 3` the slow one.
- **`macd`:** `macd = ema(src, fast) − ema(src, slow)`, `signal = ema(macd, signal)`, and
  `hist = macd − signal`.
- **`cci`:** `(src − sma(src, length)) / (0.015 × d)`, where `d` is the mean absolute distance of the
  last `length` values from their mean. `na` while `d` is 0.
- **`mfi`:** each bar's money flow is `hlc3 × volume`. It counts as rising when `hlc3` went up from the
  bar before, falling when it went down, and neither when it didn't change. The result is
  `100 − 100 / (1 + rising / falling)` over the last `length` bars: 100 when there's no falling flow,
  and 50 when there's no flow at all. The first bar has no flow, so the first value is on bar `length`.

## 8. Trend and volatility

| Signature | Kind | Returns |
|---|---|---|
| `tr()` | Plain | Number: the true range: the largest of `high − low`, `abs(high − close[1])` and `abs(low − close[1])`. On the first bar, and after a bar without a close, `high − low` |
| `atr(length)` | Running | Number: `rma(tr(), length)` |
| `stdev(src, length)` | Window | Number: the population standard deviation, which divides by `length` |
| `bbands(src, length: 20, mult: 2)` | Window | Record `upper`, `mid`, `lower`: `mid = sma(src, length)`, and the bands `mult` standard deviations away |
| `keltner(src, length: 20, mult: 2, atr_length: 10)` | Running | Record `upper`, `mid`, `lower`: `mid = ema(src, length)`, and the bands `mult × atr(atr_length)` away, as TradingView's Keltner Channels indicator draws them by default |
| `donchian(length: 20)` | Window | Record `upper`, `mid`, `lower`: `highest(high, length)`, `lowest(low, length)` and the middle of the two |
| `adx(length: 14, smoothing: 14)` | Running | Record `adx`, `plus`, `minus` |
| `supertrend(factor: 3, atr_length: 10)` | Running | Record `line`, `side` |
| `ichimoku(conversion: 9, base: 26, span_b: 52, shift: 26)` | Window | Record `conversion`, `base`, `span_a`, `span_b`, `lagging` |

- **`adx`:** `up = high − high[1]` and `down = low[1] − low`. +DM is `up` when `up > down` and `up > 0`,
  otherwise 0, and −DM the same the other way round. `plus = 100 × rma(+DM, length) / atr(length)`, and
  `minus` likewise. `adx = 100 × rma(abs(plus − minus) / (plus + minus), smoothing)`, counting the
  fraction as 0 while `plus + minus` is 0. All three are `na` on the first bar. A bar without a high, a
  low or a close is skipped: it gives `na`, and the next bar's moves and range count from the last bar
  that has all three.
- **`bbands` and `keltner`:** `mult` is one number for every bar. For a width that changes from bar to
  bar, work out the bands yourself. The upper band of `bbands` is
  `sma(src, length) + mult * stdev(src, length)`, and that of `keltner` is
  `ema(src, length) + mult * atr(atr_length)`. The lower band has `-` in place of `+`.
- **`supertrend`:** two bands `factor × atr(atr_length)` above and below `hl2`. The lower band only
  moves up and the upper band only moves down while `close` stays inside them. `side` turns `short`
  when `close` falls below the lower band and `long` when it rises above the upper one, and `line` is
  the lower band while `long` and the upper band while `short`. `side` is `flat` and `line` is `na`
  until the ATR has a value, and then starts `short`, as TradingView's does.
- **`ichimoku`:** `conversion` and `base` are the middle of the highest high and lowest low over their
  lengths. `span_a` is the middle of those two, `span_b` the middle over `span_b` bars, and `lagging`
  is `close`. TradingView draws the spans `shift − 1` bars ahead and `lagging` `shift − 1` bars back:
  `plot(ichi.span_a, "Span A", offset: 25)`.

## 9. Windows

| Signature | Kind | Returns |
|---|---|---|
| `highest(src, length)` `lowest(src, length)` | Window | Number: the largest or smallest of the last `length` values |
| `sum(src, length)` | Window | Number: the sum of the last `length` values |
| `change(src, length: 1)` | Window | Number: `src − src[length]` |
| `linreg(src, length, offset: 0)` | Window | Number: the least-squares line through the last `length` values, read `offset` bars back from this one |
| `bars_since(cond)` | Running | Number: the bars since `cond` was last `true`, 0 on a bar where it's true. `na` until it has been true once |
| `value_when(cond, src, occurrence: 0)` | — | `src`'s type: its value on the most recent bar where `cond` was `true`, this bar included. `occurrence: 1` gives the one before. The type's empty value until there are enough. An `na` `src` is kept like any other value. `src` can be a record, to keep several values from the same bar |

## 10. Events

Each gives a bool, which is `false`, never `na`, when a value they compare is `na`.

| Signature | `true` when |
|---|---|
| `crossover(a, b)` | `a > b` now and `a <= b` on the bar before |
| `crossunder(a, b)` | `a < b` now and `a >= b` on the bar before |
| `cross(a, b)` | Either |
| `rising(src, length)` | `src` is higher than each of its previous `length` values |
| `falling(src, length)` | `src` is lower than each of its previous `length` values |
| `pivot_high(src, left: 5, right: 5)` | `src[right]` is higher than each of the `left` values before it and the `right` values after it |
| `pivot_low(src, left: 5, right: 5)` | `src[right]` is lower than each of them |

A pivot is confirmed `right` bars after it happened, so that's the bar where `pivot_high` is `true`.
An equal value on either side means no pivot. Label the pivot itself with
`label("PH", offset: -5, at: high[5])`.

## 11. Other timeframes and markets

`tf` and `symbol:` must be literals or inputs, and a script reads at most 8 symbols.

| Signature | Returns |
|---|---|
| `bars(tf, symbol: s, forming: false)` | A record `open` `high` `low` `close` `volume` `time`. `tf` is the chart's timeframe or higher |
| `new_bar(tf, symbol: s, forming: false)` | Bool: `true` on a chart bar where `bars` with the same arguments gives a different `tf` bar than on the chart bar before, and on the first chart bar where it gives one |
| `intrabars(tf)` | A list of records with the same fields, one for each `tf` bar inside this chart bar. `tf` is lower than the chart's |
| `intrabar_delta(tf)` | Number: the volume of the inner bars that closed higher than they opened, minus that of those that closed lower |
| `intrabar_high_time(tf)` | Number: the `time` of the inner bar that made the chart bar's high |
| `symbol(text)` | Symbol: a market such as `symbol("ETH/USD")`. Only allowed as an input's default |

- **`bars`** reads the chart's market without `symbol:`. It gives the newest `tf` bar that had closed
  when this chart bar closed. With `forming: true` it gives the `tf` bar still forming, built from the
  chart bars so far: on a 1-hour chart, `bars(1d, forming: true).high` is today's high up to this
  hour. Neither looks ahead.
- **History on `bars` counts `tf` bars:** `bars(1d).close[1]` is the close of the daily bar before.
  These fields don't count as stateful, because the engine supplies them as an input of their own
  (LANGUAGE.md §12). Neither does `new_bar`.
- **A timeframe below the chart's** in `bars` or `new_bar`, or at or above it in `intrabars`,
  `intrabar_delta` or `intrabar_high_time`, can't be checked until the script runs, because the user
  picks the chart and the inputs. The script then stops with an error, naming the input when `tf`
  comes from one, and draws nothing until the input or the chart changes.
- **`intrabars`** holds at most 1,440 inner bars per chart bar. On the open bar it holds the ones closed
  so far.

### Clocks

Built-ins step on `tf` bars too ([ADR 0019](adr/0019-built-ins-on-another-timeframe.md)). Every
series value has a **clock**: the chart's bars, or the bars of one `bars(…)` call. History on a
value counts the bars of its clock, and a stateful call steps once per bar of the clock it's on.
So `sma(bars(1d).close, 20)` is the mean of the last 20 daily closes, and an `ema` of the same
field updates when a new daily bar arrives and holds its value on the chart bars in between.

A value is on the clock of a `bars(…)` call when it's one of these:

- A field of that call. Two `bars` calls share a clock when their `tf`, `symbol:` and `forming:` are
  written the same: the same input name or equal literals.
- Arithmetic, a comparison, `??`, an `if` expression, a plain built-in or a `record(…)` whose parts
  are on that clock, apart from constants.
- A call of a function or a stateful built-in, other than those below that read the chart bar,
  when at least one argument is on that clock, the rest are constants, and the body reads no bar
  field of the chart. The function's whole body then
  runs on that clock, and its `state` carries from one `tf` bar to the next.
- A `let` whose every assigned value is on that clock or constant, as are the conditions of the
  `if` blocks and the bounds of the loops around each assignment.

A constant here is a literal, an input, or arithmetic on them. An input whose default is a series,
such as `close`, isn't one: it's a chart column, on the chart's clock.

Everything else is on the chart's clock. That includes a bar field such as `close`, a `state` at
the top level, and a value that mixes two clocks: `sma(close - htf.close, 20)` averages over 20
chart bars. It also includes these built-ins, which read the chart bar themselves: `tr`, `atr`,
`adx`, `stoch`, `mfi`, `keltner`, `donchian`, `supertrend`, `ichimoku`, `heikin_ashi`, `vwma` and
`vwap`. Of these, `keltner`, `vwma` and `vwap` take a source, and give a warning when it's on a
`bars` clock.

The code on a `bars` clock runs once for every `tf` bar that arrived since the last closed chart
bar, oldest first, before the rest of the chart bar's run. Its fuel counts towards that run: with
`k` arrived `tf` bars it costs `k` times what one pass costs. With `forming: true`, it runs once
more on each chart bar for the forming `tf` bar, starting again from what the last complete one
left, as a tick starts again from the last closed bar, and pays for that pass too. When the
compiler can't bound a history read and keeps 5,000 bars (LANGUAGE.md §9), a value on a `bars`
clock keeps 5,000 of its `tf` bars.

Two things to watch for, both with a warning:

- **History on two clocks in one expression.** With `ma` on the daily clock,
  `close > ma and close[1] <= ma[1]` compares the chart bar before with the daily bar before. Write
  `crossover(close, ma)`, which steps on chart bars, to find a cross on the chart.
- **A `bool` on a `bars` clock holds for the whole `tf` bar.** `crossover(htf.close, ma)` stays
  `true` on every chart bar until the next `tf` bar arrives, so a `marker` of it repeats on each of
  them. Add `and new_bar(…)`, with the same arguments as the `bars` call, to keep only the chart bar
  where the `tf` bar arrived.

## 12. Lists

A list keeps its items between bars only when it's declared with `state`.

| Signature | Does |
|---|---|
| `list(capacity:)` | A new list, empty, with room for `capacity` items, at most 10,000 |
| `xs.push(item)` | Adds `item` as the newest. When the list is full, the oldest drops out |
| `xs.at(i)` | The item `i` places back from the newest, starting at 0 |
| `xs.set(i, item)` | Replaces the item `i` places back with `item` |
| `xs.remove(i)` | Removes the item `i` places back. The older items move up one place |
| `xs.size()` | Number: how many items it holds |
| `xs.clear()` | Removes every item |

A computed place is rounded down, so `xs.at(xs.size() / 2)` is the middle item. One that is `na`,
below 0 or past the oldest item gives the type's empty value in `at` and does nothing in `set` and
`remove`. A constant place that is negative or not a whole number is a compile error. The empty
value is `na` for numbers, and each field's empty value for a record (LANGUAGE.md §5). So an item is a
value of a type with history, or a record of them: a `push` or a `set` of a dash is an error.
`for item in xs` visits the items newest first, and so does `intrabars`.

`push`, `set`, `remove` and `clear` give no value, so each is a statement of its own. They only
change a list declared with `let` or `state`, and not inside a `for` over that same list. A list
can't be assigned after its declaration. `let copy = xs` copies the items into a new list with the
same capacity. On top of its call (§2), an operation on a list adds 1 for every 8 values it copies,
rounded down. `push`, `at`, `set` and each pass of a `for` copy one item, which is one value, or one
for each field of a record. `let copy = xs` copies every item, and so does `state copy = xs`, which pays
for it on every run. `remove(i)` moves every item older than place `i`. On a list of 1,000
three-field records, `at(0)` costs 2, `remove(0)` 376 and
`let copy = xs` 376. `xs.at(0).price` copies one field. The first `push`, `set`, `remove` or `clear`
that a run makes on a `state` list adds 1 for every 8 values the list held when the last bar closed.
A `for` written directly over a call of a function the script or a library declares, or over an `if`
expression, copies the list first. That copy counts towards the 32 MiB a script may use (GRAMMAR.md §5),
as one of `let copy = xs` does. One over a name, a parameter included, or over `intrabars(…)`
doesn't ([ADR 0023](adr/0023-what-an-operation-costs.md)). To remove several items, loop over the
places from the oldest, so a removal doesn't move the items still to check
([ADR 0017](adr/0017-removing-and-replacing-list-items.md)):

```chartscript
let count = blocks.size()
for n in 0..count {
    let i = count - 1 - n
    if close < blocks.at(i).bottom {
        blocks.remove(i)
    }
}
```

## 13. Output

Outputs are only allowed at the top level of a script, outside every block, because each one is a
fixed entry in the settings window. Each gives no value.

| Signature | Draws |
|---|---|
| `plot(value, title, color: accent, width: 1, kind: line, dash: solid, offset: 0)` | A series |
| `hline(price, title, color: muted, dash: dashed)` | A horizontal line at a constant price |
| `marker(cond, title, shape: circle, place: above, at: na, color: accent, text: "", offset: 0)` | A shape on each bar where `cond` is true |
| `fill(a, b, color: accent, opacity: 10%)` | The area between two series |
| `paint_candles(color)` | This script's candle colour layer |
| `paint_background(color, opacity: 8%)` | This script's background layer |
| `show(row, column, value, color: na)` | One cell of the readout table |

- The `title` of a `plot`, `hline` or `marker` is literal text without a `{…}` and names its entry in
  the settings window. No two match, whichever of the three they're on. The `row` and `column` of
  `show` may vary.
- `fill`, `paint_candles` and `paint_background` get entries named after the script, numbered when
  there are several.
- A `plot` draws a gap where `value` or `color` is `na`. A fraction plots as its plain value: `25%`
  plots 0.25.
- `offset: 25` draws each value 25 bars to the right, and a negative offset to the left. The values
  stay on their own bar for the script and for history. An offset is a constant. One past 4,294,967,295
  bars counts as that many.
- `width:` is in logical pixels, which a screen's scale enlarges. `na` and a width below 0 count as 0, and 0
  draws nothing.
- An `hline` is one line, so the newest bar's `color:` and `dash:` hold for all of it.
- A `marker` sits above the bar's high or below its low on the chart, or at the top or bottom of a
  pane, as `place:` says. A number in `at:` puts it at that value instead. `text:` is a few
  characters shown beside the shape. Markers fire nothing; alerts go in `when`.
- `fill` takes any two number series. Its colour can change from bar to bar, and `na` leaves a gap.
- The `opacity:` of `fill` and `paint_background`, and of `box` (§14), may change from bar to bar. A
  constant one is from 0% to 100%, and a computed one is kept between them when the script runs. One
  that is `na` draws nothing. It's multiplied by the colour's own.
- A `paint_candles` colour of `na` lets the layer below show through.
- `show` takes text for `row` and `column`, and a number, text or bool for `value`.

## 14. Effects

Only allowed inside `when`. Each gives no value. Each `alert`, `enter`, `exit` and `cancel`
statement fires at most once per bar, and a `label`, `segment` or `box` each time it runs
(LANGUAGE.md §8).

| Signature | Does |
|---|---|
| `alert(message)` | Sends an alert through the user's alert settings |
| `label(text, offset: 0, at: close, color: accent)` | Puts a label on the chart. A pane script must pass `at:` |
| `segment(from_bar, from, to_bar, to, color: accent, dash: solid, width: 1, key: "")` | Draws a line from value `from` on bar `from_bar` to `to` on `to_bar` |
| `box(from_bar, top, to_bar, bottom, color: accent, opacity: 15%, key: "")` | Draws a filled box |
| `enter(side, size:, stop: na, take: na, stop_price: na, take_price: na, trail: na, limit: na)` | Opens a position, or adds to one. Strategies only |
| `exit(side, size: 100%)` | Closes all or part of the `long` or `short` position, or both with `exit(all)`. Strategies only |
| `cancel()` | Removes this strategy's waiting orders. Strategies only |

**Labels, segments and boxes** are drawn over history too, unlike alerts and orders, so a script can
mark every past signal. They're redrawn when the script runs again, until the user edits one, which
turns it into an ordinary drawing ([ADR 0009](adr/0009-lines-and-boxes.md)).

- `from_bar` and `to_bar` are `bar_index` values, at most 500 bars after the current bar.
- A drawing with an `na` coordinate, or a bar more than 500 ahead, isn't drawn, and the compiler
  can't always tell, so it isn't an error.
- A drawing with a non-empty `key:` replaces this script's earlier drawing of the same kind with that
  key, from an earlier bar, an earlier tick or earlier in the same run. A zigzag draws its last leg
  with `key: "leg"` on each bar until the leg is confirmed. Then it draws the confirmed leg without
  a key, and its next `key: "leg"` drawing replaces the old one.
- A script keeps at most 500 labels, 500 segments and 500 boxes. Past that, the oldest of that kind
  goes. A replaced drawing counts as new, so the first to go are the ones the script stopped
  redrawing.
- Drawings made on the open bar roll back the way `state` does. Each run on the open bar, the final
  pass included, starts from the drawings the last closed bar left, so they follow the latest tick
  ([ADR 0018](adr/0018-drawings-fire-each-time-they-run.md)).

**`enter`:**

- `enter(flat, …)` is no order. It opens nothing and closes nothing.
- `size:` is a fraction of equity (`25%`) or a quantity (`0.1`). A fraction stays a fraction when
  multiplied or divided by a number, so `25% / 2` is 12.5% of equity. Adding a fraction and a plain
  number is an error.
- `stop:` and `take:` are distances from the fill price: a price distance such as `atr(14) * 2`, or a
  fraction of the fill price such as `2%`. `atr(14) * 50%` is a price distance, because a fraction
  times a series is a plain number. `take:` and `trail:` also accept `3R`, or a risk input
  ([ADR 0020](adr/0020-risk-inputs.md)), which needs a stop in the same call. `stop_price:` and
  `take_price:` are prices. Each side takes a distance or a price, not both.
- `limit:` makes it a limit order at that price. Without it, it's a market order.
- `enter` on the side opposite the position closes the position first. `enter` on the same side is
  ignored unless the header allows more entries with `pyramiding: n`: the most a position can have, the
  first one included, so `pyramiding: 2` lets a position grow once.

## 15. Strategy values

Only in strategies.

| Name | Type | Value |
|---|---|---|
| `position` | record | `side`, `size` (above 0 for a short too), `entry` (the average fill price) and `pnl` (open profit or loss in the account currency). With no position: `flat`, 0, `na` and 0 |
| `equity` | number | Starting capital plus closed and open profit or loss |

Both are about the strategy's own orders, whatever else the user's account holds.

## 16. Not built in yet

Candidates, mostly so more Pine scripts convert:

- Indicators: `correlation`, `percent_rank`, `obv`, `sar`, `williams_r`, `dmi`, `mom`,
  `cum`, VWAP bands.
- Statistics: `variance`, `median`, `percentile`, and the bars back to a high or low
  (`highest_bars`, `lowest_bars`).
- Maths: `sign` and trigonometry.
- Time: hour, day of week, session open and close.
- The chart: its timeframe and the market's tick size.
- `last_valid(x)`, the most recent value of `x` that wasn't `na`.
- Text: formatting beyond `{x:2}`, and joining beyond `+` and `{…}`.

Each indicator added needs a kernel in `achart-indicator-maths`.
