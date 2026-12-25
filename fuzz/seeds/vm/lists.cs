chartscript 1
indicator "lists"
input n = 3 from 1 to 9 "N"
fn drop_above(level, size) {
    state levels = list(capacity: size)
    levels.push(record(price: level, tint: if level > 100 then up else na))
    let count = levels.size()
    for k in 0..count {
        let i = count - 1 - k
        if levels.at(i).price > close * 1.5 { levels.remove(i) }
    }
    return levels.at(1)
}
state seen = list(capacity: n * 2)
if close > open { seen.push(close) } else { seen.set(1, open) }
if seen.size() == n { seen.remove(close - 1) } else if volume > 150 { seen.clear() }
let total = 0
for x in seen {
    let own = list(capacity: 2)
    own.push(x)
    for y in own { total += y ?? 0 }
}
let kept = drop_above(high, 3)
let before = seen.at(0)[2]
plot(kept.price, "Price", color: kept.tint)
