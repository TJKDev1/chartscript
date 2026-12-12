# UT Bot Alerts

An ATR trailing stop that follows price and flips to the other side when the close crosses it. The
crosses are the buy and sell signals.

```chartscript
indicator "UT Bot" on chart

input sensitivity = 1.0 in 0.1..=10 step 0.1 "Key value"
input atr_length  = 10 in 1..=100 "ATR length"

let loss = sensitivity * atr(atr_length)

// While price stays on one side, the stop only moves towards it.
// Until this line runs, `stop` holds the value from the bar before.
state stop = na
stop = if close > stop and close[1] > stop then max(stop, close - loss)
    else if close < stop and close[1] < stop then min(stop, close + loss)
    else if close > stop then close - loss
    else close + loss

let tint = if close > stop then up else down

plot(stop, "Trailing stop", color: tint)
paint_candles(tint)

when crossover(close, stop) {
    label("Buy", price: low, color: up)
    alert("UT Bot buy at {close:2}")
}
when crossunder(close, stop) {
    label("Sell", price: high, color: down)
    alert("UT Bot sell at {close:2}")
}
```

## What it tests

- A `state` whose new value depends on its old one in four cases.
- `crossover` against a `state` series.
- A candle colour layer.

## Gaps

- **No Heikin Ashi source.** The original has an option to run on Heikin Ashi candles. ChartScript has
  no built-in for them. A script can compute them with a `state` for the open, but every script that
  wants them would write the same four lines.
- **The first bar differs from Pine.** Pine scripts often start such a stop at 0 with `nz`. Here the
  `na` comparisons are all `false`, so the first value is `close + loss`, and the stop starts above
  price.
