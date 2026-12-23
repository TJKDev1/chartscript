chartscript 1
indicator "state"
state total = 100
total = total[1] + close
state ups = 0
if close > close[1] { ups = ups[1] + 1 } else if close < open { ups = 0 }
let before = total[3] ?? ups[2]
