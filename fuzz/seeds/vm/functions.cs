chartscript 1
indicator "functions"
fn smooth(src, length) {
    state value = na
    value = (value[1] ?? src) + (src - (value[1] ?? src)) / length
    return value
}
fn later(src, on_up) {
    if on_up { return src }
    for i in 0..3 { if src[i] > src { return i } }
    return -src
}
let a = smooth(close, 3) - smooth(high, 9)
let b = later(a, close > open)
let t = 0
for i in 1..=4 { t += smooth(close + i, i) }
