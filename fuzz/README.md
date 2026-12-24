# Fuzz targets

The targets ADR 0011 asks for, run by `cargo fuzz`. This crate is outside the workspace, because
`cargo fuzz` builds it with its own flags and a nightly toolchain.

| Target | What it checks, on any input |
|--------|------------------------------|
| `parse` | The parser never panics or reports a bug in itself, and parsing is deterministic. The tree prints back to exactly the source, every node's text is its tokens' texts joined, and a node's children and own tokens follow each other inside it with no gap or overlap. |
| `check` | `check` never panics on any tree the parser gives, and a second run gives the same result. It runs name resolution, type checking, the checks of history and `na`, those of where statements and calls go, and those of constants. Each pass keeps its first 100 errors in source order and counts the rest. So does the merged list, which includes the parser's errors and keeps an internal error past the 100. The warnings have a limit of 100 of their own. Every error and warning points into the source and has a message. |
| `vm` | A script the checker takes compiles or gives an error, twice the same, and never reports a bug in the compiler. It then runs on 8 bars or 2,000,000 units of fuel, on prices from the input or made up. No run panics or uses more than its fuel, and two machines hold the same bits and draw the same after each bar, though only one of them also ran while the bar was open. |

`chartscript.dict` holds the reserved and contextual words, the symbols and the literal forms of
GRAMMAR.md §2, and the inputs GRAMMAR.md §7 recovers from with an error of their own.
The seeds in `corpus/` are made from the docs by `scripts/fuzz-seeds.sh` and aren't committed. Most of
the docs' scripts use what the VM can't run yet, so `vm` also starts from the scripts in `seeds/vm/`.
[docs/CONTRIBUTING.md](../docs/CONTRIBUTING.md#fuzzing) has the commands.
