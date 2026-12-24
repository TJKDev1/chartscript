#!/usr/bin/env bash
# Writes the fuzz targets' seed corpus: every `chartscript` block in docs/ and docs/corpus/ except
# docs/corpus/README.md, which the doc-example tests skip too. Each is made a whole script the way
# those tests make it (a version line and a header before a fragment). The seeds go in
# fuzz/corpus/<target>/, which git ignores, so the repo stays small and the seeds follow the docs.
# `cargo fuzz run` adds what it finds to the same folder. `vm` also gets the scripts in fuzz/seeds/vm/.
#
# Usage: bash scripts/fuzz-seeds.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
seeds=$(mktemp -d)
trap 'rm -rf "$seeds"' EXIT

for markdown in "$root"/docs/*.md "$root"/docs/corpus/*.md; do
  [ "$markdown" = "$root/docs/corpus/README.md" ] && continue
  name=$(basename "$markdown" .md)
  awk -v out="$seeds/$name" '
    function finish(  first, header) {
      split(block, words, /[ \t\n]+/)
      first = words[1] == "" ? words[2] : words[1]
      if (block ~ /^chartscript /) header = ""
      else if (first == "indicator" || first == "strategy" || first == "library")
        header = "chartscript 1\n"
      else if (first == "export") header = "chartscript 1\nlibrary \"example\" version 1.0\n"
      else header = "chartscript 1\nindicator \"example\"\n"
      count++
      printf "%s%s", header, block > (out "-" count ".cs")
      close(out "-" count ".cs")
    }
    /^```chartscript[ \t]*$/ && !inside { inside = 1; block = ""; next }
    /^```[ \t]*$/ && inside { inside = 0; finish(); next }
    inside { sub(/[ \t]+$/, ""); block = block $0 "\n" }
  ' "$markdown"
done

for target in parse check vm; do
  mkdir -p "$root/fuzz/corpus/$target"
  cp "$seeds"/*.cs "$root/fuzz/corpus/$target/"
done
# Most of the docs' scripts use what the VM can't run yet, so it has a few of its own that it can.
cp "$root"/fuzz/seeds/vm/*.cs "$root/fuzz/corpus/vm/"
echo "$(find "$seeds" -name '*.cs' | wc -l | tr -d ' ') seeds in fuzz/corpus/{parse,check,vm}"
