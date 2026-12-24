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
