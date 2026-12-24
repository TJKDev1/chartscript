chartscript 1
indicator "Whens"
state count = 0
let level = 0
when close > open { alert("Up") }
when close > open on tick {
    level = close
    alert("Up now")
}
when count[1] > 2 on every bar {
    count = 0
    for i in 0..3 { alert("Many {i}, {close / i:4} {close > open}") }
}
when is_closed on every tick { count = count[1] + 1 }
plot(level, "Level")
