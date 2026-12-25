chartscript 1
indicator "lists as values"
input n = 3 from 1 to 9 "N"
fn longest(a, b) {
    if a.size() > b.size() { return a }
    return b
}
fn kept(value, size) {
    state own = list(capacity: size)
    if value > 100 { own.push(record(price: value, tint: up)) }
    return own
}
fn above_open(xs) {
    let out = list(capacity: 4)
    for x in xs { if x.price > open { out.push(x) } }
    return out
}
state seen = list(capacity: n * 2)
seen.push(record(price: close, tint: if close > open then up else na))
let copy = seen
copy.remove(1)
state first = kept(high, n)
first.push(copy.at(0))
let total = 0
for x in longest(above_open(seen), if close > open then copy else first) {
    if total < 1000 { first.set(0, x) }
    total += x.price ?? 0
}
for x in if is_closed then seen else longest(copy, copy) { seen.clear() }
let newest = longest(seen, longest(kept(low, 2), copy)).at(n - 1)
plot(newest.price, "Price", color: newest.tint)
plot((if close > open then seen else first).at(0)[2].price, "Before")
