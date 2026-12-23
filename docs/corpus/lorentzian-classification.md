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
input window    = 500 from 50 to 1000 "Bars to learn from"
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

// The nearest past bars found so far. Bars are checked newest first, and a bar replaces the
// farthest one kept only when it's nearer, so of two at the same distance the newer one stays.
let nearest = list(capacity: neighbors)
for i in horizon..window {
    let past = features[i]
    let distance = log(1 + abs(features.rsi14 - past.rsi14)) +
        log(1 + abs(features.wave - past.wave)) +
        log(1 + abs(features.cci - past.cci)) +
        log(1 + abs(features.adx - past.adx)) +
        log(1 + abs(features.rsi9 - past.rsi9))
    let candidate = record(distance: distance, bars_back: i, outcome: outcome[i - horizon])

    // The farthest bar kept, and of two at the same distance, the older one.
    let farthest = 0
    for j in 1..neighbors {
        let kept = nearest.at(j)
        let worst = nearest.at(farthest)
        if kept.distance > worst.distance
            or (kept.distance == worst.distance and kept.bars_back > worst.bars_back) {
            farthest = j
        }
    }
    if nearest.size() < neighbors and distance is not na {
        nearest.push(candidate)
    } else if distance < nearest.at(farthest).distance {
        nearest.set(farthest, candidate)
    }
}

let vote = 0
for c in nearest {
    vote += c.outcome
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
- A `let` list of records with a capacity from an input, kept to the nearest bars with `push` and
  `set` ([ADR 0017](../adr/0017-removing-and-replacing-list-items.md)).
- A loop nested in another, whose `let` is reassigned inside an `if`, and an `if` condition that
  continues on the next line after `or`.
- History read with a computed index, `outcome[i - horizon]`, which the loop's bounds keep to
  `window` bars.

## Fuel

Each run of a bar gets 1,000,000 units ([ADR 0023](../adr/0023-what-an-operation-costs.md) has the
prices). The search runs on every bar, ticks included, and at the defaults the whole script needs at
most about 66,000. At the largest settings it needs about 636,000, and the `window` input stops at
1,000 bars to keep about a third of the budget spare.

The search costs 64,483: 3 to make `nearest` and start the loop, then 496 passes, from `horizon`
to `window`, of at most 130 units each:

| Part of a pass | Units |
|---|---|
| The pass | 1 |
| `let past = features[i]`: a history read and the assignment | 2 |
| `let distance = …`: five terms of a `log`, a `+`, an `abs` and a `-`, the four `+` between them, and the assignment | 25 |
| `let candidate = record(…)`: the call and its three fields, `i - horizon`, a history read and the assignment | 7 |
| `let farthest = 0` | 1 |
| The inner loop's start and its seven passes | 8 |
| Seven inner bodies of 11: two `let` with an `at` at 2 each, the `if` with five operators at 6, and the assignment | 77 |
| The `if` that keeps the candidate, at most: 5 for its condition, 3 for the `else if`'s, and 1 for `set` | 9 |

The rest of the script is about 1,700, most of it the six `lowest` and `highest` windows of 200
bars in `rescale`, at 201 each.

In general the search costs `(window − horizon) × (34 + 12 × neighbors)`, and 3. At the largest
settings, 50 neighbours over 1,000 bars with a `horizon` of 1, that's 3 + 999 × 634 = 633,369. The
rest of the script grows too, to about 3,000, most of it a kernel `span` of 100, which adds 75 passes
of 14 units. That's about 636,000 in all, which leaves about 364,000 spare. A `window` of 2,000 would
cost about 1.27 million with 50 neighbours, and the script would run out of fuel on its first bar and
stop. At 1,500 bars it would leave about 5% spare, too little for a change to the script, so the
input stops at 1,000.

## Notes

- **The original's search is approximate.** It walks the history once and keeps a short list of
  the nearest bars so far, dropping or replacing one as it goes. This version also walks it once,
  but always replaces the farthest bar kept, so it finds the exact nearest bars.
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
