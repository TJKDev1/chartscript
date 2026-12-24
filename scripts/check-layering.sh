#!/usr/bin/env bash
# Checks crate layering: a crate may only depend on the workspace crates and engine (`achart-*`)
# crates listed for it below, so lower layers can never reach up into higher ones. ChartScript
# uses two engine crates, each in one crate of ours: `achart-sdk` in the plugin and
# `achart-indicator-maths` in the VM (ADR 0011, ADR 0012). The library crates also may not pull
# in a WASM, async, GPU, window or Python runtime, directly or through another crate.
# Only normal and build dependencies count; dev-dependencies may reach up for tests.
#
# Every workspace crate must have an entry. When you add a crate, add its line here; the check
# fails until you do, so the layering is decided on purpose rather than by accident.
#
# Usage: scripts/check-layering.sh   (needs cargo and jq)
set -euo pipefail

# crate -> space-separated workspace and engine crates it may depend on.
declare -A allowed=(
  # The crate embedders use. The other crates and their lists are in ADR 0011.
  [chartscript]="chartscript-syntax chartscript-check chartscript-vm"
  # The number rules, shared by the lexer, the checker and the VM; nothing from this repository (ADR 0013).
  [chartscript-maths]=""
  # Tokens, the lexer, the parser and the syntax tree: the bottom layer (ADR 0011). It reads numbers
  # with the maths crate (ADR 0025).
  [chartscript-syntax]="chartscript-maths"
  # Names, types and the rules after parsing; never the VM (ADR 0011). It folds constants with the
  # maths crate, as the VM does (ADR 0013).
  [chartscript-check]="chartscript-syntax chartscript-maths"
  # The compiler from a checked script to bytecode, and the VM (ADR 0011, ADR 0014).
  [chartscript-vm]="chartscript-syntax chartscript-check chartscript-maths achart-indicator-maths"
)

# crate -> space-separated patterns that no crate in its resolved dependency tree may match.
# The engine's own list, plus the browser bindings: a script never touches the page.
library_forbidden="wgpu* winit* wasmtime* wasmi* extism* pyo3* tokio* async-std*"
library_forbidden+=" wasm-bindgen* js-sys web-sys"
declare -A forbidden=(
  [chartscript]="$library_forbidden"
  [chartscript-maths]="$library_forbidden"
  [chartscript-syntax]="$library_forbidden"
  [chartscript-check]="$library_forbidden"
  [chartscript-vm]="$library_forbidden"
)

meta=$(cargo metadata --format-version 1 --no-deps --locked)
# jq on Windows prints CRLF; strip the CR so names compare cleanly.
names() { jq -r "$@" <<<"$meta" | tr -d '\r' | sort -u; }
members=$(names '.packages[].name')

status=0

# Fails if any crate in the normal and build dependency tree of $1 matches a forbidden pattern.
check_tree() {
  local crate=$1 dep pattern patterns tree
  [[ -v "forbidden[$crate]" ]] || return 0
  read -ra patterns <<<"${forbidden[$crate]}"
  # Assigned on its own line so a failing `cargo tree` stops the script instead of looping
  # over nothing.
  tree=$(cargo tree -p "$crate" -e normal,build --prefix none --format '{p}' --locked)
  for dep in $(cut -d' ' -f1 <<<"$tree" | tr -d '\r' | sort -u); do
    for pattern in "${patterns[@]}"; do
      # shellcheck disable=SC2053 # the pattern is meant to glob
      if [[ $dep == $pattern ]]; then
        echo "layering: $crate must not depend on $dep, even indirectly" >&2
        status=1
      fi
    done
  done
}

for crate in $members; do
  if [[ ! -v "allowed[$crate]" ]]; then
    echo "layering: $crate has no entry in scripts/check-layering.sh;" \
      "decide what it may depend on" >&2
    status=1
    continue
  fi
  deps=$(jq -r --arg c "$crate" \
    '.packages[] | select(.name == $c) | .dependencies[] | select(.kind != "dev") | .name' \
    <<<"$meta" | tr -d '\r' | sort -u)
  for dep in $deps; do
    if grep -qx "$dep" <<<"$members" || [[ $dep == achart-* ]]; then
      if [[ " ${allowed[$crate]} " != *" $dep "* ]]; then
        echo "layering: $crate must not depend on $dep (allowed: ${allowed[$crate]:-none})" >&2
        status=1
      fi
    fi
  done
  check_tree "$crate"
done

[ "$status" -eq 0 ] && echo "layering: ok ($(wc -w <<<"$members") crates)"
exit "$status"
