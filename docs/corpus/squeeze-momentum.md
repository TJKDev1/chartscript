# Squeeze Momentum

John Carter's TTM Squeeze idea: volatility is "squeezed" while the Bollinger Bands sit inside the
Keltner Channel. A histogram of momentum shows which way price is likely to break out.

```chartscript
chartscript 1
indicator "Squeeze Momentum" in pane

group "Bollinger Bands" {
    input bb_length = 20 from 1 to 200 "Length"
    input bb_mult   = 2.0 from 0.1 to 10 step 0.1 "Multiplier"
}
group "Keltner Channel" {
    input kc_length = 20 from 2 to 200 "Length"
    input kc_mult   = 1.5 from 0.1 to 10 step 0.1 "Multiplier"
}

let bb = bbands(close, length: bb_length, mult: bb_mult)

// This Keltner Channel uses simple averages, unlike the `keltner` built-in.
let kc_mid = sma(close, kc_length)
let kc_range = sma(tr(), kc_length) * kc_mult
let squeeze_on = bb.lower > kc_mid - kc_range and bb.upper < kc_mid + kc_range
let squeeze_off = bb.lower < kc_mid - kc_range and bb.upper > kc_mid + kc_range

let donchian_mid = (highest(high, kc_length) + lowest(low, kc_length)) / 2
let momentum = linreg(close - (donchian_mid + kc_mid) / 2, kc_length)
let growing = momentum > momentum[1]

let bar_tint = if momentum > 0 and growing then up
    else if momentum > 0 then fade(up, 50%)
    else if momentum >= momentum[1] then fade(down, 50%)
    else down
let dot_tint = if squeeze_on then warning else if squeeze_off then muted else accent

plot(momentum, "Momentum", kind: histogram, color: bar_tint, width: 4)
plot(0, "Squeeze", kind: dots, color: dot_tint, width: 2)
show("Squeeze", "State", if squeeze_on then "On" else if squeeze_off then "Off" else "Neither",
    color: dot_tint)

when not squeeze_on {
    alert("Squeeze released, momentum {momentum:2}")
}
```

Without the built-in, `linreg` takes a function of 16 lines, which compiles because `kc_length` is a
constant at the call (ADR 0006):

```chartscript
// The least-squares line through the last `length` values, read at this bar.
fn my_linreg(src, length) {
    let sum_x = 0
    let sum_y = 0
    let sum_xy = 0
    let sum_xx = 0
    for i in 0..length {
        let x = length - 1 - i
        sum_x += x
        sum_y += src[i]
        sum_xy += x * src[i]
        sum_xx += x * x
    }
    let slope = (length * sum_xy - sum_x * sum_y) / (length * sum_xx - sum_x * sum_x)
    let intercept = (sum_y - slope * sum_x) / length
    return intercept + slope * (length - 1)
}
let momentum = my_linreg(close - (donchian_mid + kc_mid) / 2, kc_length)   // in place of linreg
```

## What it tests

- Records from a built-in (`bb.upper`), and `tr()` inside another window.
- Four shades for one histogram, made from theme colours with `fade`, so a theme can restyle them.
- A row of dots on the zero line, and a readout cell.
- An alert when a condition turns false (`when not squeeze_on`).
- A function with a loop that reads history on its parameter.
