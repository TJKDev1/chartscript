chartscript 1
indicator "history"
let x = close + open * 2
let up = x > x[1]
let back = 1
back = close mod 5
let a = x[back] + (high - low)[2] + x[1][1]
let b = up[back] and is_closed[1] or volume is na
let c = time[1] - bar_index
