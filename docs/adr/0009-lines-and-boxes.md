# 0009: Lines and boxes

- Status: accepted
- Date: 2026-12-13
- Issue: #70

## Context

RSI divergence in the corpus (#61) can't draw its divergence lines, and the next batch (ZigZag, Smart
Money Concepts) draws lines between pivots and boxes over order blocks. BUILTINS.md §16 listed both as
not built in yet.

Pine draws them with `line.new` and `box.new`, keeps a handle to each, and moves them later with
`line.set_xy2`. It caps a script at 500 of each.

## Options

1. **Handles, as in Pine.** Every drawing is a value the script keeps and changes. A script can move
   any drawing it made, but the language gains mutable objects, which it has none of so far.
2. **Effects, like `label`.** `segment` and `box` are effects in `when`, placed by bar index and
   value, and never changed afterwards. To move one, a script draws a new one; a key replaces the
   old drawing with the same key.

## Decision

Option 2.

```
segment(from_bar, from, to_bar, to, color: accent, dash: solid, width: 1, key: "")
box(from_bar, top, to_bar, bottom, color: accent, opacity: 15%, key: "")
```

- `from_bar` and `to_bar` are bar indexes (`bar_index` values), at most 500 bars after the current
  bar, so a script can project a line forward.
- A drawing with a non-empty `key:` replaces this script's earlier drawing of the same kind with the
  same key. A zigzag draws its last leg with `key: "leg"` on each bar until the leg is confirmed.
  Then it draws the confirmed leg without a key, and its next `key: "leg"` drawing replaces the old
  one.
- A drawing with an `na` coordinate, or a bar more than 500 ahead, isn't drawn.
- A script keeps at most 500 segments, 500 boxes and 500 labels. Past that, the oldest of that kind
  goes.
- Like labels, segments and boxes are drawn over history, are redrawn when the script runs again, and
  become ordinary drawings when the user edits one.

`line` was already a plot kind, so the function is `segment`.

## Consequences

- Divergences, zigzags, trendlines and order blocks can be drawn.
- The cap keeps memory and redraw cost bounded.
