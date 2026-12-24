#!/usr/bin/env bash
# Decides whether a CI run needs the Rust jobs, and what the mutants job compares against.
# Writes three outputs to $GITHUB_OUTPUT:
#
# - `code`: `false` when every file the change touches is documentation that no code reads, and
#   `true` otherwise. A manual run, a new branch, or a base commit the checkout doesn't have runs
#   everything.
# - `base`: the commit to diff against, or empty when there is none (a new branch, or a manual
#   run without one). The mutants job tests the whole workspace when it is empty.
# - `fuzz`: `true` when the change touches what the fuzz job builds or reads: the parser, checker,
#   maths and VM crates, the targets, the docs the seeds come from, the two scripts it runs, the root
#   Cargo.toml, the toolchain or this workflow. A run with nothing to compare against runs it, as
#   it does `code`. An empty diff differs: it leaves `code` true but makes `fuzz` false.
#
# Everything in docs/ except the decision records counts as code: the tests compile every
# `chartscript` block in the language docs, so a change to one can fail a test.
#
# Usage: BASE=<sha> HEAD_SHA=<sha> EVENT=<event name> scripts/ci-changes.sh
set -euo pipefail

docs_only='^(docs/adr/|[^/]+\.md$|LICENSE-[A-Z]+$)'
fuzzed='^(crates/chartscript-(syntax|check|maths|vm)/|fuzz/|docs/([^/]+\.md|corpus/)|scripts/(fuzz-seeds|ci-changes)\.sh$|Cargo\.toml$|rust-toolchain\.toml$|\.github/workflows/ci\.yml$)'
base=
if [ -n "$BASE" ] && [ "$BASE" != 0000000000000000000000000000000000000000 ] \
  && git cat-file -e "$BASE^{commit}" 2>/dev/null; then
  base=$(git rev-parse "$BASE^{commit}")
fi

code=true
fuzz=true
if [ "$EVENT" != workflow_dispatch ] && [ -n "$base" ]; then
  changed=$(git diff --name-only "$base" "$HEAD_SHA")
  if [ -n "$changed" ] && ! grep -qvE "$docs_only" <<<"$changed"; then
    code=false
  fi
  if ! grep -qE "$fuzzed" <<<"$changed"; then
    fuzz=false
  fi
fi

echo "code=$code"
echo "base=$base"
echo "fuzz=$fuzz"
{
  echo "code=$code"
  echo "base=$base"
  echo "fuzz=$fuzz"
} >>"${GITHUB_OUTPUT:-/dev/null}"
