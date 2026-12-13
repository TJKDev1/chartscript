# 0019: Built-ins on a `bars(tf)` field step on its bars

- Status: accepted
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

- **Which clock.** A field of `bars(tf, symbol: s, forming: f)` is on that call's clock. Two calls
  with the same `tf`, `symbol:` and `forming:` share one. Arithmetic, comparisons, `??`, `if`
  expressions, plain built-ins and `record(…)` on values of one clock give a value on that clock.
  Constants (literals and inputs) fit any clock. Everything else is on the chart's clock: bar
  fields such as `close`, any `state`, and any value that mixes two clocks.
- **Names.** A `let` assigned only at its declaration has the clock of that value. A `let`
  assigned again later is on the chart's clock, because which assignment ran can change from one
  chart bar to the next.
- **History on a value counts the bars of its clock.** `bars(1d).close[1]` was already the daily
  close before. Now `let mid = (htf.high + htf.low) / 2` gives `mid[1]` as the daily middle before,
  and `ema(htf.close, 20)[1]` the EMA on the daily bar before.
- **A stateful call steps on the clock of what it reads.** When every series it reads is on one
  `bars` clock, it steps once per `tf` bar. `sma(htf.close, 20)` is the mean of the last 20 `tf`
  closes, and `ema(htf.close, 20)` updates when a new `tf` bar arrives and holds its value on the
  chart bars between. Its result is on that clock. A function's call is compiled for its arguments
  (ADR 0006), so a call is on a `bars` clock when its arguments are and its body reads no bar field
  of the chart. Its `state` then carries from one `tf` bar to the next.
- **Built-ins that read the chart bar stay on the chart's clock**, whatever their arguments: `tr`,
  `atr`, `adx`, `stoch`, `mfi`, `keltner`, `donchian`, `supertrend`, `ichimoku`, `heikin_ashi`,
  `vwma` and `vwap`. When one of them gets a source on a `bars` clock, the compiler warns:

  ```
  Line 8, column 12: `vwma` reads this chart's volume, so it steps on chart bars and `htf.close` repeats on each of them
  ```

- **Mixing clocks gives the chart's clock.** `sma(close - htf.close, 20)` averages over 20 chart
  bars, because the value changes on every chart bar. The issue's version of this option made
  mixing an error, but then a script couldn't average its distance from the daily close.
- **Several `tf` bars at once.** When more than one `tf` bar arrived since the chart bar before, as
  with another market that trades while this one is closed, a call on that clock steps once for
  each, oldest first. Its value then matches what history on the field shows.
- **`forming: true`.** The forming `tf` bar plays the part of the open bar. On each chart bar, the
  calls on that clock start from what the last complete `tf` bar left, as a script's run on a tick
  starts from the last closed bar (LANGUAGE.md §3). They step for good when the `tf` bar
  completes. History `[1]` is the last complete `tf` bar.

**A new `tf` bar.** `new_bar(tf, symbol: s, forming: false)` is `true` on a chart bar where
`bars(…)` with the same arguments gives a different `tf` bar than on the chart bar before, and on
the first chart bar where it gives one at all. It's on the chart's clock and isn't a stateful call,
because the engine supplies it along with the `bars` edge. Its `tf` and `symbol:` follow the rules
for `bars`, and its symbol counts towards the limit of 8.

**A timeframe below the chart's.** The chart's timeframe isn't known when the script compiles, and
the user can change the chart or an input later. When a `bars(tf)` gets a `tf` below the chart's, or
an `intrabars(tf)` one at the chart's or above, the script doesn't run. The node shows an error and
draws nothing until the input or the chart changes:

```
Line 5, column 11: `bars` needs the chart's timeframe or higher; `Timeframe` is 15m and the chart is 1h, so set it to 1h or more
```

Clamping `tf` to the chart's timeframe was rejected. It would draw plausible values from a
timeframe the user didn't pick.

## Consequences

- `sma(bars(1d).close, 20)` means what a Pine user expects, and the higher-timeframe average uses
  `sma` and `ema` directly.
- The checker infers a clock for each value, and the VM keeps history and state per clock. A
  stateful call on a `bars` clock only does work on the chart bars where a new `tf` bar arrived.
- Daily `atr`, `stoch` and the others that read the chart bar still have to be written from the
  fields, such as `rma` of a true range built from `htf.high`, `htf.low` and `htf.close[1]`. Giving
  them a `bars` record to read is #86.
- The runtime check for a timeframe below the chart's belongs to the engine node (#36), which can
  also leave out the lower choices in the settings window once it knows the chart's timeframe.
