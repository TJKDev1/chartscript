# 0012: Indicator maths in an engine crate both sides call

- Status: accepted
- Date: 2026-12-14
- Issue: #3

## Context

BUILTINS.md §1 promised that `rsi` gives the same values as AChart's `ind.rsi` plugin. Two
implementations of the same indicator drift apart over time: a fix lands in one, or an edge case
such as `na` in the middle of a series is handled two ways. Tests on shared reference values
(#27) catch the drift only where they happen to look.

Today, the engine's `achart-indicators` crate (in `plugins/`, published, MIT OR Apache-2.0; engine
ADR 0030) has SMA and EMA as `achart-core` nodes, and the `sma` and `ema` plugins wrap them. The lite
web build compiles the same crate in, and plans more kinds such as RSI (engine ADR 0068). The app's
`ind.*` plugins (`ind.ma`, `ind.rsi`, `ind.oscillators` and the rest) are planned for its milestone
A2 and don't exist yet. They will be crates in the app's `plugins/`, which are MIT OR Apache-2.0 (app
ADR 0001), so the GPL-3.0 the issue worried about doesn't reach the indicator code from either
side.

The two sides compute differently. An engine node gets a whole dataset and its changes, and writes
whole output columns. A script runs once per bar, then again on every tick of the open bar, and
feeds its built-ins values the script computed itself, such as `sma(rsi(close, 14), 5)`. Those values
never exist as a dataset. Whatever is shared has to work one bar at a time.

## Options

Where the shared code lives:

1. **Nowhere: two implementations and shared reference tests.** No new crate. Each fix is written
   twice, and the values agree only where the tests look.
2. **Here, in a ChartScript crate.** `achart-indicators` and the lite web build would depend on this
   repo, whose plugin depends on the engine's SDK, so a release would go engine, then ChartScript,
   then the engine again. The engine would also carry a part of a language it doesn't otherwise know
   about.
3. **In the engine's `plugins/`, as a crate with no dependencies on other `achart-*` crates.** Engine
   ADR 0030 already puts market code there and publishes it, and engine ADR 0023 puts code in the
   engine once a second user would otherwise write it again: here, the lite web build, the app's
   plugins and ChartScript. ChartScript depends on one more engine crate, and a change to the maths
   is a PR in the engine.
4. **In a repo of its own.** The same as option 3, plus a third repo with its own CI, releases and
   licence files. The engine already publishes `plugins/` crates on their own, so the extra repo
   buys nothing.
5. **The `ind.*` plugins are ChartScript scripts.** They would agree with the built-ins, and "edit as
   script" would open their exact code. The built-ins still need their maths written somewhere, so
   this doesn't answer the question, and every indicator in the app would need the VM, which the
   lite web build doesn't have.

What shape the shared code has:

1. **Functions over whole series**, such as `sma(&[Option<f64>], length) -> Vec<Option<f64>>`. They
   fit a node. A script would call them over all its history on every bar, which costs O(n²) over a
   chart, and would first have to store series it doesn't otherwise keep.
2. **Kernels fed one bar at a time.** Each indicator is a value that takes a bar's inputs and gives
   that bar's output. A script calls it once per bar, and a node loops over its rows.

## Decision

Option 3, with kernels fed one bar at a time.

**The crate.** The engine gets a new crate, `achart-indicator-maths`, in
`plugins/indicator-maths`. It is `no_std` + `alloc`, follows the engine's rules on determinism, and
depends on no other `achart-*` crate. ChartScript's `chartscript-vm` depends on it (ADR 0011), as do
`achart-indicators` and, through that, the engine's `sma` and `ema` plugins, the lite web build and
the app's `ind.*` plugins. Engine issue
[TJKDev1/achartengine#454](https://github.com/TJKDev1/achartengine/issues/454) asks for the crate.
Adding it to `chartscript-vm` needs the user's approval, like every new dependency.

**A kernel.** Every kernel implements one trait:

```rust
/// One indicator, fed one bar at a time.
pub trait Indicator {
    /// A bar's inputs: `Option<f64>` for one series, or a struct for several.
    type Input;
    /// A bar's output: `Option<f64>`, `bool`, or a struct of them.
    type Output;

    /// The output for the next bar if it had these inputs, without changing the kernel.
    fn peek(&self, input: Self::Input) -> Self::Output;

    /// Takes a closed bar's inputs and returns its output.
    fn push(&mut self, input: Self::Input) -> Self::Output;
}
```

- `push(x)` returns what `peek(x)` would have returned. An open bar calls `peek` on every tick, and
  its final pass calls `push`. A kernel's state never needs rolling back.
- A number is `Option<f64>`, where `None` is ChartScript's `na` and the engine's missing value
  (engine ADR 0015). A NaN or infinite input counts as `None`. A kernel never returns NaN or
  infinity: a result that isn't finite is `None`, as BUILTINS.md §2 already says for results too
  large for a number. How ChartScript stores `na` is decided in #4, outside this interface.
- A kernel whose inputs come from the bar takes `Bar { open, high, low, close, volume }`, each field
  an `Option<f64>`. A record result is a struct whose field names are those in BUILTINS.md, such as
  `Macd { macd, signal, hist }`. `supertrend`'s `side` is an enum `Side { Flat, Long, Short }`.
- `vwap` takes a flag that says the bar starts a new `anchor` period. The caller works out the
  periods from the market's session calendar.
- Kernels are `Clone`, so a node can keep a copy at a row it may later have to recompute from.
- Each kernel is named after its built-in: `Sma`, `Rsi`, `Bbands`, `PivotHigh` and so on.

**Lengths.** `new` takes every length as a `u32` and returns `Result<Self, LengthError>`, with
`LengthError::TooShort` and `LengthError::TooLong`. A length is from 1 to `MAX_LENGTH`, 10,000, the
same as a list's largest capacity, so a kernel's window of `f64`s is at most 80 kB. `Hma`'s length
starts at 2, because it takes a `Wma` over half of it. The kernel reserves its window in `new`, so
nothing it is fed makes it allocate more. BUILTINS.md §2 states the same limits for scripts, with
the errors.

**What's in the crate.** `heikin_ashi`, and every built-in in BUILTINS.md §6 to §10 except
`value_when`, which works on values of any type. ChartScript keeps `value_when`, the bar fields,
the maths of §5 and everything after §10. The crate gets a kernel for each before ChartScript's C4
milestone needs it. The engine can add kernels ChartScript doesn't have, and ChartScript gets a
built-in only through an issue and ADR here.

**Which text is the specification.** BUILTINS.md stays the specification for every value a
kernel computes: the definition, the kind of `na` handling, and agreement with TradingView. Each
kernel's doc comment points to its section. A change to a kernel's output, down to the last bit, is
a breaking change of `achart-indicator-maths`. It needs an issue here first, because it changes
what scripts compute.

**Tests.** The reference values against TradingView (#27) live with the kernels in the engine
crate, so the engine's CI checks the maths. ChartScript's tests check what happens around each
call: the constants it takes, `na` arguments, and short history.

## Consequences

- `rsi` in a script, `ind.rsi` and the lite web build's RSI give the same values bit for bit,
  because they run the same code.
- ChartScript's built-in issues (#28 to #32) become small: bind each built-in to its kernel and test
  the call. The kernels are written in the engine.
- A change to the maths takes a PR in the engine and a version bump here. The VM can't patch an
  indicator by itself.
- Engine #431, an SMA that keeps a running sum, changes the SMA's last bits. Under this ADR it needs
  an issue here as well, and BUILTINS.md doesn't change.
- The engine's EMA changes in one way: today a NaN input turns every later value into NaN. As a
  kernel, NaN counts as missing, and the average carries on after it.
- Scripts now have a largest length, 10,000. No script in the corpus comes near it.
