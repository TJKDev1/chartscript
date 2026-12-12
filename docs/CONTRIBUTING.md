# Contributing to ChartScript

Thanks for helping. The language docs are the spec: [LANGUAGE.md](LANGUAGE.md),
[GRAMMAR.md](GRAMMAR.md) and [BUILTINS.md](BUILTINS.md). Decisions are recorded in
[docs/adr/](adr/README.md). ChartScript follows AChartEngine's
[style guide](https://github.com/TJKDev1/achartengine/blob/main/docs/STYLE.md) for code, comments,
docs and commit messages.

## Setup

```sh
rustup show            # installs the pinned toolchain from rust-toolchain.toml
cargo install --locked lefthook cargo-deny cargo-mutants cargo-shear typos-cli taplo-cli zizmor wasmtime-cli cargo-public-api
rustup toolchain install nightly-2026-11-25 --profile minimal   # cargo-public-api needs rustdoc JSON
lefthook install       # git hooks: fmt on commit, message check, clippy and tests on push
```

## Everyday commands

| What | Command |
|------|---------|
| Format | `cargo fmt --all` |
| Lint (same as CI) | `cargo clippy --workspace --all-targets --all-features -- -D warnings` |
| Test | `cargo test --workspace --all-features` |
| `no_std` build, and tests on WASM | `bash scripts/check-no-std.sh --wasm-tests` (needs `wasmtime` on `PATH`) |
| Docs | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` |
| Dependencies | `cargo deny check`, `cargo shear` |
| Crate layering | `bash scripts/check-layering.sh` |
| Public API snapshots | `bash scripts/public-api.sh` (commit the changed `public-api.txt`) |
| Padding words | `bash scripts/check-prose.sh` |
| Spelling, TOML, workflows | `typos`, `taplo fmt --check`, `zizmor .github/workflows`, `actionlint` |

## Code rules

The lints in the root `Cargo.toml` and `clippy.toml` are stricter than AChartEngine's, and CI
rejects any warning. [ADR 0001](adr/0001-strict-rules.md) says why. In short:

- **No panics in library code.** No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!`,
  `unreachable!`, or indexing that can panic (`v[i]`, `&s[a..b]`). Tests may.
- **No `unsafe`.** It is `forbid`, so no crate can opt in.
- **No silent overflow.** Integer maths uses `checked_*`, `saturating_*` or `wrapping_*`. No `as`
  casts; use `From`, `TryFrom` or a named helper. Integer division is written `div_euclid` or
  `checked_div`.
- **`no_std` + `alloc`.** Library crates import from `core` and `alloc`. Tooling crates that need
  `std` are listed in `scripts/check-no-std.sh` with a reason.
- **No name hides another**, in the compiler as in the language.
- **Every public item has docs.** Functions that can fail have an `# Errors` section.
- **Suppressing a lint** uses `#[expect(lint, reason = "...")]`, never `#[allow]`.
- **No `_ =>` arms on our own enums.** List the variants, so a new one can't slip through.
- **Modules** use `foo.rs` plus `foo/`, never `foo/mod.rs`.
- **Keep it simple.** Pick the clever solution only when the simple one fails a requirement, and
  leave a comment saying why.

### Hostile input

Anyone can write a script and share it, so for any source text and any bars the compiler and the
VM return an error. They never panic, hang or allocate without bound:

- Recursion over the syntax tree carries an explicit depth limit that gives an error.
- A loop whose count the script controls is bounded by fuel or a fixed limit.
- Sizes a script chooses, such as a window length or a list capacity, are checked before anything
  is allocated.

### Determinism

The same script and bars give the same outputs bit for bit on every machine (LANGUAGE.md §1).
Clippy bans the wall clock, `thread::sleep`, `env::var`, the `std` float transcendentals (`sin`,
`exp`, `powf`, `powi`, …) and `std`'s `HashMap`/`HashSet`.

## Changing the language

1. Open an issue, then write an ADR in `docs/adr/` with the options.
2. Update LANGUAGE.md, GRAMMAR.md or BUILTINS.md.
3. Write the code and its tests in the same PR as the docs.

Code that does something the docs don't describe is a bug, even when the behaviour is useful.

## Tests

- Every rule in the docs has a test for a script that follows it and one that breaks it, with a
  comment citing the section (`// LANGUAGE.md §9`).
- Every `chartscript` code block in the docs compiles in a test.
- Every error the user can see has a test that checks its full text and span.
- Every built-in has tests against reference values, including `na` and short history.
- The parser, the checker and the VM each have a fuzz target.
- Unit tests go in a `#[cfg(test)] mod tests` at the bottom of the file. Integration tests go in
  `tests/`.
- CI runs `cargo mutants` on changed code: it breaks the code on purpose and fails if no test
  notices. If a mutant survives, add the missing assertion. Exclude a mutant in
  `.cargo/mutants.toml` only when no test can tell it apart, with a comment saying why.

## Commits and workflow

- **Small changes** go straight to `main`. Every push must pass the pre-push hook and CI.
- **Larger changes** go through a pull request: a new crate or dependency, a language change, a
  public API change, or more than about 300 lines not counting lockfiles and snapshots. The PR
  needs green CI and two reviews by a model or person that did not write it, one for correctness
  and one for readability. Squash-merge with a Conventional Commit title.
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
