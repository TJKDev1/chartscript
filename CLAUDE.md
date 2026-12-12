# ChartScript: notes for Claude

The scripting language for AChart, public under MIT OR Apache-2.0 (AChartEngine ADR 0023).
**The language docs are the spec:** [docs/LANGUAGE.md](docs/LANGUAGE.md),
[docs/GRAMMAR.md](docs/GRAMMAR.md) and [docs/BUILTINS.md](docs/BUILTINS.md). Read the section
you're implementing first. The rules are stricter than the engine's on purpose, because the
compiler reads scripts that strangers write ([ADR 0001](docs/adr/0001-strict-rules.md)). The
engine's `docs/STYLE.md` (`../achartengine`) applies to every line of code, comment, doc and
commit message.

## Commands

- Lint: `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- Test: `cargo test --workspace --all-features`
- `no_std` and WASM: `bash scripts/check-no-std.sh --wasm-tests`
- Docs: `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
- Dependencies: `cargo deny check` and `cargo shear`
- Layering: `bash scripts/check-layering.sh`
- Public API: `bash scripts/public-api.sh` rewrites each crate's `public-api.txt`; commit the diff
- Hygiene: `typos`, `taplo fmt --check`, `zizmor .github/workflows`, `bash scripts/check-prose.sh`
- Mutation tests: `cargo mutants --in-diff <(git diff HEAD)`

Hooks: rustfmt runs after every edit, an edit that adds a dependency asks the user first, and a
Stop hook runs clippy when `.rs`/`.toml` files changed. Fix what they report; never silence them.

## Rules

Everything in the engine's `CLAUDE.md` holds here too. On top of it:

**The spec**
- Code and docs never disagree. A behaviour change updates LANGUAGE.md, GRAMMAR.md or BUILTINS.md
  in the same commit. If the docs are wrong or silent, fix the docs first, then the code.
- A change to the language (syntax, a rule, a built-in, a type) needs an issue and an ADR before
  code. Never add a feature the docs don't describe.
- Every rule in the docs has a test for a script that follows it and one that breaks it, with a
  comment citing the section (`// LANGUAGE.md §9`).
- Every `chartscript` code block in the docs compiles in a test.

**Hostile input**
- For any source text and any bars, return an error. Never panic, hang, or allocate without
  bound.
- Recursion carries an explicit depth limit that gives an error. A loop whose count a script
  controls is bounded by fuel or a limit.
- Integer maths says how it overflows: `checked_*`, `saturating_*` or `wrapping_*`. No `as`;
  use `From`, `TryFrom` or a named helper.
- No `unsafe`, anywhere. It is `forbid`.

**Determinism**
- The same script and bars give the same outputs bit for bit on every machine. No clock, sleep,
  environment, `std` float transcendentals or `HashMap`/`HashSet`; clippy.toml bans them.
- Numbers print without locale, in the shortest exact form (LANGUAGE.md §4).

**Errors**
- Every error the user can see has a line, a column and, where one is likely, the fix, in the
  style of LANGUAGE.md §12. It speaks the language's words, never Rust's or the compiler's.
- Each error has a test that checks its full text and span.
- Errors are typed enums per crate, never strings. Public enums are `#[non_exhaustive]`.

**Built-ins**
- Each built-in has tests against reference values, including `na` and short history, and gives
  the same values as the engine's indicator of the same name.

**Crates**
- Library crates are `#![no_std]` + `alloc`. Only crates listed in `scripts/check-no-std.sh`
  (tooling such as the language server) may use `std`, each with a reason.
- A new crate needs an entry in `scripts/check-layering.sh`. What it may depend on is a decision.
- Use only the engine's public API. The layering script keeps its host and runtime crates out.
- Don't add a dependency without asking first. Check it builds for `wasm32v1-none` before asking.
- Nothing from the private app repo goes in here: no keys, exchange agreements or product plans.

## Workflow

- Conventional Commits; a hook checks them. Small changes go straight to `main`. Larger ones (a
  new crate or dependency, a language change, a public API change, more than ~300 lines) go in a
  PR with green CI and an independent `/code-review` and `/readability-review` before a squash
  merge (engine ADR 0003, 0004).
- Planning lives on GitHub (TJKDev1/chartscript): milestones C0–C8 and Vision, issues, and the
  "ChartScript Roadmap" project board. Reference issues in commits (`Closes #N`). File new work as
  issues instead of leaving TODOs.
- Settle the open decisions in milestone C0 before writing code that depends on them.
