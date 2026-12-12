# RSI divergence

Regular divergence between price and the RSI. Bullish when price makes a lower low but the RSI makes a
higher one, bearish the other way round. Both are found at confirmed pivots of the RSI.

```chartscript
indicator "RSI Divergence" in pane

input length = 14 in 2..=200 "RSI length"

group "Pivots" {
    input left    = 5 in 1..=50 "Bars before"
    input right   = 5 in 1..=50 "Bars after"
    input min_gap = 5 in 1..=200 "Fewest bars apart"
    input max_gap = 60 in 1..=500 "Most bars apart"
}

let r = rsi(close, length)

// A pivot is confirmed `right` bars after it, so its values are `right` bars back.
let found_low = pivot_low(r, left: left, right: right)
let found_high = pivot_high(r, left: left, right: right)

let last_low_bar = value_when(found_low, bar_index, occurrence: 1)
let last_low_rsi = value_when(found_low, r[right], occurrence: 1)
let last_low_price = value_when(found_low, low[right], occurrence: 1)
let low_gap = bar_index - last_low_bar

let last_high_bar = value_when(found_high, bar_index, occurrence: 1)
let last_high_rsi = value_when(found_high, r[right], occurrence: 1)
let last_high_price = value_when(found_high, high[right], occurrence: 1)
let high_gap = bar_index - last_high_bar

let bullish = found_low
    and r[right] > last_low_rsi and low[right] < last_low_price
    and low_gap >= min_gap and low_gap <= max_gap
let bearish = found_high
    and r[right] < last_high_rsi and high[right] > last_high_price
    and high_gap >= min_gap and high_gap <= max_gap

plot(r, "RSI", color: accent)
plot(if found_low then r[right] else na, "Pivot low", kind: dots, color: up, offset: -right)
plot(if found_high then r[right] else na, "Pivot high", kind: dots, color: down, offset: -right)
hline(70, "Overbought")
hline(30, "Oversold")

when bullish {
    label("Bull", bars_ago: right, price: r[right], color: up)
    alert("Bullish RSI divergence")
}
when bearish {
    label("Bear", bars_ago: right, price: r[right], color: down)
    alert("Bearish RSI divergence")
}
```

## What it tests

- `pivot_low` and `pivot_high` on a computed series, with lengths from inputs.
- `value_when` with `occurrence: 1` to reach the pivot before this one.
- History with an input as the index (`r[right]`).
- A condition split over lines that start with `and`.
- Labels placed back in time with `bars_ago:`.

## Gaps

- **No lines between the two pivots.** The usual drawing joins the two RSI pivots, and the two price
  lows, with a line. Lines aren't built in yet (BUILTINS.md §16), so the script marks the pivots with
  dots and labels.
- **`offset:` from an input isn't specified.** BUILTINS.md §13 shows `offset: 25` and doesn't say
  whether the offset can be an input.
- **Three `value_when` calls per side.** Each pivot needs its bar, its RSI and its price, so the same
  condition is written three times. A record from one call, or a list of pivots, would say it once.
