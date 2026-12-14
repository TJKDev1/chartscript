# ChartScript: notes for Claude

The scripting language for AChart, public under MIT OR Apache-2.0 (AChartEngine ADR 0023).
**The language docs are the spec:** [docs/LANGUAGE.md](docs/LANGUAGE.md),
[docs/GRAMMAR.md](docs/GRAMMAR.md) and [docs/BUILTINS.md](docs/BUILTINS.md). Read the section
you're implementing first.

The rules are stricter than the engine's, because the compiler reads scripts that strangers write
([ADR 0001](docs/adr/0001-strict-rules.md)). They are in full in
[docs/CONTRIBUTING.md](docs/CONTRIBUTING.md); read it before writing code. The engine's
`CLAUDE.md` and `docs/STYLE.md` (`../achartengine`) apply too, except where this file or
CONTRIBUTING says otherwise: the language docs take the place of the engine's DESIGN.md, and
planning lives in this repo.

## Commands

- Lint: `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- Test: `cargo test --workspace --all-features`
- `no_std` and WASM: `bash scripts/check-no-std.sh --wasm-tests`
- Everything else CI runs: the table in [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md)

The achart workspace's hooks rustfmt each edited file, ask the user before an edit adds a
dependency, and run clippy when Claude stops with `.rs` or `.toml` files changed. Fix what they
report; never silence them. Git hooks (`lefthook install`) check formatting, commit messages and
prose on commit, and run clippy, tests, layering and `no_std` on push.

## The rules that bite most

- Code and the language docs never disagree; a behaviour change updates the doc in the same
  commit. A language change needs an issue and an ADR before code.
- Every rule in the docs gets a passing and a failing test that cites its section. Every error
  gets a test of its full text.
- Valid scripts compile. Invalid ones give an error. No script makes the compiler or the VM
  panic, hang, or allocate without bound. Recursion has a depth limit.
- No `unsafe`, no `as`, no unchecked integer maths, no `HashMap`, no `std` in library crates.
- Use only two engine crates, each where `scripts/check-layering.sh` allows it: the plugin SDK
  `achart-sdk` in `chartscript-plugin`, and `achart-indicator-maths` in `chartscript-vm`
  (ADR 0011, ADR 0012).
- Don't add a dependency without asking first. Check it builds for `wasm32v1-none` before asking.
- Nothing from the private app repo goes in here: no keys, exchange agreements or product plans.

## Workflow

- Conventional Commits; a hook checks them.
- Every change goes through a PR: `main` requires CI's `required` job (engine ADR 0069). Turn on
  auto-merge with `gh pr merge --auto --squash` and move on; don't poll CI with sleep loops. CI
  runs the mutation tests, so run them locally only to fix a mutant it reported. Larger changes
  (a new crate or dependency, a language change, a public API change, more than ~300 lines) also
  need two independent reviews first: `/code-review` and the engine's `/readability-review`
  skill (engine ADR 0003, 0004).
- Planning lives on GitHub (TJKDev1/chartscript): milestones C0–C8 and Vision, issues, and the
  "ChartScript Roadmap" project board. Reference issues in commits (`Closes #N`). File new work as
  issues instead of leaving TODOs.
- Settle the open decisions in milestone C0 before writing code that depends on them. A decision
  is an ADR in `docs/adr/`.
