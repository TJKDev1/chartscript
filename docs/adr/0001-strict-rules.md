# 0001: Rules for a compiler that reads strangers' scripts

- Status: accepted
- Date: 2026-12-12
- Issue: #1

## Context

ChartScript starts with the engine's rules: its lints, determinism bans and mutation tests
(engine `docs/CONTRIBUTING.md`), a `no_std` core (engine ADR 0002), and pull requests with two
reviews for larger changes (engine ADR 0003, 0004). The engine's code mostly reads data from
plugins that run in a sandbox. ChartScript's compiler and VM read source text that anyone can
write and share, so they must expect crafted scripts. A script that crashes the compiler, hangs
it, or grows its memory without limit breaks the app for whoever opened it.

The language also has a written spec (LANGUAGE.md, GRAMMAR.md, BUILTINS.md) that traders and the
AI that writes scripts both read. If the code and the spec disagree, both readers are misled.

Most of the code will be written by AI, so a rule that lives only in prose is easy to break
without anyone noticing.

## Options

1. **The engine's rules as they are.** Strict already, but they don't cover integer overflow on
   input sizes, unbounded recursion, or drift between the docs and the compiler.
2. **The engine's rules, plus rules for hostile input and a tested spec.** More friction per line
   of code, most of it enforced by lints and CI rather than review.

## Decision

Option 2. On top of the engine's rules:

- **No `unsafe`.** `unsafe_code` is `forbid`, so no crate can opt back in.
- **No silent integer overflow or truncation.** `arithmetic_side_effects`, `as_conversions` and
  `integer_division` are denied. Integer maths says whether it is checked, saturating or wrapping.
  Float maths is not affected.
- **`no_std` + `alloc` for the library crates.** The compiler and the VM run inside a WASM plugin
  and, later, in a browser. Lints catch `std::` paths, and CI builds the crates for
  `wasm32v1-none` and runs their tests as WASM (`scripts/check-no-std.sh`). Tooling crates such
  as the language server are listed there as exceptions, each with a reason.
- **No shadowing**, as the language itself forbids it: `shadow_unrelated`, `shadow_same` and
  `shadow_reuse` are denied.
- **Public enums are `#[non_exhaustive]`**, so a new error or syntax node doesn't break embedders.
- **Hostile input.** Invalid scripts give an error, and no source text or bars make the compiler
  or the VM panic, hang or allocate without bound. Recursion has an explicit depth limit. A loop
  whose count a script controls is bounded by fuel or a limit. The parser, the checker and the
  VM each get a fuzz target.
- **The docs are the spec, and tests hold them to it.** A behaviour change updates the doc in the
  same commit. Every rule gets a test for a script that follows it and one that breaks it, citing
  the section. Every `chartscript` block in the docs compiles in a test. Every error is tested by
  its full text, so wording changes are deliberate.
- **A change to the language needs an ADR** in `docs/adr/` before code: new syntax, a new rule or
  a new built-in.
- **Only the engine's public plugin SDK.** `scripts/check-layering.sh` lists, per crate, the
  workspace and engine crates it may depend on, and keeps WASM, async, GPU, window, Python and
  browser runtimes out of every library crate.

`docs/CONTRIBUTING.md` states each rule in full.

## Consequences

- Code is slower to write: integer maths needs `checked_*` or `saturating_*`, and conversions need
  `From` or `TryFrom`.
- Fuzz targets and doc-example tests arrive with the parser (#13).
- Every dependency must work without `std`.
- Tooling crates follow every rule except `no_std`, and turn off the three `std` path lints at
  crate level.
