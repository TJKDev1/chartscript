# Williams Vix Fix

Larry Williams' stand-in for the VIX that works on any market: how far the low sits below the highest
close of the last few weeks. Spikes mark panic selling, which often comes near a bottom.

```chartscript
indicator "Williams Vix Fix" in pane

input lookback = 22 in 1..=200 "Lookback"

group "Highlight" {
    input band_length = 20 in 1..=200 "Band length"
    input band_mult   = 2.0 in 0.5..=5 step 0.1 "Band multiplier"
    input range_length = 50 in 1..=500 "Range lookback"
    input range_share  = 0.85 in 0.5..=1 step 0.01 "Share of range high"
}

let top = highest(close, lookback)
let fix = (top - low) / top * 100

let band = bbands(fix, length: band_length, mult: band_mult)
let range_high = highest(fix, range_length) * range_share
let panic = fix >= band.upper or fix >= range_high

plot(fix, "Vix Fix", kind: histogram, color: if panic then up else muted, width: 4)
plot(band.upper, "Upper band", color: accent, style: dashed)
plot(range_high, "Range high", color: warning, style: dotted)

when panic and not panic[1] {
    alert("Vix Fix spike: {fix:1}")
}
```

## What it tests

- Window built-ins on a computed series (`highest(fix, …)`, `bbands(fix, …)`).
- A histogram coloured by a condition.
- `not panic[1]`: history binds tighter than `not`.

## Gaps

- **A share written as a percentage may not work.** `input range_share = 85% …` reads best. But a
  fraction times a number stays a fraction (LANGUAGE.md §5), so `highest(fix, …) * 85%` would be a
  fraction, and the docs don't say whether a fraction can be compared with a plain number such as
  `fix`. The script uses `0.85` to be safe.
