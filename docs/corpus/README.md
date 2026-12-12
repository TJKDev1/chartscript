# Pine corpus

Popular TradingView scripts, written again in ChartScript, to show what the language can do and how
it reads. Each file has the script, what it tests, and the gaps it ran into. There's no compiler yet,
so the scripts are checked by reading them against the language docs.

## How these are written

The corpus keeps no Pine code. Most of the scripts below state no licence, which leaves their code
all rights reserved, and others are MPL-2.0 or non-commercial. Each ChartScript version is written
from the indicator's published idea and formula, which anyone may use, and not translated from the
Pine source. The table credits each script that made the indicator popular.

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

Next, chosen for what they'd test:

| Popular script | Author | Licence stated | Would test |
|---|---|---|---|
| [QQE MOD](https://www.tradingview.com/script/TpUW4muw-QQE-MOD/) | Mihkel00 | None | A smoothed RSI with a trailing band, two series in one pane |
| [ZigZag](https://www.tradingview.com/script/bzIRuGXC-ZigZag/) | TradingView | MPL-2.0 | Lists of pivots, lines between them |
| [Smart Money Concepts](https://www.tradingview.com/script/CnB3fSph-Smart-Money-Concepts-SMC-LuxAlgo/) | LuxAlgo | CC BY-NC-SA 4.0 | Order blocks and gaps: boxes, lists, records |
| [Lorentzian Classification](https://www.tradingview.com/script/WhBzgfDu-Machine-Learning-Lorentzian-Classification/) | jdehorty | MPL-2.0 | Heavy loops over lists, libraries |
| A higher-timeframe average | | | `bars(tf)` |
| An opening range | | | Session times, which aren't built in yet |
| A moving-average cross strategy | | | Strategies (#44) |

## What the first six found

Three reviewers read the scripts: a Pine user, a trader who has never programmed, and a reviewer
checking them against the spec. Their findings are issues:

- Spec bugs: history on a plain name counted as a stateful call (#62, fixed with ADR 0003); `na`,
  history and `==` for types other than numbers (#63); loops and history inside functions (#67).
- Readability decisions, now settled: `when` fires on the change ([ADR 0002](../adr/0002-when-fires-on-the-change.md));
  a `state` read before it's assigned is written `x[1]` ([ADR 0003](../adr/0003-state-reads-before-assignment.md));
  scripts may now use names like `line` ([ADR 0004](../adr/0004-constants-by-expected-type.md)).
- Still open: record literals (#69) and smaller naming questions (#71).
- Missing built-ins: a marker output like Pine's `plotshape` (#68); `linreg`, colour shades, lines
  and Heikin Ashi (#70).

The scripts follow the docs as they are now. When a decision changes the language, the scripts
change with it.
