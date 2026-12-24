chartscript 1
indicator "Indicators"
input length = 3 from 1 to 100 "Length"
fn smooth(x, n) = sma(ema(x, n), n * 2)
let fast = ema(close, length)
let slow = smooth(close, length)
let strong = rsi(close, length)[1] ?? 50
let total = 0
for i in 0..2 { total += sma(close + i, 2) ?? 0 }
when crossover(fast, slow) and strong > 40 { alert("Up") }
when crossunder(fast, slow) on tick { alert("Down") }
plot(slow + atr(length), "Slow")
plot(total, "Total")
let m = macd(close, fast: 2, slow: length, signal: 3)
let k = stoch(length: length, d: 2)[1].k
let averages = rma(close, length) + wma(close, 2) + vwma(close, 3) + hma(close, length + 1)
let others = cci(length: length) + mfi(length: 3) + roc(close, 1) + stdev(close, length) + tr()
let bands = donchian(length: length)
let wide = bbands(close, length: length, mult: length / 2).upper - keltner(close, length: 3, atr_length: 2).lower
let stop = supertrend(factor: 1, atr_length: length)
let goes_up = stop[1].side == long
let cloud = ichimoku(conversion: 1, base: 2, span_b: length)
let ends = highest(high, length) - lowest(low, 2) + sum(close, 3) + change(close) + linreg(close, length + 1, offset: 1)
let recent = bars_since(cross(close, bands.mid)) + adx(length: 2).plus + heikin_ashi().open
let rises = rising(close, 2)
let falls = falling(m.hist, 1)
let top = pivot_high(high, left: 2, right: 1)
let bottom = pivot_low(low)
plot(cloud.span_a, "Cloud")
let last_cross = value_when(crossover(close, fast), record(price: close, at: bar_index, tint: if close > open then up else down))
let before = value_when(close > open, close, occurrence: length)
plot(last_cross.price ?? before, "Last cross", color: last_cross.tint)
