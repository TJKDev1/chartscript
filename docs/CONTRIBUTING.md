# Contributing to ChartScript

Thanks for helping. The language docs are the spec: [LANGUAGE.md](LANGUAGE.md),
[GRAMMAR.md](GRAMMAR.md) and [BUILTINS.md](BUILTINS.md). Decisions are recorded in
[docs/adr/](adr/README.md). ChartScript follows AChartEngine's
[style guide](https://github.com/TJKDev1/achartengine/blob/main/docs/STYLE.md) for code, comments,
docs and commit messages.

## Setup

You need `jq` and `go` on `PATH` as well.

```sh
rustup show            # installs the pinned toolchain from rust-toolchain.toml
cargo install --locked lefthook cargo-deny cargo-mutants cargo-shear typos-cli taplo-cli zizmor wasmtime-cli cargo-public-api
go install github.com/rhysd/actionlint/cmd/actionlint@v1.7.12
# cargo-public-api needs rustdoc JSON, and cargo-fuzz needs nightly. The same nightly is pinned
# in scripts/public-api.sh and CI.
rustup toolchain install nightly-2026-11-25 --profile minimal
lefthook install       # git hooks: fmt and prose on commit, message check, clippy, tests,
                       # layering and no_std on push
```

## Everyday commands

| What | Command |
|------|---------|
| Format | `cargo fmt --all` |
| Lint (same as CI) | `cargo clippy --workspace --all-targets --all-features -- -D warnings` |
| Test | `cargo test --workspace --all-features` |
| `no_std` build, and tests on WASM | `bash scripts/check-no-std.sh --wasm-tests` (needs `wasmtime` on `PATH`) |
| The plugin, which isn't `no_std` | `cargo clippy -p chartscript-plugin --target wasm32-unknown-unknown --locked -- -D warnings` (once the crate exists) |
| Docs | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` |
| Dependencies | `cargo deny check`, `cargo shear` |
| Crate layering | `bash scripts/check-layering.sh` |
| Public API snapshots | `bash scripts/public-api.sh` (commit the changed `public-api.txt`) |
| Padding words | `bash scripts/check-prose.sh` |
| Spelling, TOML, workflows | `typos`, `taplo fmt --check`, `zizmor .github/workflows`, `actionlint` |
| Mutation tests | `cargo mutants --in-diff <(git diff HEAD)` |

## Code rules

The lints in the root `Cargo.toml` and `clippy.toml` are stricter than AChartEngine's, and CI
rejects any warning. [ADR 0001](adr/0001-strict-rules.md) says why.

- **No panics in library code.** No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`,
  `unreachable!`, or indexing that can panic (`v[i]`, `&s[a..b]`). Tests may use `unwrap`,
  `expect`, `panic!`, indexing, `println!` and `dbg!`; every other lint applies to them too.
- **No `unsafe`.** It is `forbid`, so no crate can opt in.
- **No silent overflow.** Integer maths uses `checked_*`, `saturating_*` or `wrapping_*`. No `as`
  casts; use `From`, `TryFrom` or a named helper. Integer division is `checked_div` or
  `checked_div_euclid`. Float maths is not affected.
- **`no_std` + `alloc`.** Library crates import from `core` and `alloc`. A crate that can't be
  `no_std` is listed in `scripts/check-no-std.sh` with a reason. A tooling crate that needs `std`,
  such as the language server, turns off `clippy::std_instead_of_core`, `std_instead_of_alloc`
  and `alloc_instead_of_core` with a crate-level `#![expect(..., reason = "...")]`. The plugin
  gets `std` through the engine's SDK but keeps those lints, and CI lints it for WASM instead
  ([ADR 0011](adr/0011-crates-and-the-plugin.md)).
- **No name hides another**, in the compiler as in the language: no shadowing, not even
  `let x = x + 1`.
- **Every public item has docs.** Functions that can fail have an `# Errors` section.
- **Errors are typed enums per crate**, never strings.
- **Public enums are `#[non_exhaustive]`**, so adding an error or a syntax node doesn't break
  embedders.
- **Match every variant by name.** No `_ =>` arm that hides a variant we know. Matching another
  crate's `#[non_exhaustive]` enum needs a final `_` after all the named variants.
- **Suppressing a lint** uses `#[expect(lint, reason = "...")]`, never `#[allow]`.
- **Modules** use `foo.rs` plus `foo/`, never `foo/mod.rs`.
- **Keep it simple.** Pick the clever solution only when the simple one fails a requirement, and
  leave a comment saying why.

### Hostile input

Anyone can write a script and share it, so the compiler and the VM expect crafted ones. Valid
scripts compile and run. Invalid ones give an error. No source text and no bars make either
panic, hang or allocate without bound:

- Recursion over the syntax tree carries an explicit depth limit that gives an error.
- A loop whose count the script controls is bounded by fuel or a fixed limit.
- Sizes a script chooses, such as a window length or a list capacity, are checked before anything
  is allocated.
- The parser's and the checker's work grows about in step with the script. Their unit tests count that
  work in steps, not in time, on random scripts and on ones that once took far too long. A new loop
  over what a script makes long, such as its tokens, a function's parameters or a type's fields, has to
  be counted, or the tests can't see it. The top of each crate's `src/work.rs` says how, and where to
  add a script that reaches the loop.

### Determinism

The same script and bars give the same outputs bit for bit on every machine (LANGUAGE.md §1).
Clippy bans the wall clock, `thread::sleep`, `env::var`, the `std` float transcendentals (`sin`,
`exp`, `powf`, `powi`, …) and the `HashMap`/`HashSet` of `std` and `hashbrown`. Numbers print
without locale, in the shortest form that reads back as the same number (LANGUAGE.md §4).

[ADR 0013](adr/0013-bit-identical-numbers.md) has the rules for numbers, and `chartscript-maths`
holds them. Every maths function is exact or correctly rounded, so its result doesn't depend on a
library's version. `exp` and `log` are this repository's ports of CORE-MATH, and `pow` will be one
too (#91). The scripts in [`scripts/core-math/`](../scripts/core-math/README.md) wrote their tables
and test data. `sqrt`, `floor` and `ceil` come from `libm`, and clippy bans the functions in `libm`
that aren't exact or correctly rounded. Its `fma` is one of those, so the ports use this
repository's own.

A result that isn't finite is stored as the one canonical NaN. The compiler never fuses or reorders
float operations, and no code looks at a NaN's bits.

### Crates and dependencies

- A new crate needs an entry in `scripts/check-layering.sh` saying what it may depend on, and that
  choice is an ADR. The check also fails on any engine (`achart-*`) crate a crate isn't allowed.
  ChartScript uses two engine crates, each in one crate of ours: the plugin SDK `achart-sdk` in
  `chartscript-plugin`, and the indicator maths `achart-indicator-maths` in `chartscript-vm`
  ([ADR 0011](adr/0011-crates-and-the-plugin.md),
  [ADR 0012](adr/0012-indicator-maths-in-the-engine.md)).
- Ask before adding a dependency, and check that it builds for `wasm32v1-none` first.
- An engine crate comes from git at a full commit hash, never a branch or a tag, until it's on
  crates.io. `achart-indicator-maths` decides what scripts compute, so its pin only moves in a pull
  request that says which outputs change ([ADR 0016](adr/0016-language-version-line.md)). That request also
  reads the kernels' docs again: how many values each holds, and how many a `peek` or `push` reads.
  `kernels.rs` in `chartscript-vm` has both.

## Changing the language

1. Open an issue, then write an ADR in `docs/adr/` with the options.
2. Update LANGUAGE.md, GRAMMAR.md or BUILTINS.md.
3. Write the code and its tests in the same PR as the docs.

Once version 1 is released (#50), it and every later version never change
([ADR 0016](adr/0016-language-version-line.md)). A change, even one that only adds a built-in, goes
into the next version
([ADR 0016, "In the compiler"](adr/0016-language-version-line.md#in-the-compiler)). In the code, a
keyword gets a `since` version in `KEYWORDS` (`chartscript-syntax`, `token.rs`), a built-in one in
`BUILTINS` (`chartscript-check`, `builtins.rs`), and a changed rule a variant of `Change`
(`chartscript-syntax`, `change.rs`, which has the steps). The first change of a new version also
moves `LanguageVersion::NEWEST` to it, because the docs describe the newest version and their
examples have to compile. Add the change to the version table in LANGUAGE.md §2, and test it under
the new version and the one before it. An engine change that alters a built-in's values is a change
too. A fix that makes the compiler do what the docs already say applies to every version.

Code that does something the docs don't describe is a bug, even when the behaviour is useful.

## Tests

- Every rule in the docs has a test for a script that follows it and one that breaks it, with a
  comment citing the section (`// LANGUAGE.md §9`).
- Every `chartscript` code block in the docs compiles in a test. A block that starts with the
  version line is a whole script, and any other block is a fragment of one.
- Every error the user can see has a line, a column and, where one is likely, the fix, in the
  style of LANGUAGE.md §12. It uses the language's words, never Rust's or the compiler's. A test
  checks its full text and span.
- The indicator built-ins call the engine's `achart-indicator-maths`, whose tests check their values
  against TradingView's ([ADR 0012](adr/0012-indicator-maths-in-the-engine.md)). Our tests check
  each call: its constants, `na` arguments and short history. Every other built-in has tests
  against reference values here.
- To test what a script draws, run it over the bars of a CSV file and compare the result with a text
  file. `crates/chartscript/tests/over_bars/main.rs` says how to add one. Work the values out by
  hand or with other software before you save them, since a wrong one passes just as well.
- The parser, the checker and the VM each have a fuzz target (see "Fuzzing" below).
- Unit tests go in a `#[cfg(test)] mod tests` at the bottom of the file. Integration tests go in
  `tests/`.
- CI runs `cargo mutants` on changed code: it breaks the code on purpose and fails if no test
  notices. If a mutant survives, add the missing assertion. Exclude a mutant in
  `.cargo/mutants.toml` only when no test can tell it apart, with a comment saying why.

### Fuzzing

The targets live in [`fuzz/`](../fuzz/README.md). CI builds them and runs each for a fixed number
of inputs, about a minute's worth, on a change to the parser, the checker, the maths, the VM, the
targets or the docs the seeds come from. To run them for longer:

```sh
cargo install --locked cargo-fuzz@0.13.2   # the version CI uses
bash scripts/fuzz-seeds.sh                 # seeds fuzz/corpus/<target>/ from the docs
cd fuzz
cargo +nightly-2026-11-25 fuzz list
cargo +nightly-2026-11-25 fuzz run parse -- -dict=chartscript.dict -max_total_time=600 -max_len=8192 -timeout=10
```

On macOS, add `-print_funcs=0`: printing new functions calls `atos`, which can stall the run.

A crash or a timeout is a real bug. `cargo fuzz` saves the input in `fuzz/artifacts/<target>/`,
and `cargo +nightly-2026-11-25 fuzz run <target> <file>` replays it. Fix it in the same PR, with
a regression test in the crate's `tests/` that holds the input.

## Commits and workflow

- **Every change** goes through a pull request. `main` requires CI's `required` job, which
  passes when every other job passed or skipped because the change doesn't need it (engine
  ADR 0069). A docs-only change skips the Rust jobs. `gh pr merge --auto --squash` merges the PR
  as soon as CI passes. A job added to CI must be added to the `required` job's `needs` too.
- **Larger changes** also need two reviews before they merge: a new crate or dependency, a
  language change, a public API change, or more than about 300 lines not counting lockfiles and
  snapshots. The reviewers are models or people that did not write the change, one for
  correctness and one for readability.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/):
  `type(scope)!: summary`, where type is one of `feat fix perf refactor docs test build ci chore
  style revert`. Keep the first line at 72 characters or fewer.
- Reference issues in commit bodies (`Closes #12`).

## Planning

Milestones are phases (C0 Foundations, C1 Parser, …), issues are units of work labelled by kind
and area, and the ChartScript Roadmap project board shows what's in progress. Open an issue before
starting anything non-trivial.

## License

Contributions are dual-licensed under MIT OR Apache-2.0 without additional terms or conditions,
as defined in the Apache-2.0 license.
