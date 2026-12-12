# WaveTrend

An oscillator built like the CCI, but on exponential averages, with a slower signal line. Crosses in
the overbought and oversold zones are the usual signals.

```chartscript
indicator "WaveTrend" in pane

input channel_length = 10 in 1..=100 "Channel length"
input average_length = 21 in 1..=100 "Average length"

group "Levels" {
    input overbought = 60 "Overbought"
    input oversold   = -60 "Oversold"
}

let esa = ema(hlc3, channel_length)
let deviation = ema(abs(hlc3 - esa), channel_length)
let channel_index = (hlc3 - esa) / (0.015 * deviation)
let wave = ema(channel_index, average_length)
let signal = sma(wave, 4)

let crossed = cross(wave, signal)

plot(wave, "Wave", color: up)
plot(signal, "Signal", color: down, style: dotted)
plot(wave - signal, "Gap", kind: area, color: accent)
plot(if crossed then signal else na, "Cross", kind: dots,
    color: if wave > signal then up else down, width: 3)
hline(overbought, "Overbought", color: down)
hline(oversold, "Oversold", color: up)
hline(0, "Zero", style: solid)

when crossover(wave, signal) and wave < oversold {
    label("Buy", price: signal, color: up)
    alert("WaveTrend crossed up at {wave:1}")
}
when crossunder(wave, signal) and wave > overbought {
    label("Sell", price: signal, color: down)
    alert("WaveTrend crossed down at {wave:1}")
}
```

## What it tests

- Chained running averages, each one reading the one before.
- A plot that's `na` on most bars, drawn as dots only where a cross happened.
- Levels that come from inputs.
- Stateful calls in the conditions of `when`, which §9 allows.

## Notes

- A `label` in a pane: `price:` is a value on the pane's scale here, not a price. The name reads
  oddly in an oscillator.
- `wave` and `signal` would be `wt1` and `wt2` in most Pine versions. Longer names cost nothing here
  and read better.
