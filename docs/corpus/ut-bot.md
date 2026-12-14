# UT Bot Alerts

An ATR trailing stop that follows price and flips to the other side when the price crosses it. The
crosses are the buy and sell signals.

```chartscript
chartscript 1
indicator "UT Bot" on chart

input sensitivity = 1.0 from 0.1 to 10 step 0.1 "Key value"
input atr_length  = 10 from 1 to 100 "ATR length"
input use_ha      = false "Heikin Ashi candles"

let ha = heikin_ashi()
let src = if use_ha then ha.close else close
let loss = sensitivity * atr(atr_length)

// While price stays on one side, the stop only moves towards it.
state stop = na
stop = if src > stop[1] and src[1] > stop[1] then max(stop[1], src - loss)
    else if src < stop[1] and src[1] < stop[1] then min(stop[1], src + loss)
    else if src > stop[1] then src - loss
    else src + loss

let buy = crossover(src, stop)
let sell = crossunder(src, stop)
let tint = if src > stop then up else down

plot(stop, "Trailing stop", color: tint)
paint_candles(tint)
marker(buy, "Buy", shape: arrow_up, place: below, color: up, text: "Buy")
marker(sell, "Sell", shape: arrow_down, place: above, color: down, text: "Sell")

when buy {
    alert("UT Bot buy at {close:2}")
}
when sell {
    alert("UT Bot sell at {close:2}")
}
```

## What it tests

- A `state` whose new value depends on its old one in four cases.
- `heikin_ashi()` called on every bar and used only when an input asks for it, since a stateful call
  can't sit in a branch.
- `crossover` against a `state` series, a candle colour layer, and markers with text.

## Notes

- **The first bar differs from Pine.** Pine scripts often start such a stop at 0 with `nz`. Here the
  stop is `na` until the ATR has a value. Then the `na` comparisons are all `false`, so the first
  value is `src + loss`, and the stop starts above price.
