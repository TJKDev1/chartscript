chartscript 1
indicator "Outputs"
input tint = #7c5cff80 "Colour"
input shape = plus "Shape"
fn pick(is_up, a, b) {
    if is_up { return a }
    return b
}
let is_up = close > open
let chosen = pick(is_up, up, fade(tint, 40%))
state last = up
if is_up { last = down } else { last = fade(last[1], 25%) }
let looped = muted
for i in 0..3 { if i > 1 { looped = chosen } }
let row = record(a: chosen, b: last)
plot(close, "Close", color: row.a, width: 2, kind: if is_up then area else dots, offset: -1)
hline(100, "Line", color: tint, dash: dotted)
marker(is_up, "Marker", shape: shape, at: low, color: mix(last, tint, 30%), text: "M")
fill(open, close, color: row.b[1] ?? looped)
paint_candles(if chosen == last then chosen else na)
paint_background(looped, opacity: 5%)
show("Row", "Number", close, color: looped)
show("Row", "Bool", is_up)
show("Row", "Text", "a \"b\"")
