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
