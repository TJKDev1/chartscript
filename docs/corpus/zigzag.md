# ZigZag

Lines between the swing highs and lows, ignoring every move smaller than a set percentage. A swing
is confirmed once price has reversed that far from it, so the last leg can still change until then.

```chartscript
chartscript 1
indicator "ZigZag" on chart

input reversal = 5% from 0.1% to 50% step 0.1% "Reversal"

// The running leg: its direction, and the furthest price it has reached.
state leg = flat
state extreme = na
state extreme_bar = na
// The last confirmed turn, where the running leg started.
state turn = na
state turn_bar = na
state turns = list(capacity: 3)
let turned = false

if leg[1] == flat {
    // The first bar starts an up leg from its own low.
    leg = long
    extreme = high
    extreme_bar = bar_index
    turn = low
    turn_bar = bar_index
} else if leg[1] == long {
    if high >= extreme[1] {
        extreme = high
        extreme_bar = bar_index
    } else if low <= extreme[1] - extreme[1] * reversal {
        turn = extreme[1]
        turn_bar = extreme_bar[1]
        turned = true
        leg = short
        extreme = low
        extreme_bar = bar_index
    }
} else {
    if low <= extreme[1] {
        extreme = low
        extreme_bar = bar_index
    } else if high >= extreme[1] + extreme[1] * reversal {
        turn = extreme[1]
        turn_bar = extreme_bar[1]
        turned = true
        leg = long
        extreme = high
        extreme_bar = bar_index
    }
}

if turned {
    turns.push(record(price: turn, bar: turn_bar))
}

// A high turn is compared with the high before it, two turns back, and a low with the low.
let before = turns.at(2).price
let name = if leg == short then (if turn > before then "HH" else "LH")
    else (if turn < before then "LL" else "HL")

when turned on every bar {
    alert("ZigZag {name} at {turn:2}")
}
// On the open bar, the confirmed leg and the unconfirmed one both follow price.
when turned on every tick {
    segment(turn_bar[1], turn[1], turn_bar, turn, color: accent, width: 2)
}
when extreme is not na on every tick {
    segment(turn_bar, turn, extreme_bar, extreme, color: accent, width: 2, dash: dashed, key: "leg")
}
```

With a `bar:` on `label` (#78), each turn could be named on its own bar:

```chartscript
when turned {
    label(name, bar: turn_bar, at: turn, color: if leg == short then down else up)
}
```

## What it tests

- `state` holding a direction, a price and a bar index, changed in nested `if` blocks that only read
  last bar's values as `x[1]` ([ADR 0003](../adr/0003-state-reads-before-assignment.md)).
- A percentage input times a price series, which gives a plain number
  ([ADR 0010](../adr/0010-naming-from-the-corpus.md)). `extreme[1] * (1 - reversal)` would be an
  error, because a fraction can't be added to a plain number.
- A list of records in `state`, filled inside an `if` and read with `at`, which gives an `na` price
  before there are three turns (LANGUAGE.md §5).
- A `segment` between two turns placed by bar index, and a keyed `segment` for the unconfirmed leg
  ([ADR 0009](../adr/0009-lines-and-boxes.md)). Both are drawn `on every tick`, so on the open bar
  a turn found on one tick shows its confirmed leg at once, joined to the new unconfirmed one, and
  a later tick that undoes the turn takes the confirmed leg back. What the final pass draws is what stays
  ([ADR 0018](../adr/0018-drawings-fire-each-time-they-run.md)).
- `when … on every bar` for the alert, because two turns can come on consecutive bars, and a plain
  `when` would only fire on the first ([ADR 0002](../adr/0002-when-fires-on-the-change.md)).

## Notes

- **Turns are found by percentage only.** TradingView's built-in ZigZag also asks a pivot to stand
  out by a number of bars on each side, as `pivot_high` does. Adding that filter would mean also
  checking `pivot_high(high, left: n, right: n)` at each turn.
- **A bar that makes a new extreme and reverses far enough** is counted as a new extreme, because
  bar data doesn't say whether the high or the low came first.
- **The first leg is taken to run up** from the first bar's low. If price falls first, the first
  turn is that bar's own high, joined to its low by a vertical segment.
- The first turn's name compares against an `na` price, so it's "LH" or "HL" until there are three
  turns.
- **Labels can't go on the turn.** A turn is confirmed a varying number of bars after it happened,
  and a label's `offset:` is a constant (#78). The script alerts with the turn's name instead.
- **Source.** The percentage filter is Arthur A. Merrill's, from *Filtered Waves: Basic Theory*
  (1977).
