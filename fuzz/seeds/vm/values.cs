chartscript 1
indicator "values"
input way = long "Way"
input fast = true "Fast"
let side = if close > open then way else short
let same = side == way and side[1] != flat
let n = round(sqrt(abs(close)), 2) + floor(low) - ceil(high) + min(open, close, 3)
let m = if fast and not same then n else if n is not na then -n else 1e300 * 1e300
