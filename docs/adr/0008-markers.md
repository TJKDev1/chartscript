# 0008: Markers on the bars where a condition holds

- Status: accepted
- Date: 2026-12-13
- Issue: #68

## Context

Pine scripts mark signals with `plotshape` and `plotchar`: one line puts a small shape on every bar
where a condition holds. ChartScript only had `label`, an effect inside `when`, and each label becomes
a drawing the user can edit (BUILTINS.md §14). That's heavy for thousands of small arrows, and it
can't be restyled as one entry in the settings window.

## Options

1. **Labels only.** Every signal needs a `when` block, and charts fill with editable drawings.
2. **A marker output.** `marker(cond, title, …)` at the top level, like `plot`: one settings entry,
   drawn on every bar where `cond` is true.

## Decision

Option 2:

```
marker(cond, title, shape: circle, place: above, at: na, color: accent, text: "", offset: 0)
```

- `shape:` is one of `circle`, `square`, `diamond`, `cross`, `triangle_up`, `triangle_down`,
  `arrow_up` and `arrow_down`.
- `place:` is `above` or `below`: above the bar's high or below its low on the chart, or at the top or
  bottom of a pane.
- `at:` draws the marker at that value instead, which a pane script needs to put it on its own line.
- `text:` is a few characters shown next to the shape.
- `shape` and `place` are new constant types, found by the type a place expects
  ([ADR 0004](0004-constants-by-expected-type.md)).

A marker is an output: only at the top level, with a literal title, drawn over history like a plot.
It fires nothing. Labels stay for the few marks a user might want to move or edit.

## Consequences

- Most signal scripts need no `label` at all, and `when` blocks only send alerts and orders.
- A marker draws on every bar its condition holds, like Pine's `plotshape`. For a mark only where a
  condition starts, the condition says so, as `crossover` already does.
