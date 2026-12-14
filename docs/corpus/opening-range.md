# Opening range breakout

The high and low of the first minutes of each day form the opening range. A close above it is a
breakout up, and a close below it a breakout down. Only the first breakout of the day counts,
unless an input says otherwise.

```chartscript
chartscript 1
indicator "Opening range breakout" on chart

input minutes    = 30 from 1 to 240 "Range minutes"
input first_only = true "First breakout only"

// A new daily bar starts a new range. This takes the daily bar's open as the session's open (#80).
let today = bars(1d, forming: true)
state day_start = na
state range_high = na
state range_low = na
state broken = false
let new_day = new_bar(1d, forming: true)

if new_day {
    day_start = today.time
    range_high = high
    range_low = low
    broken = false
} else if time < day_start[1] + minutes * 60_000 {
    range_high = max(range_high[1], high)
    range_low = min(range_low[1], low)
}

let range_done = time >= day_start + minutes * 60_000
let allowed = range_done and not (first_only and broken)
let breaks_up = allowed and close > range_high
let breaks_down = allowed and close < range_low
if breaks_up or breaks_down {
    broken = true
}

// An `na` colour leaves out each day's first bar, so the lines don't join across days. The fill
// shows only while the range forms.
plot(range_high, "Range high", kind: steps, color: if new_day then na else up)
plot(range_low, "Range low", kind: steps, color: if new_day then na else down)
fill(range_high, range_low, color: if range_done then na else accent, opacity: 10%)
marker(breaks_up, "Breakout up", shape: arrow_up, place: below, color: up)
marker(breaks_down, "Breakout down", shape: arrow_down, place: above, color: down)

when breaks_up {
    alert("Opening range broken up at {close:2}, range top {range_high:2}")
}
when breaks_down {
    alert("Opening range broken down at {close:2}, range bottom {range_low:2}")
}
```

## What it tests

- `new_bar(1d, forming: true)` to tell when a new day starts, and `bars(1d, forming: true)` read
  for its `time` only, to time the range from the day's start (BUILTINS.md §11).
- `state` that resets on one branch of an `if` and grows on another, reading last bar's values as
  `x[1]` ([ADR 0003](../adr/0003-state-reads-before-assignment.md)).
- `time` arithmetic in milliseconds.
- Plot and fill colours of `na` to leave gaps ([ADR 0005](../adr/0005-values-of-every-type.md)).
- A `state` flag set after the conditions that read it, so it only blocks later bars.

## Notes

- **Sessions aren't built in yet** (#80). The script assumes the daily bar opens with the session.
  On a market with pre-market bars, the range would start before the regular open, and the script
  can't tell regular hours apart. On a market that trades around the clock, the range is the first
  minutes after midnight in the market's day.
- **A bar counts as inside the range by its open time.** A bar that starts inside the range and ends
  after it counts as inside, so on a 1-hour chart a 30-minute range is the whole first hour. Telling
  them apart needs the chart's timeframe (#80).
- **Breakouts run to the end of the day.** Without the session's close, a late breakout can't be
  ignored (#80).
- The first bar of each day starts the range with its own high and low. When the daily bar opens
  with the session, that bar's `time` is the range's start, so it can't break out.
- **Source.** Toby Crabel, *Day Trading with Short Term Price Patterns and Opening Range Breakout*
  (1990).
