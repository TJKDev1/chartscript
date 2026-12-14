# Pine corpus

Popular TradingView scripts, written again in ChartScript, to show what the language can do and how
it reads. Each file has the script, what it tests, and the gaps it ran into. There's no compiler yet,
so the scripts are checked by reading them against the language docs.

## How these are written

The corpus keeps no Pine code. Most of the scripts below state no licence, which leaves their code
all rights reserved, and others are MPL-2.0 or non-commercial. Each ChartScript version is written
from the indicator's published idea and formula, which anyone may use, and not translated from the
Pine source. The table credits each script that made the indicator popular, and the files from
the second batch on name the published sources of their formulas where there are any.

To check numbers once a compiler exists, compare against values exported from a chart. Don't commit
exported market data unless its licence allows it.

## The scripts

| File | Indicator | Popular script | Author | Licence stated |
|---|---|---|---|---|
| [supertrend.md](supertrend.md) | Supertrend | [SuperTrend](https://www.tradingview.com/script/r6dAP7yi/) | KivancOzbilgic | None |
| [squeeze-momentum.md](squeeze-momentum.md) | John Carter's TTM Squeeze | [Squeeze Momentum Indicator](https://www.tradingview.com/script/nqQ1DT5a-Squeeze-Momentum-Indicator-LazyBear/) | LazyBear | None |
| [wavetrend.md](wavetrend.md) | WaveTrend | [WaveTrend Oscillator](https://www.tradingview.com/script/2KE8wTuF-Indicator-WaveTrend-Oscillator-WT/) | LazyBear | None |
| [ut-bot.md](ut-bot.md) | ATR trailing stop | [UT Bot Alerts](https://www.tradingview.com/script/n8ss8BID-UT-Bot-Alerts/), after [UT Bot](https://www.tradingview.com/script/whJATyGU-UT-Bot/) by Yo_adriiiiaan | QuantNomad | None |
| [williams-vix-fix.md](williams-vix-fix.md) | Larry Williams' VIX Fix | [CM_Williams_Vix_Fix](https://www.tradingview.com/script/og7JPrRA-CM-Williams-Vix-Fix-Finds-Market-Bottoms/) | ChrisMoody | None |
| [rsi-divergence.md](rsi-divergence.md) | RSI divergence | [RSI Divergence Indicator](https://www.tradingview.com/support/solutions/43000589127-rsi-divergence-indicator/), built into TradingView | TradingView | Not published |
| [qqe-mod.md](qqe-mod.md) | QQE with a Bollinger filter | [QQE MOD](https://www.tradingview.com/script/TpUW4muw-QQE-MOD/) | Mihkel00 | None |
| [zigzag.md](zigzag.md) | Merrill's filtered waves | [ZigZag](https://www.tradingview.com/script/bzIRuGXC-ZigZag/) | TradingView | MPL-2.0 |
| [smart-money-concepts.md](smart-money-concepts.md) | Structure breaks and order blocks | [Smart Money Concepts](https://www.tradingview.com/script/CnB3fSph-Smart-Money-Concepts-SMC-LuxAlgo/) | LuxAlgo | CC BY-NC-SA 4.0 |
| [lorentzian-classification.md](lorentzian-classification.md) | Nearest-neighbour classifier | [Lorentzian Classification](https://www.tradingview.com/script/WhBzgfDu-Machine-Learning-Lorentzian-Classification/) | jdehorty | MPL-2.0 |
| [higher-timeframe-average.md](higher-timeframe-average.md) | Moving average of a higher timeframe | | | |
| [opening-range.md](opening-range.md) | Toby Crabel's opening range breakout | | | |
| [ma-cross-strategy.md](ma-cross-strategy.md) | Moving-average cross, as a strategy | | | |

The last three are common ideas that many scripts implement, with no one script to credit.

## What the first six found

Three reviewers read the scripts: a Pine user, a trader who has never programmed, and a reviewer
checking them against the spec. Each finding became an issue, and each is now settled by a decision
record:

| Finding | Decision |
|---|---|
| `when` fired on every bar its condition held (#64) | [0002](../adr/0002-when-fires-on-the-change.md): it fires on the change |
| `stop = … stop …` looked circular (#65), and history on a name counted as a stateful call (#62) | [0003](../adr/0003-state-reads-before-assignment.md): write `stop[1]` |
| Constants took names like `line` (#66) | [0004](../adr/0004-constants-by-expected-type.md): found by the expected type |
| `na`, history and `==` for other types (#63) | [0005](../adr/0005-values-of-every-type.md) |
| Loops and history in functions (#67) | [0006](../adr/0006-state-and-loops-in-functions.md) |
| Functions returned one value (#69) | [0007](../adr/0007-record-values.md): `record(…)` |
| No `plotshape` (#68) | [0008](../adr/0008-markers.md): `marker` |
| No lines or boxes (#70) | [0009](../adr/0009-lines-and-boxes.md): `segment` and `box` |
| Smaller naming points (#71) | [0010](../adr/0010-naming-from-the-corpus.md) |

`linreg`, `heikin_ashi`, `fade` and `mix` were added to the built-ins (#70). The scripts use
`linreg`, `heikin_ashi` and `fade`.

## What the second batch found

The second batch was checked against the spec as it stood after the first. Each gap it found is an
issue, settled by the decision record next to it where there is one:

| Finding | Issue | Scripts |
|---|---|---|
| Whether an `else if` condition may hold a stateful call | #75, [0021](../adr/0021-stateful-calls-in-else-if.md): it may not | QQE MOD |
| Lists can't drop or replace one item | #76, [0017](../adr/0017-removing-and-replacing-list-items.md): `remove` and `set` | Smart Money Concepts, Lorentzian classification |
| Each drawing statement fires once per bar, in loops and on ticks too | #77, [0018](../adr/0018-drawings-fire-each-time-they-run.md): drawings fire each time they run | ZigZag, Smart Money Concepts |
| A label can't go on a bar a varying number of bars back | #78 | ZigZag, Smart Money Concepts |
| What window built-ins do with a `bars(tf)` field | #79, [0019](../adr/0019-built-ins-on-another-timeframe.md): they step on its bars | Higher-timeframe average |
| No session times, time of day, chart timeframe or date input | #80 | Opening range, MA cross |
| `3R` can't come from an input | #81, [0020](../adr/0020-risk-inputs.md): risk inputs | MA cross |
