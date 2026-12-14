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

// Both averages read a field of `bars(tf)`, so they step once per `tf` bar.
let htf = bars(tf)
let htf_sma = sma(htf.close, length)
let htf_ema = ema(htf.close, length)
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

- `bars(tf)` with `tf` from an input (BUILTINS.md §11).
- `sma` and `ema` given a field of `bars(tf)`, which step once per `tf` bar: the SMA averages the
  last `length` closes of `tf` bars, and the EMA updates when a new one arrives
  ([ADR 0019](../adr/0019-built-ins-on-another-timeframe.md)).
- A text input that picks between the two averages. The `if` expression's condition is an input,
  so `ma` stays on the `tf` bars, and a `steps` plot draws it.
- `crossover(close, ma)` in a `when` condition, which runs on every bar (LANGUAGE.md §9). It mixes
  the chart's close with the `tf` average, so it steps on chart bars.

## Notes

- `tf` must be the chart's timeframe or higher. Set lower, the script stops with an error naming
  the input, and draws nothing until the input or the chart changes.
- **A value never changes once drawn.** Each one appears on the chart bar where its `tf` bar
  closed. `bars(tf, forming: true)` would follow the forming `tf` bar instead, and change until it
  closes.
- The engine supplies `bars(tf)` as an edge from a resample node (LANGUAGE.md §12, #36).
