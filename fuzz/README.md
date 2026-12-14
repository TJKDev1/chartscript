# Fuzz targets

The targets ADR 0011 asks for, run by `cargo fuzz`. This crate is outside the workspace, because
`cargo fuzz` builds it with its own flags and a nightly toolchain.

| Target | What it checks, on any input |
|--------|------------------------------|
| `parse` | The parser never panics or reports a bug in itself. The tree prints back to exactly the source, and parsing that text again gives the same tree. |
| `check` | `chartscript-check` never panics on any tree the parser gives. Its errors are at most 100, in source order and inside the source, each with a message, and a second run gives the same result. It covers name resolution today, and covers type checking (#15) once that is on `main`. |

The VM gets its target in the PR that first runs a script (#20): it will compile the checked tree
and run it over a few generated bars, with a fuel limit.

`chartscript.dict` holds the reserved words, the symbols and the literal forms of GRAMMAR.md §2.
The seeds in `corpus/` are made from the docs by `scripts/fuzz-seeds.sh` and aren't committed.
[docs/CONTRIBUTING.md](../docs/CONTRIBUTING.md#fuzzing) has the commands.
