# QQE MOD

QQE is an RSI smoothed with an EMA, followed by a band that trails it like a Supertrend. The band's
width is a multiple of how far the smoothed RSI usually moves in one bar. QQE MOD runs two of them
with different widths and draws the second as a histogram around 50. Each bar is coloured only when
both agree and the first has left a narrow Bollinger Band.

```chartscript
chartscript 1
indicator "QQE MOD" in pane

group "Primary QQE" {
    input rsi_length = 6 from 2 to 100 "RSI length"
    input smoothing  = 5 from 1 to 50 "RSI smoothing"
    input factor     = 3.0 from 0.1 to 10 step 0.01 "Band factor"
}
group "Secondary QQE" {
    input rsi_length_2 = 6 from 2 to 100 "RSI length"
    input smoothing_2  = 5 from 1 to 50 "RSI smoothing"
    input factor_2     = 1.61 from 0.1 to 10 step 0.01 "Band factor"
    input threshold    = 3.0 from 0 to 20 step 0.5 "Threshold"
}
group "Bollinger Bands" {
    input bb_length = 50 from 1 to 500 "Length"
    input bb_mult   = 0.35 from 0.01 to 5 step 0.01 "Multiplier"
}

fn qqe(length, smooth_by, mult) {
    let index = ema(rsi(close, length), smooth_by)
    let move = abs(index - index[1])
    let reach = ema(ema(move, length * 2 - 1), length * 2 - 1) * mult

    // Each band only moves towards the index while the index stays on its side.
    state lower = na
    state upper = na
    lower = if index[1] > lower[1] and index > lower[1] then max(lower[1], index - reach)
        else index - reach
    upper = if index[1] < upper[1] and index < upper[1] then min(upper[1], index + reach)
        else index + reach

    let breaks_up = crossover(index, upper[1])
    let breaks_down = crossunder(index, lower[1])
    state trend = long
    if breaks_up {
        trend = long
    } else if breaks_down {
        trend = short
    }
    return record(index: index, trail: if trend == long then lower else upper)
}

let primary = qqe(rsi_length, smoothing, factor)
let secondary = qqe(rsi_length_2, smoothing_2, factor_2)

// Everything is drawn around 0 instead of 50.
let bb = bbands(primary.trail - 50, length: bb_length, mult: bb_mult)
let strength = secondary.index - 50
let strong_up = strength > threshold and primary.index - 50 > bb.upper
let strong_down = strength < -threshold and primary.index - 50 < bb.lower

plot(strength, "Secondary QQE", kind: histogram, width: 3,
    color: if strong_up then up else if strong_down then down else fade(muted, 50%))
plot(secondary.trail - 50, "Secondary trail", color: accent)
plot(primary.trail - 50, "Primary trail", color: warning, dash: dotted)
hline(0, "Zero", dash: solid)

when strong_up {
    alert("QQE MOD turned up")
}
when strong_down {
    alert("QQE MOD turned down")
}
```

## What it tests

- A function with `state`, called twice with different inputs, so each call keeps its own bands
  and trend (LANGUAGE.md §9).
- A length worked out from a parameter, `length * 2 - 1`, which is a constant at each call because
  each call passes inputs ([ADR 0006](../adr/0006-state-and-loops-in-functions.md)). It's written
  out twice, because only literals, inputs and arithmetic on them count as constants, and a `let`
  holding that arithmetic isn't one of them.
- Two values returned as a record ([ADR 0007](../adr/0007-record-values.md)), and the `side`
  constants inside a function ([ADR 0004](../adr/0004-constants-by-expected-type.md)).
- `bbands` and `crossover` on computed series, with `crossover` against a `state`'s last value.
- A histogram whose colour comes from three cases, one of them a faded theme colour.

## Notes

- **The crosses sit in `let`s above the `if`.** Written as `else if crossunder(…)`, the second
  cross would only run on bars where the first was false, so its own bar before would go stale. A
  stateful call in an `else if` condition is an error for that reason
  ([ADR 0021](../adr/0021-stateful-calls-in-else-if.md)).
- Both bands start as `na`, so the first `index - reach` and `index + reach` fall through the
  comparisons without a special case, as in [supertrend.md](supertrend.md).
- The trend starts `long`, so the first trail is the lower band until the index first crosses below
  it.
- **Sources.** QQE is usually credited to Roman Ignatov, from a MetaTrader indicator with no
  published paper. The steps above follow its common description: an EMA of Wilder's RSI, a band
  of `factor` times a double EMA over `2 × length − 1` bars of the RSI's bar-to-bar change, and a
  trailing rule. The two-QQE histogram and the Bollinger filter are from the QQE MOD script's
  published description. RSI is from J. Welles Wilder, *New Concepts in Technical Trading Systems*
  (1978), and the bands from John Bollinger, *Bollinger on Bollinger Bands* (2001).
