# Fuzz targets

The targets ADR 0011 asks for, run by `cargo fuzz`. This crate is outside the workspace, because
`cargo fuzz` builds it with its own flags and a nightly toolchain.

| Target | What it checks, on any input |
|--------|------------------------------|
| `parse` | The parser never panics or reports a bug in itself, and parsing is deterministic. The tree prints back to exactly the source, every node's text is its tokens' texts joined, and a node's children and own tokens follow each other inside it with no gap or overlap. |
| `check` | `check` never panics on any tree the parser gives, and a second run gives the same result. It runs name resolution, type checking, the checks of history and `na`, those of where statements and calls go, and those of constants. Each pass keeps its first 100 errors in source order and counts the rest. So does the merged list, which includes the parser's errors and keeps an internal error past the 100. The warnings have a limit of 100 of their own. Every error and warning points into the source and has a message. |

The VM gets its target in the PR that first runs a script (#20): it will compile the checked tree
and run it over a few generated bars, with a fuel limit.

`chartscript.dict` holds the reserved and contextual words, the symbols and the literal forms of
GRAMMAR.md §2, and the inputs GRAMMAR.md §7 recovers from with an error of their own.
The seeds in `corpus/` are made from the docs by `scripts/fuzz-seeds.sh` and aren't committed.
[docs/CONTRIBUTING.md](../docs/CONTRIBUTING.md#fuzzing) has the commands.
