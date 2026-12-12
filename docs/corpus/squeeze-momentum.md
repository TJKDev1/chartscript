# Squeeze Momentum

John Carter's TTM Squeeze idea: volatility is "squeezed" while the Bollinger Bands sit inside the
Keltner Channel. A histogram of momentum shows which way price is likely to break out.

```chartscript
indicator "Squeeze Momentum" in pane

group "Bollinger Bands" {
    input bb_length = 20 in 1..=200 "Length"
    input bb_mult   = 2.0 in 0.1..=10 step 0.1 "Multiplier"
}
group "Keltner Channel" {
    input kc_length = 20 in 2..=200 "Length"
    input kc_mult   = 1.5 in 0.1..=10 step 0.1 "Multiplier"
}

// The least-squares line through the last `length` values, read at this bar.
fn linreg(src, length) {
    let sum_x = 0
    let sum_y = 0
    let sum_xy = 0
    let sum_xx = 0
    for i in 0..length {
        let x = length - 1 - i
        sum_x = sum_x + x
        sum_y = sum_y + src[i]
        sum_xy = sum_xy + x * src[i]
        sum_xx = sum_xx + x * x
    }
    let slope = (length * sum_xy - sum_x * sum_y) / (length * sum_xx - sum_x * sum_x)
    let intercept = (sum_y - slope * sum_x) / length
    return intercept + slope * (length - 1)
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

let bar_tint = if momentum > 0 and growing then #00e676
    else if momentum > 0 then #00897b
    else if growing then #c62828
    else #ff5252
let dot_tint = if squeeze_on then warning else if squeeze_off then muted else accent

plot(momentum, "Momentum", kind: histogram, color: bar_tint, width: 4)
plot(0, "Squeeze", kind: dots, color: dot_tint, width: 2)
show("Squeeze", "State", if squeeze_on then "On" else if squeeze_off then "Off" else "Neither",
    color: dot_tint)

when squeeze_on[1] and not squeeze_on {
    alert("Squeeze released, momentum {momentum:2}")
}
```

## What it tests

- A function with a loop that reads history on its parameter (`src[i]`).
- Records from a built-in (`bb.upper`), and `tr()` inside another window.
- Four colours for one histogram, and a row of dots on the zero line.
- A readout cell, and an alert on a state change read with history (`squeeze_on[1]`).

## Gaps

- **`linreg` isn't built in** (BUILTINS.md §16). Writing it by hand takes 16 lines.
- **It isn't clear the hand-written `linreg` compiles.** The loop bound `length` is a parameter, and
  §9 asks for literals or inputs when a loop holds a stateful call. `src[i]` counts as one. Whether a
  parameter that every caller passes an input counts as an input isn't written down.
- **No shades of a theme colour.** The histogram needs a strong and a faded green and red. Theme roles
  come in one shade each, and changing opacity isn't built in (BUILTINS.md §16), so the script falls
  back to hex, which the user's theme can't restyle.
