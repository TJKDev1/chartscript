# ChartScript

A scripting language for chart indicators, alerts and trading strategies. A script runs once per
bar and compiles to a node in [AChartEngine](https://github.com/TJKDev1/achartengine)'s dataflow
graph, so it runs sandboxed and gives the same results on every replay. It's made for AChart, and
other apps on the engine can embed it.

```chartscript
chartscript 1
indicator "RSI signal" in pane

input length = 14 from 2 to 200 "Length"
let r = rsi(close, length)

plot(r, "RSI")
when crossover(r, 30) {
    alert("RSI back above 30")
}
```

> **Status:** in development. The `chartscript` crate compiles and runs indicators and strategies:
> what they plot, and the alerts and orders of `when`. Some things don't run yet: a list that's
> copied, chosen by an `if`, passed to a function or given by one, `+` on text, names and lists that
> hold text, text with a `{…}` anywhere but in an alert's message, other timeframes and markets,
> drawings such as `label`, libraries and some of the built-in functions. A script that uses one
> gets an error that names it.

- [docs/LANGUAGE.md](docs/LANGUAGE.md): the language, and why it works the way it does
- [docs/GRAMMAR.md](docs/GRAMMAR.md): the syntax, token by token
- [docs/BUILTINS.md](docs/BUILTINS.md): every built-in function and variable
- [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md): the rules for code here, which are strict on
  purpose ([ADR 0001](docs/adr/0001-strict-rules.md))

## License

Licensed under either of [Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT), at your
option.

Some of the maths in `chartscript-maths` is ported from [CORE-MATH](https://core-math.gitlabpages.inria.fr/),
which is under the MIT licence only, with
[its own copyright](crates/chartscript-maths/LICENSE-CORE-MATH).
