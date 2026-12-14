# Moving-average cross strategy

Buy when a fast moving average crosses above a slow one, and sell when it crosses back below. Each
trade has a stop a few ATRs away and a target a multiple of that stop. Shorts are optional; without
them, a cross down only closes the long.

```chartscript
chartscript 1
strategy "MA cross" on chart, capital: 10_000, fees: 0.05%, slippage: 0.02%

input fast    = 20 from 1 to 200 "Fast length"
input slow    = 50 from 2 to 500 "Slow length"
input average = "EMA" from ["SMA", "EMA"] "Average"
input shorts  = false "Trade short too"

group "Risk" {
    input stake      = 25% from 1% to 100% step 1% "Position size"
    input atr_length = 14 from 1 to 100 "ATR length"
    input stop_atrs  = 2.0 from 0.5 to 10 step 0.5 "Stop, in ATRs"
    input reward     = 3.0 from 0.5 to 10 step 0.5 "Target, in stops"
}

// Both kinds run on every bar, because a stateful call can't sit in a branch.
let fast_sma = sma(close, fast)
let fast_ema = ema(close, fast)
let slow_sma = sma(close, slow)
let slow_ema = ema(close, slow)
let fast_line = if average == "SMA" then fast_sma else fast_ema
let slow_line = if average == "SMA" then slow_sma else slow_ema
let stop_distance = atr(atr_length) * stop_atrs

when crossover(fast_line, slow_line) {
    enter(long, size: stake, stop: stop_distance, take: stop_distance * reward)
}
when crossunder(fast_line, slow_line) {
    if shorts {
        enter(short, size: stake, stop: stop_distance, take: stop_distance * reward)
    } else {
        exit(long)
    }
}

plot(fast_line, "Fast", color: accent)
plot(slow_line, "Slow", color: warning, width: 2)
fill(fast_line, slow_line, color: if fast_line > slow_line then up else down)
show("Strategy", "Position",
    if position.side == long then "Long" else if position.side == short then "Short" else "Flat")
show("Strategy", "Open P&L", position.pnl, color: if position.pnl >= 0 then up else down)
show("Strategy", "Equity", equity)
```

## What it tests

- The `strategy` header with capital, fees and slippage (LANGUAGE.md §2).
- `enter` with a fraction of equity from an input, and stop and target distances from the ATR, and
  `exit` (BUILTINS.md §14).
- `enter(short)` while long, which closes the long first, behind an `if` inside a `when`.
- `position` and `equity` in readouts (BUILTINS.md §15), with the side turned into text, since
  `show` takes numbers, text and bools.
- Four averages that all run on every bar, chosen by a text input.

## Notes

- **The target can't be written `3R` from an input.** `R` is only allowed in `take:` and `trail:`,
  and an input takes its type from its default, so `input reward = 3R` is an error (#81). Here
  `stop_distance * reward` gives the same order, because the stop is a distance.
- **No date window.** Pine strategies often limit a backtest to a range of dates. There's no date
  input yet (#80).
- `when` waits for the bar to close, so a cross fills at the next bar's open, plus slippage
  (LANGUAGE.md §3).
- The engine runs it on a strategy node against the backtest broker (#42, #43). #44 checks the
  shorter example in LANGUAGE.md §11 against a reference list of trades, and this script would make
  a second test. Live orders need the user's opt-in (#45).
- **Source.** William Brock, Josef Lakonishok and Blake LeBaron, "Simple Technical Trading Rules and
  the Stochastic Properties of Stock Returns", *Journal of Finance* 47(5), 1992, which tested
  moving-average crossing rules of this kind.
