# 0012: Indicator maths in an engine crate that the engine and ChartScript call

- Status: accepted, amended by [ADR 0023](0023-what-an-operation-costs.md) (a window call costs 1, 1
  for each argument and its lengths), and on 2026-12-24 with "The width of bands" below (#148) and
  with how much of a kernel's work a unit covers ("Fuel")
- Date: 2026-12-14
- Issue: #3

## Context

BUILTINS.md §1 promised that `rsi` gives the same values as AChart's `ind.rsi` plugin. Two
implementations of the same indicator drift apart over time: a fix lands in one, or an edge case
such as `na` in the middle of a series is handled two ways. Tests on shared reference values
(#27) catch the drift only where they happen to look.

Today, the engine's `achart-indicators` crate (in `plugins/`, published, MIT OR Apache-2.0; engine
ADR 0030) has SMA and EMA as `achart-core` nodes, and the `sma` and `ema` plugins wrap them. The
lite web build compiles the same crate in, with only those two; any other indicator on a web page
is a plugin, which needs the full engine (engine ADR 0068). The app's `ind.*` plugins (`ind.ma`,
`ind.rsi`, `ind.oscillators` and the rest) are planned for its milestone A2 and don't exist yet.
They will be crates in the app's `plugins/`, which are MIT OR Apache-2.0 (app ADR 0001), so the
GPL-3.0 the issue worried about doesn't reach the indicator code from either side.

The engine and ChartScript compute differently. An engine node gets a whole dataset and its
changes, and writes whole output columns. A script runs once per bar, then again on every tick of
the open bar, and feeds its built-ins values the script computed itself, such as
`sma(rsi(close, 14), 5)`. Those values never exist as a dataset. Whatever the engine and
ChartScript share has to work one bar at a time.

## Options

Where the shared code lives:

1. **Nowhere: two implementations and shared reference tests.** No new crate. Each fix is written
   twice, and the values agree only where the tests look.
2. **Here, in a ChartScript crate.** `achart-indicators` and the lite web build would depend on
   this repo, whose plugin depends on the engine's SDK, so a release would go engine, then
   ChartScript, then the engine again. The engine would also carry a part of a language it doesn't
   otherwise know about.
3. **In the engine's `plugins/`, as a crate with no dependencies on other `achart-*` crates.**
   Engine ADR 0030 already puts market code there and publishes it, and engine ADR 0023 puts code
   in the engine once a second user would otherwise write it again. In this case three users
   would: the lite web build, the app's plugins and ChartScript. ChartScript depends on one more
   engine crate, and a change to the maths is a PR in the engine.
4. **In a repo of its own.** The same as option 3, plus a third repo with its own CI, releases and
   licence files. The engine already publishes `plugins/` crates on their own, so the extra repo
   buys nothing.
5. **The `ind.*` plugins are ChartScript scripts.** They would agree with the built-ins, and "edit
   as script" would open their exact code. The built-ins still need their maths written somewhere,
   so this doesn't answer the question, and every indicator in the app would need the VM, which the
   lite web build doesn't have.

What shape the shared code has:

1. **Functions over whole series**, such as `sma(&[Option<f64>], length) -> Vec<Option<f64>>`.
   They fit a node. A script would call them over all its history on every bar, which costs O(n²)
   over a chart, and would first have to store series it doesn't otherwise keep.
2. **Kernels fed one bar at a time.** Each indicator is a value that takes a bar's inputs and gives
   that bar's output. A script calls it once per bar, and a node loops over its rows.

## Decision

Option 3, with kernels fed one bar at a time.

**The crate.** ChartScript asks the engine for a new crate, `achart-indicator-maths`, in
`plugins/indicator-maths`: `no_std` + `alloc`, following the engine's rules on determinism, and
depending on no other `achart-*` crate. ChartScript's `chartscript-vm` depends on it (ADR 0011), as
do `achart-indicators` and, through that, the engine's `sma` and `ema` plugins, the lite web build
and the app's `ind.*` plugins. Adding it to `chartscript-vm` needs the user's approval, like every
new dependency.

**What ChartScript needs from the engine.** Adding a crate is the engine's decision, so an engine
ADR under [TJKDev1/achartengine#454](https://github.com/TJKDev1/achartengine/issues/454) settles
the crate's interface. This ADR decides that ChartScript's built-ins use the crate, and lists
what they need from it. The engine ADR may choose other names or types as long as each of these
holds. The interface #454 proposes is one trait:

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

- **Ticks without rollback.** `push(x)` returns what `peek(x)` would have returned. The VM calls
  `peek` on each tick of the open bar and `push` in its final pass, so a tick never needs a
  rollback. On a revised closed bar, the VM reruns from the first bar. A tick that passes over a
  complete bar of a `bars(…)` clock works on a copy of that clock's kernels (ADR 0014, "Clocks"),
  so kernels are `Clone`. A final pass that stops, out of fuel or on a runtime error, has pushed
  some kernels and not others, so the script stays stopped until it reruns from the first bar.
- **Numbers.** A number is `Option<f64>`, where `None` is ChartScript's `na` and the engine's
  missing value. How ChartScript stores `na` is outside this interface (ADR 0013). A kernel never
  returns NaN or infinity: a result that isn't finite is `None`, as BUILTINS.md §2 already says for
  results too large for a number.
- **A NaN input counts as missing.** So does an infinite one. This is a new rule, not engine
  ADR 0015's, which gave datasets a validity bitmap so that a gap and a NaN a calculation produced
  stay apart. A kernel can't use that difference: a NaN in a sum or an average makes every later
  value NaN, which is what the engine's EMA does today. Counting it as missing gives `na` on that
  bar and lets a running value carry on, which is BUILTINS.md's "running" rule.
- **Inputs and outputs.** A kernel whose inputs come from the bar takes
  `Bar { open, high, low, close, volume }`, each field an `Option<f64>`. A record result is a
  struct whose field names are those in BUILTINS.md, such as `Macd { macd, signal, hist }`.
  `supertrend`'s `side` is an enum `Side { Flat, Long, Short }`. `vwap` takes a flag that says the
  bar starts a new `anchor` period; the caller works out the periods from the market's session
  calendar. Each kernel is named after its built-in: `Sma`, `Rsi`, `Bbands`, `PivotHigh` and so
  on.
- **Lengths.** `new` takes every length as a `u32`, checks it against the range below, and returns
  `Result<Self, LengthError>`. `LengthError` carries `{ min, max, got }`.
- **Bounded memory.** A kernel reserves all its memory in `new`, so nothing it is fed makes it
  allocate more, and its docs state the most it holds.
- **Stated cost.** Each kernel's docs state the most work a `peek` or `push` does, so the VM's
  tests can check that the fuel a script pays for the call covers it (below).
- **Pinned bits.** The crate's tests pin a hash of each kernel's output over fixed bars, so a
  change of a single bit fails the engine's CI. A commit that changes a hash cites a ChartScript
  issue, because it changes what scripts compute. Such a change is a breaking change of
  `achart-indicator-maths`.

**Lengths.** ChartScript needs every length to run from 1 to a cap, `MAX_LENGTH`, of 10,000. A
kernel holds its window as values of 8 bytes each, so the cap keeps one window at 80
kB, and it is the same as a list's largest capacity. Some kernels hold more than one window:
`pivot_high` keeps `left + right + 1` values, up to 20,001 (160 kB), and `stoch` keeps one for its
range and one each for `k` and `d`. `Hma`'s length starts at 2, because it takes a `Wma` over half
of it. BUILTINS.md §2 states the same ranges for scripts, with the errors.

The checker can't depend on the maths crate (ADR 0011), so `chartscript-check` keeps its own table
of each length's range. A test in `chartscript-vm`, which depends on both, checks that the table
matches `MAX_LENGTH` and each kernel's minimum, which it reads from the `LengthError` of a length
that is too short. The checker and the settings check refuse a bad length before the VM builds a
kernel, so a `LengthError` in the VM means the two disagree, and the VM reports it as an internal
error.

The cap changes the engine's `sma` and `ema` plugins, which take a `period` from 1 to `u32::MAX`
today, so their settings schema changes too. ChartScript proposes a new settings version whose step
clamps `period` to 1 to 10,000 with a linear map (engine ADR 0062): a saved workspace with a longer
period loads with 10,000, and the host reports the change as it reports a value it drops. Keeping
the plugins' range and capping only scripts would need kernels without a cap, and the cap is what
keeps a kernel's memory bounded.

**The width of bands** (added on 2026-12-24, #148). `new` also takes the `mult` of `Bbands` and
`Keltner` and the `factor` of `Supertrend`, once, as it takes the lengths. So scripts pass a constant
for each, and not `na`. TradingView's own versions set them in the settings too. A script that wants a
width that changes from bar to bar works out the bands from `sma` and `stdev`, or `ema` and `atr`, as
BUILTINS.md §8 says and the error suggests. `supertrend` has no such one-line form, because its bands
remember where they were.

**Fuel.** A kernel call can cost far more than one instruction: a `peek` on `sma(close, 10_000)`,
which sums its window afresh to keep its bits (engine #450), is 10,000 additions on every tick.
Browsers don't meter a plugin's fuel (engine ADR 0068), so on a web page the VM's own fuel is all
that bounds it. So a call's fuel has to cover the kernel's work, which for a window kernel grows
with its length. ADR 0014 sets the units: a window call costs 1 plus its lengths, a price fixed with
the language version, and a test checks that a kernel reads at most two values for each unit of the
call (two since 2026-12-24, because `stdev`, `bbands`, `cci` and the pivots read their windows twice).

A script can also hold many kernels, and a stateful call inside a `for` with constant bounds is a
kernel per pass (LANGUAGE.md §9). ADR 0014 counts each kernel's stated memory towards the 32 MiB a
script's storage may use.

**What's in the crate.** `heikin_ashi`, and every built-in in BUILTINS.md §6 to §10 except
`value_when`, which works on values of any type. ChartScript keeps `value_when`, the bar fields,
the maths of §5 and everything after §10. `tr()` is a plain function there,
`true_range(high, low, prev_close)`, not a kernel: the VM passes `close[1]` from the bar's own
history, so `tr()` keeps no state and stays outside the placement rules (BUILTINS.md §2). `atr` and
the kernels built on it use the same function. The engine writes each of the crate's kernels before
ChartScript's C4 milestone needs it. The engine can add kernels ChartScript doesn't have, and
ChartScript gets a built-in only through an issue and ADR here.

**Which text is the specification.** BUILTINS.md stays the specification for every value a
kernel computes: the definition, the kind of `na` handling, and agreement with TradingView. Each
kernel's doc comment points to its section.

**Tests.** The reference values against TradingView (#27) live with the kernels in the engine
crate, so the engine's CI checks the maths. ChartScript's tests check what happens around each
call: the constants it takes, `na` arguments, and short history.

## Consequences

- `rsi` in a script and `ind.rsi` give the same values bit for bit when both are built against the
  same version of `achart-indicator-maths`, because they run the same code. The app's build checks
  that the plugin was built against its own engine version (ADR 0011, TJKDev1/achart-app#42).
- ChartScript's built-in issues (#28 to #32) become small: bind each built-in to its kernel and
  test the call. The kernels are written in the engine.
- A change to the maths takes a PR in the engine and a version bump here. The VM can't patch an
  indicator by itself.
- A running-sum SMA would change the last bits, so it needs an issue here first.
- The engine's EMA changes in one way: today a NaN input turns every later value into NaN. As a
  kernel, NaN counts as missing, and the average carries on after it.
- Scripts now have a largest length, 10,000. No script in the corpus comes near it. The engine's
  `sma` and `ema` plugins get the same cap, with a settings migration.
