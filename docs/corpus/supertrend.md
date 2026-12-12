# Supertrend

A trailing band `factor × ATR` away from the middle of the bar. It flips sides when the close breaks
through it.

```chartscript
indicator "Supertrend" on chart

input factor     = 3.0 in 0.5..=10 step 0.1 "Factor"
input atr_length = 10 in 1..=100 "ATR length"

let band = factor * atr(atr_length)

// Each band only moves towards price while price stays on its side.
state lower = na
state upper = na
lower = if close[1] > lower[1] then max(hl2 - band, lower[1]) else hl2 - band
upper = if close[1] < upper[1] then min(hl2 + band, upper[1]) else hl2 + band

state side = flat
if band is na {
    side = flat
} else if side[1] != short and close < lower {
    side = short
} else if side[1] != long and close > upper {
    side = long
} else if side[1] == flat {
    side = long
}

let trail = if side == long then lower else if side == short then upper else na
let tint = if side == long then up else down

plot(trail, "Supertrend", color: tint, width: 2)
fill(hl2, trail, color: tint, opacity: 10%)

when side == long {
    label("Buy", price: lower, color: up)
    alert("Supertrend turned up at {close:2}")
}
when side == short {
    label("Sell", price: upper, color: down)
    alert("Supertrend turned down at {close:2}")
}
```

The built-in replaces everything from `let band` to `let trail`, and the script then uses `st.line`
and `st.side`:

```chartscript
let st = supertrend(factor: factor, atr_length: atr_length)
```

## What it tests

- `state` that reads its own value from the bar before (`lower`, `upper`, `side`).
- An `if` statement chain that assigns `state`.
- History on a `state` of type `side` (`side[1]`).
- `when` on a condition that holds for many bars, which fires once when it turns true.
- A plot colour that changes from bar to bar, and `fill` against a series that isn't plotted.
- Labels and alerts in `when`.

## Notes

- `close[1] > lower[1]` is `false` while `lower[1]` is `na`, so the first band falls through to
  `hl2 - band` without a special case. That relies on the `na` comparison rule (LANGUAGE.md §5).
- The first side is `long` unless the close has already broken a band. TradingView starts the other
  way, so the two can differ until the first flip.
- The first flip from `flat` to `long` also counts as turning `long`, so the first bar with an ATR
  gets a "Buy" label.
