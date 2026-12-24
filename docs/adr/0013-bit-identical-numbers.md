# 0013: How numbers stay bit-identical

- Status: accepted, amended by [ADR 0022](0022-fixed-places-in-integers.md) (how `{x}`, `{x:n}` and
  `round` work out their digits) and [ADR 0025](0025-one-reader-for-numbers.md)
  (`chartscript-syntax` may depend on `chartscript-maths` too), and on 2026-12-24 with "How sure the
  rounding is" below (#91)
- Date: 2026-12-14
- Issue: #4

## Context

LANGUAGE.md §1 promises that the same script and bars give the same outputs bit for bit. A script
runs natively in the compiler's tests and the language server, and as WASM inside the
`script.chartscript` plugin, on wasmtime today and in a browser later. Three things can make two
machines disagree.

**Maths functions.** IEEE 754 requires `+`, `-`, `*`, `/` and `sqrt` to be correctly rounded, so
every machine gives the same bits for them. It doesn't require that of `log`, `exp` or `pow`, and
platform maths libraries differ in the last bit. Clippy bans the `std` versions (CONTRIBUTING.md),
but nothing said what to use instead. BUILTINS.md §2 pointed at "the engine's deterministic maths",
which doesn't exist: the engine uses the `libm` crate for drawing, and none of its indicators needs
`log` or `exp`.

**NaN bits.** WASM leaves open the sign and payload of a NaN that an operation produces, so two
runtimes can give different NaNs. The engine canonicalises NaN in what crosses its boundary and in
its hash, and leaves NaN bits inside a plugin to the plugin (engine DESIGN §7, engine ADR 0005).

**What `na` is.** LANGUAGE.md §5 says arithmetic with `na` gives `na`, `1 / 0` gives `na`, and every
comparison with `na` is `false`. It didn't say how `na` is stored, or what happens to infinities.

## Options

**How `na` is stored.**

1. **As a NaN.** IEEE arithmetic already does what §5 asks: a NaN in gives a NaN out, and every
   comparison with a NaN is false except `!=`. A number stays 8 bytes, and no operation needs a
   branch for `na`.
2. **As a separate flag,** in an `Option<f64>` or a bitmap. A NaN then needs a meaning of its own,
   which §5 doesn't want, every number grows or gains a bitmap, and every operation checks the flag.

**What happens to infinities.**

1. **Keep them** as ordinary numbers. `1 / 0 > 5` is then `true`, against §5, and printing and the
   engine's columns need a form for them.
2. **Make every result that isn't finite `na`.** One check per operation, and a number is always
   finite or `na`.

**Where `log`, `exp` and `pow` come from.**

1. **`std`.** Differs by platform, and isn't available in `no_std` crates.
2. **`libm` at a pinned version.** A pure-Rust port of musl's functions. It builds for
   `wasm32v1-none` (checked with 0.2.16), and its `exp`, `log` and `pow` have no target-specific
   paths, so it gives the same bits everywhere. But they are accurate to about one unit in the last
   place, not correctly rounded, so `log` would mean "what libm 0.2.16 computes", and an upgrade
   could change a script's output. `libm` is replacing musl's code with correctly rounded ports (its
   `cbrt` already is one), so such an upgrade will come.
3. **`pxfm`,** a pure-Rust crate whose functions are mostly correctly rounded. Version 0.2.1 doesn't
   build for `wasm32v1-none`, because it needs `std`. Its `pow` takes different paths with and
   without hardware fused multiply-add, and its README promises an error below half a unit for
   "most of the methods", not all.
4. **Correctly rounded functions.** Each result is the binary64 number nearest the exact value. The
   definition then needs no library: every correct implementation, in Rust, TypeScript or anything
   else, gives the same bits, and fixing or replacing one can't change an output.
   [CORE-MATH](https://core-math.gitlabpages.inria.fr/) publishes correctly rounded binary64 `exp`,
   `log`, `pow` and the rest of the C maths library under the MIT licence, with the hard-to-round
   inputs to test against. Porting them to safe Rust is real work: its `pow` is about 2,000 lines
   of C.

## Decision

`na` is a NaN, every result that isn't finite becomes `na`, and maths functions are correctly
rounded. Every operation then gives either the exact result or the correctly rounded one, so the
bits of every operator and maths function follow from the language rules alone. A built-in
indicator's bits also depend on its algorithm (Consequences).

### What a number is

A `number` is a finite IEEE 754 binary64 value, or `na`. `na` is a NaN, stored as the canonical NaN
`0x7FF8_0000_0000_0000`. When an operation's result isn't finite, the VM stores the canonical NaN
instead, which turns infinities into `na` and erases whatever NaN bits the platform chose. `+0` and
`-0` compare equal and both print as `0`, so a script can't tell them apart.

Values from the engine follow the same rule: a missing row, a NaN or an infinity in an `f64` column
reads as `na`. An `i64` column reads as the nearest number, which is exact up to 2^53 (about
9 × 10^15). `time` is the engine's timestamp in nanoseconds divided by 1,000,000 and rounded down,
which is always exact.

### Operations

- **`+`, `-`, `*` and `/`** are IEEE binary64 operations, rounded to nearest with ties to even, one
  at a time and in the order written: `a + b + c` is `(a + b) + c`.
- **Exact operations:** negation, `abs`, `floor`, `ceil`, comparisons, `min`, `max`, `clamp` and
  `mod`. `x mod y` has the sign of `x` and is exact: `-7 mod 3` is `-1`, and `x mod 0` is `na`.
  `min` and `max` give `na` if any argument is `na`. Otherwise `min(a, b)` is `a` when `a <= b` and
  `b` if not, `max` is the same with `>=`, and `min(a, b, c)` is `min(min(a, b), c)`.
  `clamp(x, low, high)` is `min(max(x, low), high)`.
- **Correctly rounded:** `sqrt`, `log`, `exp` and `pow` give the binary64 number nearest the exact
  result, ties to even. Any maths function added later, such as trigonometry, must be correctly
  rounded too.
- **`na` first.** A maths function whose argument is `na` gives `na` before it looks at anything
  else. So `pow(na, 0)` and `pow(1, na)` are `na`, where IEEE's `pow` gives 1.
- **`round(x, digits: 0)`** takes the decimal with `digits` places nearest the exact value of `x`,
  halves away from zero, and gives the number nearest that decimal. `round(2.5)` is 3, and
  `round(1.005, 2)` is 1, because the number written `1.005` is slightly below it. A `digits` that
  isn't a whole number from 0 to 20 gives `na`. Twenty places hold every digit that matters of a
  number of 1 or more, and `{x}` prints smaller ones in full.

### The compiler and the VM

- No fused multiply-add, no reassociation, and no algebraic rewriting of number expressions: the
  compiler may not turn `x * 2 / 2` into `x`. Constant folding uses the same functions as the VM, so
  a folded result is the one the VM would compute.
- The supported targets are WASM, x86-64 and AArch64. On all three, Rust gives IEEE binary64 with no
  extra precision and no flushing of tiny numbers to zero. 32-bit x86 without SSE2 isn't supported.
- The VM never looks at a NaN's bits, only at whether a value is a NaN.

### Literals and printing

- A `NUMBER` literal is the binary64 number nearest its decimal value, ties to even. A `%` literal
  is the number nearest a hundredth of its decimal, rounded once: `0.1%` is the number nearest
  0.001. A literal whose value rounds past the largest number is an error:
  `Line 3, column 9: this number is too large; the largest is about 1.8e308`. For a `%` literal the
  value is the hundredth, so `1e309%` is 1e307 and fine, and `1e311%` is too large.
- `{x}` in text prints the shortest decimal that reads back as the same number, in JavaScript's
  format (ECMAScript's `Number::toString`). That's plain digits when `abs(x)` is at least 10^-6 and
  below 10^21 (`0.1`, `14`, `0.000001`), and an exponent otherwise (`1e-7`, `1.5e+21`).
- `{x:2}` prints the decimal with two places nearest the exact value of `x`, halves away from zero,
  in plain digits. At most 20 places, as for `round`: `{x:21}` is an error,
  `Line 4, column 20: a number prints with at most 20 decimals`. A result that rounds to zero prints
  without a sign, so `{-0.001:2}` is `0.00`. `-0` prints as `0`, and `na` as `na`.

### Implementation

**The crate.** The number rules live in a new crate, `chartscript-maths`: the canonical NaN and the
finiteness check, `mod`, `round`, the maths functions, reading literals and printing. It depends on
nothing in this repository. `chartscript-check` folds constants with it, and `chartscript-vm` runs
with it, so a folded result is the VM's by construction. The checker can't call into the VM
(ADR 0011), so the functions can't live there. In `chartscript-check` both could reach them, but
the engine could then only share them by taking in the whole checker. This adds an eighth crate to
ADR 0011's table:

| Crate | What it holds | May depend on |
|---|---|---|
| `chartscript-maths` | The number rules of this ADR | `libm` |

`chartscript-check` and `chartscript-vm` may depend on it. It's `no_std` and has no `achart-*`
dependency, so the engine's `achart-indicator-maths` could use it without the release cycle
ADR 0012 rejected. None of the engine's kernels needs `exp`, `log` or `pow` today, so it doesn't
yet. A kernel that does would use this crate, or any other correctly rounded port, and get
the same bits either way.

**`exp`, `log` and `pow`** are ports of CORE-MATH's binary64 functions to safe Rust. They use only
correctly rounded operations, so they give the same bits with and without hardware fused
multiply-add. Their tests run the hardest of CORE-MATH's hard-to-round inputs on native and WASM
targets (#91). If `libm` later ships correctly rounded versions, switching to them changes no output.

**Fused multiply-add** (added on 2026-12-24, #91). The ports take this step from `libm::fma`, and the
paragraph above isn't quite true for it: in version 0.2.16 it rounds some results the wrong way (#154).
`fma(x, y, 1)` for the numbers with the bits `0x3FF0000002D413CA` and `0x3C9FFFFFFA57D86D` gives
`0x3FF0000000000000`, and the right result is `0x3FF0000000000001`. Which `fma` a build gets can differ too.
With the feature `arch` of `libm`, which any crate in the build can turn on, x86-64 and AArch64 use the
processor's own, and WASM never does.

That changes no result of `exp` and `log` that we know of. Such a result is still no more than a hair over
half a last place off, and the error bounds of the ports have room for that. We compared the ports, with
the software `fma`, to CORE-MATH's C code, with the processor's: the same bits on all its hard inputs and
on 100 million random ones for each function. And on about 22,700 hard results, forcing every step that
could go wrong the other way changed none. No other code may use `libm::fma`: clippy bans it but for the
one place in `src/core_math/` that calls it.

**How sure the rounding is** (added on 2026-12-24, #91). A calculation with more digits settles every
input except one whose exact result lies extremely near the middle between two numbers, so what counts is
how near one can come.

`exp` and `log` take one number, so the hard inputs can be searched for, and CORE-MATH's authors did
that. They list 1.1 million for `exp` and 135,000 for `log`. Its file for `log` says that it should have
every input with 47 or more equal bits after the last place, and its file for `exp` doesn't say how
complete it is. We checked each of them against the exact result, and all are right.

Such an input would still give the same bits on every machine, because each step does.

**`sqrt`, `floor`, `ceil`, `trunc` and `round`.** `core` on Rust 1.97 has none of them for `no_std`
targets. They come from `libm` 0.2.16, which the engine already uses and which builds for
`wasm32v1-none`. They are exact or correctly rounded, so a newer `libm` can't change their results.
`libm` is a new dependency of this repository, so a maintainer approves it before it's added
(CLAUDE.md). The rest of `libm` isn't correctly rounded, so clippy's `disallowed-methods` lists
`libm::{exp, exp2, expm1, log, log2, log10, log1p, pow}` and the trigonometric and hyperbolic
functions, each with a reason that points to ADR 0013 and the ports.

**Printing.** `{x}` takes the shortest digits from `core`'s `{:e}` formatting, which gives the
shortest decimal that reads back as the same number, and lays them out by ECMAScript's rules.
`{x:n}` and `round(x, n)` need the exact decimal value of `x` to `n` places, which `core` doesn't
give with halves away from zero. They use a port of Ryū printf's fixed-precision conversion
(`d2fixed`, U. Adams, "Ryū revisited: printf floating point conversion", OOPSLA 2019), changed to
round exact halves away from zero. `round` then reads the decimal back with `core`'s
`f64::from_str`, which is correctly rounded.

### Outputs

An `na` in an output column becomes a missing row in the engine's validity bitmap (engine
ADR 0015), with the canonical NaN as its placeholder, so a reader that ignores the bitmap still sees
a gap.

## Consequences

- The VM checks every number result for finiteness: one comparison per operation. In return, the
  VM's memory is bit-identical across machines as well as its outputs, so the determinism tests can
  hash it after every bar on native and on WASM and compare.
- A built-in's algorithm, including the order in which it adds things up, is part of its definition:
  `sma` by a running sum and `sma` by adding up the window give different bits. The indicator code
  shared with the `ind.*` plugins (ADR 0012) fixes each algorithm, and changing one changes the
  language, under its version (ADR 0016).
- Porting `exp`, `log` and `pow` is a task of its own (#91), as is each maths function added later.
- Clippy's message for each banned maths function, `std` or `libm`, names ADR 0013 and the
  correctly rounded port to use instead.
- ADR 0011's crates become eight, and `scripts/check-layering.sh` gets `chartscript-maths` when its
  PR creates it.
