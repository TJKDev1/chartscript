# 0011: Seven crates, and `script.chartscript` lives here

- Status: accepted, amended by [ADR 0013](0013-bit-identical-numbers.md) (an eighth crate,
  `chartscript-maths`) and [ADR 0025](0025-one-reader-for-numbers.md) (`chartscript-syntax` may
  depend on it)
- Date: 2026-12-14
- Issue: #2

## Context

The workspace has one empty crate, `chartscript`. Before the parser (C1) starts, we need to know
which crates the compiler is split into and what each may depend on, because
`scripts/check-layering.sh` holds every crate to a list and adding a crate needs an ADR
(CONTRIBUTING.md, "Crates and dependencies").

Four kinds of code use the compiler, and they need different parts of it:

- The `script.chartscript` plugin compiles a script and runs it as a node (LANGUAGE.md §12). It
  needs everything, and the engine's plugin SDK.
- Other embedders, such as another app on the engine or a backtester, compile and run scripts
  without the SDK.
- Editors need errors, completion and hover (#47) but never run a script. AChart's editor panel is
  a plugin in the app. Other editors talk to a language server over stdio.
- Fuzzing (#13) drives the parser, the checker and the VM one at a time.

The issue also asks where the plugin lives. VISION.md in the app lists `script.chartscript` among
the app's first-party plugins, with the editor, hot reload and "edit as script". When the issue
was written, the licence pointed here: the app is GPL-3.0, and this repo is MIT OR Apache-2.0. App
ADR 0001 has since made every plugin crate in the app MIT OR Apache-2.0 too, so the licence no
longer settles it.

## Options

For the crates:

1. **One crate.** Fewest manifests. Nothing stops the checker from calling into the VM, and the
   editor panel and the language server compile the VM they never use.
2. **The split the issue proposed:** `chartscript-syntax`, `chartscript-check`, `chartscript-vm`,
   `chartscript-builtins` and `chartscript`. The builtins crate was there to share indicator code
   with the `ind.*` plugins. [ADR 0012](0012-indicator-maths-in-the-engine.md) moves that code to
   the engine. What remains of the built-ins is their signatures, which the checker needs, and the
   glue from the VM's values to the engine's maths, which only the VM needs. A crate between the
   two would hold a list of names and little else.
3. **Split by layer and by user:** the syntax, the checker and the VM in layers, a crate for
   embedders, and separate crates for editor features, the language server and the plugin. Seven
   crates, and the layering check keeps each to what its users need.

For the plugin:

1. **Here.** The code that maps a script onto a node sits in the same repo as LANGUAGE.md §12,
   which specifies that mapping, so a change to either lands in one PR. Another app on the engine
   gets ChartScript as a plugin without writing the mapping again, which is the test engine
   ADR 0023 uses for where code goes. The cost is the engine's plugin ABI. A plugin built for one
   `ABI_VERSION` doesn't load in a host of another, and the engine raises it often before its v0.1
   (it is 11 today). If the app bundled only released files, every ABI bump the app takes would
   wait for a ChartScript release built against it.
2. **In the app.** The app builds it beside its other plugins and takes each ABI bump in one PR.
   Every change to §12 becomes a PR here and another one there, and a second app on the engine
   writes its own plugin.

## Decision

Option 3 for the crates, and the plugin lives here.

| Crate | What it holds | May depend on |
|---|---|---|
| `chartscript-syntax` | Tokens, the lexer, the parser, the syntax tree, spans and syntax errors | Nothing |
| `chartscript-check` | Names and scopes, types, constants, series and `na`, the rules of GRAMMAR.md §5, and the signature of every built-in with its hover text and the range of each length (ADR 0012). It turns a syntax tree into a checked script, or errors and warnings | `chartscript-syntax` |
| `chartscript-vm` | Bytecode, the compiler from a checked script to bytecode, and the VM: per-bar runs, state and rollback, fuel, lists, effects and the built-ins at run time | `chartscript-syntax`, `chartscript-check`, `achart-indicator-maths` (ADR 0012) |
| `chartscript` | The API embedders use: compile a script's text and run the result on bars. Its `Error` enum wraps the errors of the three crates above | `chartscript-syntax`, `chartscript-check`, `chartscript-vm` |
| `chartscript-ide` | Editor features on a script's text: errors, completion, hover and go to definition (#47), and formatting (#48) | `chartscript-syntax`, `chartscript-check` |
| `chartscript-lsp` | The language server: `chartscript-ide` over the Language Server Protocol on stdio. A binary | `chartscript-ide` |
| `chartscript-plugin` | The `script.chartscript` plugin: a `cdylib` that builds a node from a script with `achart-sdk` | `chartscript`, `achart-sdk` |

Every crate lives in `crates/` under its own name. Each crate has its own error enum
(CONTRIBUTING.md), and a span from `chartscript-syntax` gives every error its line and column. The
crate that exists today, `chartscript`, becomes the crate for embedders.

**`std`.** The first five crates in the table are library crates, `chartscript-ide` among them, so
they are `no_std` + `alloc` as the rules require of every library crate here (ADR 0001). Two crates
go in the `std_crates` list of `scripts/check-no-std.sh`, each with this ADR as the reason:

- `chartscript-lsp` reads stdin and writes stdout. It turns off the lints that ban `std` paths, as
  CONTRIBUTING.md says for tooling crates.
- `chartscript-plugin` is a `cdylib` that gets `std` through `achart-sdk`, which isn't `no_std`, so
  it can't build for `wasm32v1-none`. Its own code still uses `core` and `alloc`, so it keeps those
  lints on. CI checks it the way the engine checks its plugins:
  `cargo clippy -p chartscript-plugin --target wasm32-unknown-unknown --locked -- -D warnings`.

**Forbidden dependencies.** All seven crates get the list the layering check holds the library
crates to: no WASM, async, GPU, window or Python runtime and no browser bindings, even indirectly.
The language server handles one message at a time on stdio, so it needs no async runtime such as
`tokio`. The plugin is a WASM guest, and `achart-sdk` pulls in none of the list.

**The plugin.** `chartscript-plugin` builds `script.chartscript.wasm` with the plugin id
`script.chartscript`. It sets `publish = false`, as the engine's plugin crates do, because a plugin
ships as a `.wasm` file. Each release of this repo builds it for `wasm32-unknown-unknown` and
attaches the file and its SHA-256 to the GitHub release. The release notes name the engine version
and the `ABI_VERSION` it was built against (#87).

Until the engine's v0.1 fixes the plugin ABI, the app doesn't wait for releases. It builds
`chartscript-plugin` from a pinned ChartScript commit against its own engine, so an ABI bump needs
no ChartScript release, and a ChartScript commit only when the SDK's API changed. From the engine's
v0.1 on, the app pins a release and its hash in the list of plugins it bundles, as another app on
the engine does. Either way, the app's build checks that the plugin was built against the app's own
engine version, because ADR 0012's promise that a script and an `ind.*` plugin agree bit for bit
holds only then (TJKDev1/achart-app#42).

**What stays in the app.** The editor panel, "edit as script" on a built-in indicator, and AI help
decide how AChart looks and works, so they stay in the app. The editor panel is a plugin of its
own that depends on `chartscript-ide` to show errors and completion as the user types.

**Fuzzing and the test harness.** The fuzz targets live in `fuzz/`, which the workspace's
`exclude` leaves out because `cargo fuzz` builds it with its own flags. There is one target each
for the parser, the checker and the VM. The test harness that runs a script over a CSV of bars
(#26) is test code in `chartscript`'s `tests/`, not a crate.

## Consequences

- Each crate's PR adds its line to `scripts/check-layering.sh`, copied from the table above, and
  the check rejects any other dependency. The checker can't reach the VM, and nothing but the
  plugin can reach the plugin SDK.
- The PR that creates `chartscript-plugin` adds it to `std_crates` and its clippy step to CI, the
  command CONTRIBUTING.md already lists (#33).
- The checker can't depend on the engine's maths, so it keeps its own copy of the length ranges. A
  test in `chartscript-vm` keeps the two equal (ADR 0012).
- The editor panel and the language server build without the VM or the engine's maths.
- Releases here also build the plugin, so the release work (#51) covers a `.wasm` file as well as
  the crates (#87).
- The app no longer keeps the code of `script.chartscript`. It builds the plugin from a pinned
  commit until the engine's v0.1, then bundles the file from a ChartScript release
  (TJKDev1/achart-app#42).
- Three dependencies from outside this repo need approval, each when its crate is created: a crate
  for LSP messages in `chartscript-lsp`, `libfuzzer-sys` in `fuzz/`, and `achart-indicator-maths`
  in `chartscript-vm`.
