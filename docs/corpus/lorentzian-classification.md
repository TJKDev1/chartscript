# Lorentzian classification

A nearest-neighbour classifier. Each bar is described by a few oscillators, scaled to about 0 to 1.
The script finds the past bars whose description was closest to this one and lets them vote:
each counts +1 if the close rose over the bars after it, −1 if it fell. Distance is Lorentzian,
`log(1 + |a − b|)` summed over the features, which grows slowly, so one feature far off doesn't
drown out the others. A kernel regression of the close works as a trend filter on the vote.

The kernel is a library function, so other scripts can share it:

```chartscript
chartscript 1
library "kernels" version 1.0

// Nadaraya–Watson regression with a rational quadratic kernel: a weighted mean of the last
// `span + 1` values, where a bar's weight falls off with its distance from this one.
export fn rational_quadratic(src: number, lookback: number, weight: number, span: number) {
    let total = 0
    let weights = 0
    for i in 0..=span {
        let w = pow(1 + i * i / (2 * weight * lookback * lookback), -weight)
        total += src[i] * w
        weights += w
    }
    return total / weights
}
```

```chartscript
chartscript 1
indicator "Lorentzian classification" on chart

use "kernels" 1.x as kernels

input neighbors = 8 from 1 to 50 "Neighbours"
input window    = 500 from 50 to 2000 "Bars to learn from"
input horizon   = 4 from 1 to 20 "Bars ahead"

group "Kernel filter" {
    input use_kernel = true "Filter by the kernel"
    input lookback   = 8 from 2 to 100 "Lookback"
    input weight     = 8.0 from 0.25 to 25 step 0.25 "Relative weight"
    input span       = 25 from 2 to 100 "Bars"
}

fn rescale(src, length) =
    (src - lowest(src, length)) / (highest(src, length) - lowest(src, length))

let esa = ema(hlc3, 10)
let wave = ema((hlc3 - esa) / (0.015 * ema(abs(hlc3 - esa), 10)), 11)
let features = record(
    rsi14: rsi(close, 14) / 100,
    wave: rescale(wave, 200),
    cci: rescale(cci(length: 20), 200),
    adx: adx(length: 20).adx / 100,
    rsi9: rsi(close, 9) / 100,
)

// What came next: 1 if the close is higher than `horizon` bars ago, -1 if lower. On this bar it
// describes the bar `horizon` back, so only bars at least that old can be learnt from.
let outcome = if close > close[horizon] then 1 else if close < close[horizon] then -1 else 0

let candidates = list(capacity: window)
for i in horizon..window {
    let past = features[i]
    let distance = log(1 + abs(features.rsi14 - past.rsi14)) +
        log(1 + abs(features.wave - past.wave)) +
        log(1 + abs(features.cci - past.cci)) +
        log(1 + abs(features.adx - past.adx)) +
        log(1 + abs(features.rsi9 - past.rsi9))
    candidates.push(record(distance: distance, bars_back: i, outcome: outcome[i - horizon]))
}

// Each pass takes the nearest candidate not taken yet. Equal distances go to the newer bar.
let vote = 0
let taken_distance = -1
let taken_back = 0
for n in 0..neighbors {
    let best = record(distance: na, bars_back: 0, outcome: 0)
    for c in candidates {
        let untaken = c.distance > taken_distance
            or (c.distance == taken_distance and c.bars_back > taken_back)
        let nearer = best.distance is na or c.distance < best.distance
            or (c.distance == best.distance and c.bars_back < best.bars_back)
        if untaken and nearer {
            best = c
        }
    }
    vote += best.outcome
    taken_distance = best.distance
    taken_back = best.bars_back
}

let kernel = kernels.rational_quadratic(close, lookback, weight, span)
let kernel_up = kernel > kernel[1]

state bias = flat
if vote > 0 and (kernel_up or not use_kernel) {
    bias = long
} else if vote < 0 and (not kernel_up or not use_kernel) {
    bias = short
}

plot(kernel, "Kernel", color: if kernel_up then up else down, width: 2)
marker(bias == long and bias[1] != long, "Long", shape: triangle_up, place: below, color: up)
marker(bias == short and bias[1] != short, "Short", shape: triangle_down, place: above,
    color: down)
show("Neighbours", "Vote", vote, color: if vote > 0 then up else if vote < 0 then down else muted)

when bias == long {
    alert("Lorentzian classification turned long, vote {vote}")
}
when bias == short {
    alert("Lorentzian classification turned short, vote {vote}")
}
```

## What it tests

- A library with a loop over its parameter's history, compiled into the script that uses it
  (LANGUAGE.md §9). `span` is a constant at the call, because it's an input
  ([ADR 0006](../adr/0006-state-and-loops-in-functions.md)).
- A record of five series, read back as `features[i]`: history on a record is per field
  ([ADR 0007](../adr/0007-record-values.md)).
- A `let` list of records, filled by one loop and searched by two nested ones, with a capacity from
  an input.
- A `let` holding a record, reassigned inside a loop.
- History read with a computed index, `outcome[i - horizon]`, which the loop's bounds keep to
  `window` bars.

## Notes

- **The search costs `neighbors × window` steps on every bar**, about 4,500 at the defaults, and it
  runs over the whole history on load. Whether that fits depends on the fuel budget, which isn't set
  yet (#23).
- **The original's search is approximate.** It walks the history once and keeps a short list of
  the nearest bars so far, dropping or replacing one as it goes. A list can only be pushed to and
  cleared (#76), so this version finds the exact nearest bars with one pass per neighbour.
- **The features are fixed.** The original lets the user pick each feature's oscillator and lengths.
  A version with choices would need a text input per feature, and every candidate oscillator
  computed on every bar with an `if` expression picking one, because a stateful call can't sit in a
  branch. A record's fields can't be looped over either, so the distance names each feature.
- **The original's scaling differs.** It scales the unbounded features by their range over all
  history so far. This version uses the last 200 bars, so old extremes stop counting.
- **Left out:** the volatility, regime and ADX filters, the EMA and SMA filters, exits after a fixed
  number of bars, and the backtest table.
- `if close > close[horizon] then 1 else if … then -1 else 0` stands in for `sign`, which isn't
  built in yet (BUILTINS.md §16, #54).
- `use` needs a way to find the library (#41).
- **Sources.** Nearest-neighbour classification is from T. Cover and P. Hart, "Nearest neighbor
  pattern classification", *IEEE Transactions on Information Theory* 13(1), 1967. The kernel
  regression is from E. A. Nadaraya, "On estimating regression" (1964), and G. S. Watson, "Smooth
  regression analysis" (1964). The rational quadratic kernel is in C. E. Rasmussen and
  C. K. I. Williams, *Gaussian Processes for Machine Learning* (2006), §4.2. The Lorentzian
  distance over oscillator features and the label a few bars ahead are from the published
  description of jdehorty's script. The features' lengths and scaling here are this file's own.
