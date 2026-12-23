# 0019: Built-ins on a `bars(tf)` field step on its bars

- Status: accepted, amended by [ADR 0014](0014-the-vm.md) (how the passes on a `bars` clock roll
  back on a tick and pay for fuel) and [ADR 0023](0023-what-an-operation-costs.md) (what a call
  costs, so `sma(htf.close, 20)` below costs `k × 23`)
- Date: 2026-12-14
- Issue: #79

## Context

History on a `bars(tf)` field counts `tf` bars (BUILTINS.md §11), so `htf.close[i]` in a loop is a
window of `tf` bars. The spec doesn't say what a window or running built-in does with such a field:
whether `sma(bars(1d).close, 20)` averages the last 20 daily closes, or the last 20 chart bars of a
value that repeats all day. Pine users expect the first, from
`request.security(…, "D", ta.sma(close, 20))`.

The higher-timeframe average in the second corpus batch (`docs/corpus/higher-timeframe-average.md`)
avoids the question. It writes the SMA as a loop over `htf.close[i]`, and the EMA by hand in a
`state` that updates only when `htf.time` changes. It needs that `state` because `htf.time[1]` is
the daily bar before, so history can't show whether a new one arrived since the last chart bar.

Two related questions are open: how a script asks whether a new `tf` bar arrived on this chart bar,
and what happens when a `tf` input is set below the chart's timeframe. §11 says it must be the
chart's or higher, but the user picks it when the script runs.

## Options

1. **Chart bars.** Window built-ins always step once per chart bar, and the compiler warns when one
   gets a `bars` field. One rule, but `htf.close[1]` and `sma(htf.close, 2)` then count different
   bars, and the warning has no fix to offer short of the hand-written loop.
2. **The field's own clock.** A built-in whose source is a `bars` field, or arithmetic on fields of
   one `bars(…)` call, steps once per `tf` bar. Windows count `tf` bars and running values update
   when a new `tf` bar arrives. This extends the rule history already follows, with no new syntax.
   Built-ins that read the chart bar themselves, such as `atr`, can't be moved to another
   timeframe this way.
3. **A block that runs on another timeframe,** such as `on 1d { … }`, where `close` and `atr(14)`
   mean the daily ones. The most general, and a new construct with its own scope rules, and a
   second way to read data that `bars(tf)` already reads.

## Decision

Option 2. Every series value has a **clock**: the chart's bars, or the bars of one `bars(…)` call.
History on a value counts the bars of its clock, and a stateful call steps on the clock of what it
reads. BUILTINS.md §11 has the full rule for which clock a value is on. Its parts, and why:

- **A field of `bars(…)` is on that call's clock, and so is what's computed only from it and
  constants.** That extends the rule history already follows: `bars(1d).close[1]` was already the
  daily close before, and now `let mid = (htf.high + htf.low) / 2` gives `mid[1]` as the daily
  middle before. Constants are literals and inputs, except an input whose default is a series such
  as `close`: the user picks a chart column for it, so it's on the chart's clock.
- **Two calls share a clock when their arguments are written the same:** the same input name or
  equal literals, for `tf`, `symbol:` and `forming:`. The checker decides clocks without the inputs'
  values, so the language server and the compiler agree, and changing an input never moves a value
  to another clock.
- **A `let` assigned again stays on clock C** only when every value assigned to it, and every `if`
  condition and loop bound around those assignments, is on C or constant. Otherwise which assignment
  ran can change from one chart bar to the next, so it's on the chart's clock.
- **A function call is on a `bars` clock** when at least one argument is on that clock, the rest
  are constants, and its body reads no bar field of the chart. A call is compiled for its arguments
  (ADR 0006), so its whole body runs on that clock, and its `state` carries from one `tf` bar to the
  next on that clock.
- **A `state` at the top level is on the chart's clock.** The script assigns it on chart bars. A
  `state` that should step once per `tf` bar goes in a function called with the field.
- **Mixing clocks gives the chart's clock.** `sma(close - htf.close, 20)` averages over 20 chart
  bars, because the value changes on every chart bar. The issue's version of this option made
  mixing an error, but then a script couldn't average its distance from the daily close.
- **Built-ins that read the chart bar stay on the chart's clock**, whatever their arguments: `tr`,
  `atr`, `adx`, `stoch`, `mfi`, `keltner`, `donchian`, `supertrend`, `ichimoku`, `heikin_ashi`,
  `vwma` and `vwap`. Of these, only `keltner`, `vwma` and `vwap` take a source, so only they can be
  given a value on a `bars` clock, and the compiler warns when one is:

  ```
  Line 8, column 12: `vwma` reads this chart's volume, so it steps on chart bars and `htf.close` repeats on each of them
  ```

- **History reaches back in bars of its clock.** When the compiler can't bound a read and falls
  back to keeping 5,000 bars (ADR 0006), a value on a `bars` clock keeps 5,000 `tf` bars, because
  its history is written once per `tf` bar.

Two warnings cover the mistakes the clocks make easy:

- **History on two clocks in one expression.** With `ma` on the daily clock,
  `close > ma and close[1] <= ma[1]` compares the chart bar before with the daily bar before, which
  isn't a cross on either. The compiler warns when one expression reads history on values of two
  clocks, and suggests the call that steps on chart bars:

  ```
  Line 14, column 31: `close[1]` is the chart bar before but `ma[1]` the daily bar before; to compare chart bars, write `crossover(close, ma)`
  ```

- **A `bool` on a `bars` clock holds for the whole `tf` bar.** `crossover(htf.close, ma)` is `true`
  on every chart bar until the next `tf` bar arrives, so a `marker` would repeat on each of them,
  as would `when … on every bar`. A plain `when` fires once, on the change. BUILTINS.md §11
  suggests `and new_bar(tf)` to keep only the chart bar where the `tf` bar arrived.

### How it runs

The code on each `bars` clock compiles into a segment of its own, ahead of the chart's code
([ADR 0014, "Clocks"](0014-the-vm.md#clocks)). On each chart bar, before the chart's code runs, each
clock's segment runs once for every `tf` bar that arrived since the last closed chart bar, oldest
first. Clocks run in the order of their first `bars` call in the source. On the first chart bar a
segment runs once, for the `tf` bar `bars` gives then, and on a chart bar where no `tf` bar arrived
it doesn't run, so its values hold. When several `tf` bars arrive at once, as with another market
that trades while this one is closed, the values then match what history on the field shows.

Each clock has a block of its own: its carried state, its kernels, a count of the `tf` bars it has
run on, and the values the chart's code reads from it. A pass over a complete `tf` bar is a final
pass of the clock: its kernels `push`, the block keeps what the pass left, and the count goes up by
one. A field of `bars(…)` is read from the rows of that call's own input, as `close` is from the
chart's, so `htf.close[2]` needs nothing kept. Any other value on the clock that's read with
history gets a ring of its own, which the pass writes and which is indexed by the clock's count, as
the chart's rings are by the bar number.

**Fuel.** The passes' fuel counts towards the chart bar's run. A run with `k` arrived `tf` bars pays
`k` times the segment's cost, and a built-in in the segment pays its price on every pass, so `k`
daily bars make `sma(htf.close, 20)` cost `k × 21`.

**On the open chart bar** the passes run on every tick, and a tick mustn't keep what they did. When
a tick has a complete `tf` bar to pass over, the clock works on a second copy of its block, kernels
included, and logs each ring entry its passes overwrite. The next run throws the copy away and puts
the logged entries back, as it copies back the carried state (LANGUAGE.md §3). For the chart's own
market that's rare, because a `tf` bar mostly arrives with the close of a chart bar. It happens when
`tf` isn't a whole multiple of the chart's timeframe, and with another market whose bars arrive
while this one is closed. In the chart bar's final pass the clock keeps what its passes did, and
that carries over to the next chart bar. Each clock's block counts twice towards the 32 MiB a
script's storage may use, once for the second copy. The log holds each ring position at most once
per run, so it's never larger than the clock's rings, and they count twice as well (ADR 0014, #95).

**`forming: true`.** The forming `tf` bar plays the part of the open bar. After the passes over
complete `tf` bars, the segment runs once more on the forming `tf` bar, as a tick of the clock: it
starts from a copy of the block as the passes over complete `tf` bars left it, calls `peek` instead
of `push`, and writes no ring, so `[1]` is still the last complete `tf` bar. The chart's code reads
the values this pass gives, and the next run throws away what else it did. This pass pays the
segment's cost once more. When the next `tf` bar starts, the segment runs a final pass on the one
that just completed, with its final values.

**A new `tf` bar.** `new_bar(tf, symbol: s, forming: false)` is `true` on a chart bar where
`bars(…)` with the same arguments gives a different `tf` bar than on the chart bar before, and on
the first chart bar where it gives one at all. It's on the chart's clock and isn't a stateful call,
because the engine supplies it along with the `bars` edge. Its `tf` and `symbol:` follow the rules
for `bars`, and its symbol counts towards the limit of 8.

**A timeframe below the chart's.** The chart's timeframe isn't known when the script compiles, and
the user can change the chart or an input later. When `bars(tf)` or `new_bar(tf)` gets a `tf` below
the chart's, or `intrabars`, `intrabar_delta` or `intrabar_high_time` gets one at the chart's or
above, the script doesn't run. The node shows an error, naming the input when `tf` comes from one,
and draws nothing until the input or the chart changes:

```
Line 5, column 11: `bars` needs the chart's timeframe or higher; `Timeframe` is 15m and the chart is 1h, so set it to 1h or more
```

Clamping `tf` to the chart's timeframe was rejected. It would draw plausible values from a
timeframe the user didn't pick.

## Consequences

- `sma(bars(1d).close, 20)` means what a Pine user expects, and the higher-timeframe average uses
  `sma` and `ema` directly.
- The checker infers a clock for each value, and the compiler splits the program into one pass per
  clock. A stateful call on a `bars` clock only does work on the chart bars where a new `tf` bar
  arrived. [ADR 0014, "Clocks"](0014-the-vm.md#clocks) says how the passes run, keep history,
  roll back on a tick and pay for fuel.
- Daily `atr`, `stoch` and the others that read the chart bar still have to be written from the
  fields, such as `rma` of a true range built from `htf.high`, `htf.low` and `htf.close[1]`. Giving
  them a `bars` record to read is #86.
- The runtime check for a timeframe below the chart's belongs to the engine node (#36), which can
  also leave out the lower choices in the settings window once it knows the chart's timeframe.
