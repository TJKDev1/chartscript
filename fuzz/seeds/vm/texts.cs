chartscript 1
indicator "texts"
input n = 3 from 1 to 9 "N"
fn row(name, value: number) = record(name: name, shown: "{name}: {value:2}")
fn longer(p: bool, a, b) {
    if p { return "{a}, {b}" }
    return a
}
let trend = if close > open then "up" else "down"
let bar = row("close", close)
let empty = ""
let told = longer(is_closed, bar.shown, "{trend} {close > open}")
for i in 0..n {
    if i mod 2 == 0 { told = "{told} {i}" } else { empty = "{empty}" }
}
let last = bar
last = row(trend, high - low)
let ends = (trend + ", ") + last.name + empty
ends += "!"
if ends == trend or ends != told { ends += ends + "{ends == ends}" }
if bar_index mod 2 == 0 { let odd = "{told}{told}" }
when close > open on every bar {
    alert(told)
    told = "again"
    alert("{last.name}{empty} {last.shown}")
}
when close < open { alert(longer(true, trend, last.name)) }
plot(close, "Close")
