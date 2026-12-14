# Smart Money Concepts: structure and order blocks

Two ideas from "smart money" trading. A **structure break** is a close beyond the last swing high
or low. It's a break of structure (BOS) when it goes the way the trend already went, and a change
of character (CHoCH) when it turns the trend. An **order block** is an opposing candle before the
move that broke structure, kept as a zone price may come back to.

Traders define these terms in different ways, so this file fixes one version of each:

- A swing high or low is a `pivot_high` or `pivot_low` of `length` bars on each side.
- A break needs a close beyond the swing, and each swing can be broken once.
- The trend starts `flat`. Its first break counts as a BOS.
- After a break up, the order block is the down-close bar with the lowest low between the broken
  swing high and the break, searched at most `search` bars back. After a break down, it's the
  up-close bar with the highest high.
- A block is used up when a bar closes beyond its far side. Until then, a bar that trades into it
  is a retest.

```chartscript
chartscript 1
indicator "Structure and order blocks" on chart

input length = 10 from 2 to 50 "Swing length"

group "Order blocks" {
    input search = 100 from 10 to 500 "Bars searched"
    input keep   = 5 from 1 to 20 "Blocks kept per side"
    input extend = 50 from 1 to 500 "Bars drawn ahead"
}

// The last swing high and low, and whether a close has broken them yet.
state top = na
state top_bar = na
state top_broken = false
state bottom = na
state bottom_bar = na
state bottom_broken = false
if pivot_high(high, left: length, right: length) {
    top = high[length]
    top_bar = bar_index - length
    top_broken = false
}
if pivot_low(low, left: length, right: length) {
    bottom = low[length]
    bottom_bar = bar_index - length
    bottom_broken = false
}

let breaks_up = close > top and not top_broken
let breaks_down = close < bottom and not bottom_broken

state trend = flat
let changes = (breaks_up and trend[1] == short) or (breaks_down and trend[1] == long)
if breaks_up {
    top_broken = true
    trend = long
}
if breaks_down {
    bottom_broken = true
    trend = short
}

// Find the order block for a break on this bar.
let block_bar = na
let block_top = na
let block_bottom = na
if breaks_up or breaks_down {
    for i in 1..=search {
        let since_swing = bar_index - i >= (if breaks_up then top_bar else bottom_bar)
        let opposing = if breaks_up then close[i] < open[i] else close[i] > open[i]
        let further = if breaks_up then block_bottom is na or low[i] < block_bottom
            else block_top is na or high[i] > block_top
        if since_swing and opposing and further {
            block_bar = bar_index - i
            block_top = high[i]
            block_bottom = low[i]
        }
    }
}

// Lists can't drop one item (#76), so the blocks still in use are copied out and pushed back.
// Copying twice keeps the newest first.
state bull_blocks = list(capacity: keep)
state bear_blocks = list(capacity: keep)
let bull_left = list(capacity: keep)
let bear_left = list(capacity: keep)
let in_bull_block = false
let in_bear_block = false
for b in bull_blocks {
    if close >= b.bottom {
        bull_left.push(b)
        in_bull_block = in_bull_block or low <= b.top
    }
}
for b in bear_blocks {
    if close <= b.top {
        bear_left.push(b)
        in_bear_block = in_bear_block or high >= b.bottom
    }
}
bull_blocks.clear()
bear_blocks.clear()
for b in bull_left {
    bull_blocks.push(b)
}
for b in bear_left {
    bear_blocks.push(b)
}

let block = record(bar: block_bar, top: block_top, bottom: block_bottom)
if breaks_up and block_bar is not na {
    bull_blocks.push(block)
}
if breaks_down and block_bar is not na {
    bear_blocks.push(block)
}

when breaks_up {
    segment(top_bar, top, bar_index, top, color: up, dash: if changes then dashed else solid)
    label(if changes then "CHoCH" else "BOS", at: top, color: up)
    if block_bar is not na {
        box(block_bar, block_top, bar_index + extend, block_bottom, color: up)
    }
    alert("Structure broke up at {close:2}")
}
when breaks_down {
    segment(bottom_bar, bottom, bar_index, bottom, color: down,
        dash: if changes then dashed else solid)
    label(if changes then "CHoCH" else "BOS", at: bottom, color: down)
    if block_bar is not na {
        box(block_bar, block_top, bar_index + extend, block_bottom, color: down)
    }
    alert("Structure broke down at {close:2}")
}
when in_bull_block {
    alert("Price is back in a bullish order block")
}
when in_bear_block {
    alert("Price is back in a bearish order block")
}
```

Each box is drawn once, `extend` bars ahead, and keeps that length after price uses it up. To end
each block at the current bar instead, the script would redraw every live block on every bar, which
the once-per-bar rule for effects stops (#77):

```chartscript
when bull_blocks.size() > 0 on every bar {
    for b in bull_blocks {
        box(b.bar, b.top, bar_index, b.bottom, color: up, key: "bull {b.bar}")
    }
}
```

## What it tests

- Stateful calls in `if` conditions (`pivot_high`), which run on every bar (LANGUAGE.md §9).
- A loop inside an `if`, reading `open[i]`, `close[i]`, `high[i]` and `low[i]` with `i` bounded by
  an input, so the script keeps `search` bars of history
  ([ADR 0006](../adr/0006-state-and-loops-in-functions.md)).
- Lists of records with a capacity from an input, emptied with `clear` and filled again from a `let`
  list on every bar ([ADR 0007](../adr/0007-record-values.md)).
- `segment`, `label` and `box` in one `when`, the box behind an `if`
  ([ADR 0009](../adr/0009-lines-and-boxes.md)).
- A `dash` chosen by an `if` expression, which is allowed although `dash` has no history
  ([ADR 0005](../adr/0005-values-of-every-type.md)).

## Notes

- **Left out:** internal structure (a second, shorter swing length with its own breaks and blocks),
  equal highs and lows, fair value gaps, premium and discount zones, strong and weak highs, swing
  labels, filtering blocks by ATR, breaks on wicks instead of closes, and levels from higher
  timeframes. Each fits the same pattern of `state`, lists and drawings, and would mostly add
  length.
- **The label sits at the break,** at the right end of the broken level. Centring it on the line
  needs a label placed by bar index (#78).
- **A block older than `search` bars isn't found.** The loop's bound must be a constant, so a swing
  further back than that gets the best candle in the last `search` bars.
- **Source.** The terms come from Michael J. Huddleston's "Inner Circle Trader" teaching, which
  isn't published as a written reference, and LuxAlgo's Smart Money Concepts script made them
  popular on TradingView. The definitions above are this file's own.
