# WaveTrend

An oscillator built like the CCI, but on exponential averages, with a slower signal line. Crosses in
the overbought and oversold zones are the usual signals.

```chartscript
chartscript 1
indicator "WaveTrend" in pane

input channel_length = 10 from 1 to 100 "Channel length"
input average_length = 21 from 1 to 100 "Average length"

group "Levels" {
    input overbought = 60 "Overbought"
    input oversold   = -60 "Oversold"
}

let esa = ema(hlc3, channel_length)
let deviation = ema(abs(hlc3 - esa), channel_length)
let channel_index = (hlc3 - esa) / (0.015 * deviation)
let wave = ema(channel_index, average_length)
let signal = sma(wave, 4)

let buy = crossover(wave, signal) and wave < oversold
let sell = crossunder(wave, signal) and wave > overbought

plot(wave, "Wave", color: up)
plot(signal, "Signal", color: down, dash: dotted)
plot(wave - signal, "Gap", kind: area, color: accent)
marker(cross(wave, signal), "Cross", at: signal, color: if wave > signal then up else down)
marker(buy, "Buy", shape: triangle_up, place: below, color: up)
marker(sell, "Sell", shape: triangle_down, place: above, color: down)
hline(overbought, "Overbought", color: down)
hline(oversold, "Oversold", color: up)
hline(0, "Zero", dash: solid)

when buy {
    alert("WaveTrend crossed up at {wave:1}")
}
when sell {
    alert("WaveTrend crossed down at {wave:1}")
}
```

## What it tests

- Chained running averages, each one reading the one before.
- Markers: one on every cross at the signal line's value, and triangles at the pane's edge for signals.
- Levels that come from inputs.
- Stateful calls on the left of `and` in a `let`, which run on every bar.

## Notes

- `wave` and `signal` would be `wt1` and `wt2` in most Pine versions. Longer names cost nothing here
  and read better.
