# Decision records

Each page here records one decision: the problem, the options, what we chose and what follows
from it. The language docs (LANGUAGE.md, GRAMMAR.md, BUILTINS.md) state the current language; a
record explains how a part of it, or of the compiler, was decided. A later record can supersede
an earlier one, and its status line says so.

To record a decision, copy the [template](0000-template.md) to the next free number and add it
below.

- [0001: Rules for a compiler that reads strangers' scripts](0001-strict-rules.md)
- [0002: `when` fires on the bar its condition turns true](0002-when-fires-on-the-change.md)
- [0003: Write `x[1]` to read a `state` before it's assigned](0003-state-reads-before-assignment.md)
- [0004: Built-in constants are found by the type a place expects](0004-constants-by-expected-type.md)
- [0005: History, `na` and equality for every type](0005-values-of-every-type.md)
- [0006: Loops, history and state inside functions](0006-state-and-loops-in-functions.md)
- [0007: Records a script can build](0007-record-values.md)
- [0008: Markers on the bars where a condition holds](0008-markers.md)
- [0009: Lines and boxes](0009-lines-and-boxes.md)
- [0010: Names and small syntax from the corpus reviews](0010-naming-from-the-corpus.md)
- [0011: Seven crates, and `script.chartscript` lives here](0011-crates-and-the-plugin.md)
- [0012: Indicator maths in an engine crate that the engine and ChartScript call](0012-indicator-maths-in-the-engine.md)
- [0013: How numbers stay bit-identical](0013-bit-identical-numbers.md)
- [0014: The VM](0014-the-vm.md)
- [0015: A hand-written parser and a lossless syntax tree](0015-hand-written-parser.md)
- [0016: The first line names the language version](0016-language-version-line.md)
- [0017: Removing and replacing list items](0017-removing-and-replacing-list-items.md)
- [0018: Drawings fire each time they run](0018-drawings-fire-each-time-they-run.md)
- [0019: Built-ins on a `bars(tf)` field step on its bars](0019-built-ins-on-another-timeframe.md)
- [0020: Risk multiples from an input](0020-risk-inputs.md)
- [0021: No stateful calls in an `else if` condition](0021-stateful-calls-in-else-if.md)
- [0022: Fixed places in integer arithmetic](0022-fixed-places-in-integers.md)
- [0023: What an operation costs](0023-what-an-operation-costs.md)
- [0024: How far back an index reads](0024-how-far-back-an-index-reads.md)
- [0025: One reader for numbers](0025-one-reader-for-numbers.md)
- [0026: No stateful calls after an early `return`](0026-stateful-calls-after-an-early-return.md)
- [0027: Which colours a script can make](0027-which-colours-a-script-can-make.md)
