# 0001: Rules for a compiler that reads strangers' scripts

- Status: accepted
- Date: 2026-12-12
- Issue: #1

## Context

ChartScript starts with the engine's rules: its lints, determinism bans, mutation tests and PR
flow (engine ADR 0002, 0003, 0004). The engine's code mostly reads data from plugins that run in
a sandbox. ChartScript's compiler and VM read source text that anyone can write and share, so a
crafted script is the normal case, not an edge case. A script that crashes the compiler, hangs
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
  and, later, in a browser. Lints catch `std::` paths, and CI builds them for `wasm32v1-none` and
  runs their tests as WASM (`scripts/check-no-std.sh`). Tooling crates such as the language
  server are listed there as exceptions, each with a reason.
- **No name hides another.** `shadow_unrelated` and `shadow_same` are denied, as the language
  itself forbids it.
- **Public enums are `#[non_exhaustive]`**, so a new error or syntax node doesn't break embedders.
- **Hostile input.** For any source text and any bars, the compiler and VM return an error rather
  than panic, hang or allocate without bound. Recursion has an explicit depth limit that gives an
  error. A loop whose count a script controls is bounded by fuel or a limit. The parser, the
  checker and the VM each get a fuzz target.
- **The docs are the spec, and tests hold them to it.** A behaviour change updates the doc in the
  same commit. Every rule gets a test for a script that follows it and one that breaks it, citing
  the section (`// LANGUAGE.md §9`). Every `chartscript` block in the docs compiles in a test.
- **Every error is tested by its text.** Each error the user can see has a test that checks its
  full message and span, so wording changes are deliberate.
- **A change to the language needs an ADR.** New syntax, a new rule or a new built-in is a
  decision, recorded here before code.
- **Layering.** `scripts/check-layering.sh` lists what each crate may depend on, and keeps the
  engine's host and runtime crates out of every library crate: ChartScript uses only the engine's
  public plugin SDK.

## Consequences

- Code is slower to write: integer maths needs `checked_*` or `saturating_*`, and conversions need
  `From` or `TryFrom`.
- Fuzz targets and doc-example tests arrive with the parser (#13).
- Dependencies must work without `std`; check them on `wasm32v1-none` before asking to add one.
- The rules here bind tooling crates too, except `no_std`.
