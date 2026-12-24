chartscript 1
strategy "Orders" on chart, capital: 10_000, fees: 0.05%
input reward = 3R from 1R to 10R "Target"
let moved = close - close[1]
when moved > 0 and position.side != long {
    enter(long, size: 25%, stop: abs(moved) * 2, take: reward)
}
when equity < equity[1] on tick {
    for i in 0..3 { exit(all, size: 50%) }
    cancel()
}
when position[1].size > 2 on every bar { enter(short, size: 1, limit: high, trail: 1%) }
plot(position.pnl, "Profit")
