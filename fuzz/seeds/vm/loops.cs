chartscript 1
indicator "loops"
input length = 5 "Length"
let src = close + 0
let t = 0
for i in 0..length { t += src[i + 1] ?? 0 }
for i in 0..=2 { for j in i * 0.5..3 { t = max(t, src[j * 2] ?? -1) } }
for i in 0..close * 1_000 { t = t / 2 + i }
