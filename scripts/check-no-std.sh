#!/usr/bin/env bash
# Builds every library crate for wasm32v1-none, which ships no `std`, and for the browser target.
# With --wasm-tests it also runs their tests as WASM. A crate, or a dependency of one, that pulls
# in `std` fails here (ADR 0001).
#
# Every workspace crate is a library crate unless it is listed in `std_crates`: tooling such as
# the language server, which runs on a desktop and needs files and a clock. Adding one there needs
# an ADR; say why next to it.
#
# Usage: scripts/check-no-std.sh [--wasm-tests]   (needs cargo and jq; --wasm-tests needs wasmtime)
set -euo pipefail

std_crates=()

meta=$(cargo metadata --format-version 1 --no-deps --locked)
mapfile -t members < <(jq -r '.packages[].name' <<<"$meta" | tr -d '\r' | sort -u)

packages=()
for crate in "${members[@]}"; do
  if [[ " ${std_crates[*]-} " != *" $crate "* ]]; then
    packages+=(-p "$crate")
  fi
done

# With no `-p` flags cargo would check the whole workspace, std crates included.
if [ "${#packages[@]}" -eq 0 ]; then
  echo "no-std: no library crates"
  exit 0
fi

cargo check "${packages[@]}" --target wasm32v1-none --locked
cargo check "${packages[@]}" --target wasm32-unknown-unknown --locked
if [ "${1-}" = --wasm-tests ]; then
  # wasmtime is the runner for this target (.cargo/config.toml). The tests get the stack the
  # plugin is linked with, `PLUGIN_STACK_SIZE` in chartscript-syntax, so the tests at the nesting
  # limit run in the stack the compiler gets (ADR 0015, "Limits"). It goes in RUSTFLAGS, because
  # CI sets that, which would override a `rustflags` in .cargo/config.toml.
  RUSTFLAGS="${RUSTFLAGS-} -C link-arg=-zstack-size=1048576" \
    cargo test "${packages[@]}" --target wasm32-wasip1 --locked
fi
echo "no-std: ok"
