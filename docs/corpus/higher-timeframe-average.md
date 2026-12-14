# Higher-timeframe average

A moving average of daily closes, or of any timeframe above the chart's, drawn on the chart's own
bars. It steps once per daily bar, and only after that bar has closed, so it never shows a value a
live chart didn't have at the time.

```chartscript
chartscript 1
indicator "Higher-timeframe average" on chart

input tf      = 1d "Timeframe"
input length  = 20 from 1 to 500 "Length"
input average = "EMA" from ["SMA", "EMA"] "Average"

let htf = bars(tf)

// History on `htf` counts `tf` bars, so this window spans `length` of them.
let total = 0
for i in 0..length {
    total += htf.close[i]
}
let htf_sma = total / length

// The EMA steps once per `tf` bar. A new one has arrived when its time changes.
state seen = na
state htf_ema = na
if htf.time is not na and htf.time != seen[1] {
    seen = htf.time
    let a = 2 / (length + 1)
    htf_ema = if htf_ema[1] is na then htf.close else a * htf.close + (1 - a) * htf_ema[1]
}

let ma = if average == "SMA" then htf_sma else htf_ema

plot(ma, "Average", kind: steps, width: 2, color: if close > ma then up else down)

when crossover(close, ma) {
    alert("Close crossed above the higher-timeframe average at {ma:2}")
}
when crossunder(close, ma) {
    alert("Close crossed below the higher-timeframe average at {ma:2}")
}
```

## What it tests

- `bars(tf)` with `tf` from an input, and history on its fields counted in `tf` bars
  (BUILTINS.md §11, [ADR 0007](../adr/0007-record-values.md)).
- A window over `tf` bars written as a loop, keeping `length` closes of `tf` bars.
- A running average kept in `state` and updated only on the chart bars where a new `tf` bar
  arrived, with a `let` inside the `if` block.
- A text input that picks between two series computed on every bar, and a `steps` plot.
- Stateful calls in `when` conditions (`crossover`), which run on every bar (LANGUAGE.md §9).

## Notes

- **The obvious script is shorter:** `sma(htf.close, length)` and `ema(htf.close, length)`. The
  spec doesn't say whether a window built-in given a `bars` field counts `tf` bars or chart bars,
  and on chart bars it would average the same daily close many times over (#79).
- **`htf.time[1]` can't detect a new bar.** It's the time of the `tf` bar before, not the value on
  the chart bar before, so the script keeps the time it last saw in `state` (#79).
- `tf` must be the chart's timeframe or higher. What happens when a user sets it lower isn't
  specified yet (#79).
- **A value never changes once drawn.** Each one appears on the chart bar where its `tf` bar
  closed. `bars(tf, forming: true)` would follow the forming `tf` bar instead, and change until it
  closes.
- The engine supplies `bars(tf)` as an edge from a resample node (LANGUAGE.md §12, #36).
