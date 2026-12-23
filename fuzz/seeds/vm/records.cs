chartscript 1
indicator "records"
state p = record(price: 0, up: false, inner: record(x: na, y: 7))
p = record(price: close, up: close > open, inner: record(x: p[1].price, y: hl2))
let q = p[2]
let r = q.inner.y + p.inner.x[1]
let up = p[1].up == q.up
