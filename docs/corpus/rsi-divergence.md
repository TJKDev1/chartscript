# RSI divergence

Regular divergence between price and the RSI. Bullish when price makes a lower low but the RSI makes a
higher one, bearish the other way round. Both are found at confirmed pivots of the RSI.

```chartscript
chartscript 1
indicator "RSI Divergence" in pane

input length = 14 from 2 to 200 "RSI length"

group "Pivots" {
    input left    = 5 from 1 to 50 "Bars before"
    input right   = 5 from 1 to 50 "Bars after"
    input min_gap = 5 from 1 to 200 "Fewest bars apart"
    input max_gap = 60 from 1 to 500 "Most bars apart"
}

let r = rsi(close, length)

// A pivot is confirmed `right` bars after it, so its values are `right` bars back.
let found_low = pivot_low(r, left: left, right: right)
let found_high = pivot_high(r, left: left, right: right)
let pivot_low_here = record(bar: bar_index - right, rsi: r[right], price: low[right])
let pivot_high_here = record(bar: bar_index - right, rsi: r[right], price: high[right])

let last_low = value_when(found_low, pivot_low_here, occurrence: 1)
let last_high = value_when(found_high, pivot_high_here, occurrence: 1)
let low_gap = pivot_low_here.bar - last_low.bar
let high_gap = pivot_high_here.bar - last_high.bar

let bullish = found_low
    and pivot_low_here.rsi > last_low.rsi and pivot_low_here.price < last_low.price
    and low_gap >= min_gap and low_gap <= max_gap
let bearish = found_high
    and pivot_high_here.rsi < last_high.rsi and pivot_high_here.price > last_high.price
    and high_gap >= min_gap and high_gap <= max_gap

plot(r, "RSI", color: accent)
marker(found_low, "Pivot low", at: r[right], color: up, offset: -right)
marker(found_high, "Pivot high", at: r[right], color: down, offset: -right)
hline(70, "Overbought")
hline(30, "Oversold")

when bullish {
    segment(last_low.bar, last_low.rsi, pivot_low_here.bar, pivot_low_here.rsi, color: up, width: 2)
    label("Bull", offset: -right, at: r[right], color: up)
    alert("Bullish RSI divergence")
}
when bearish {
    segment(last_high.bar, last_high.rsi, pivot_high_here.bar, pivot_high_here.rsi, color: down,
        width: 2)
    label("Bear", offset: -right, at: r[right], color: down)
    alert("Bearish RSI divergence")
}
```

## What it tests

- `pivot_low` and `pivot_high` on a computed series, with lengths from inputs.
- A record of a pivot's bar, RSI and price, kept by one `value_when` call (ADR 0007).
- A `segment` between two pivots, placed by bar index (ADR 0009).
- Markers and labels moved back in time with `offset:`.
- A condition split over lines that start with `and`.
