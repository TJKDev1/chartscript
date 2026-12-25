chartscript 1
indicator "a list that nothing is put in"
fn both(p) = p.a + (p.b.c ?? 2)
fn item() {
    state own = list(capacity: 2)
    return own.at(0)
}
let xs = list(capacity: 2)
let r = xs.at(0)
let x = r.price[1]
let y = if xs.at(1).up then 1 else 2
let z = both(item()) + (value_when(close > open, xs.at(0)).price ?? 1)
for w in xs { x += w.price }
plot(r.price, "Price", color: r.tint)
