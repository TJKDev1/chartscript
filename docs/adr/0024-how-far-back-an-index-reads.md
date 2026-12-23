# 0024: How far back an index reads

- Status: accepted
- Date: 2026-12-23
- Issue: #19

## Context

[ADR 0006](0006-state-and-loops-in-functions.md) says a script keeps exactly the history it needs
"when every index into a series is bounded by constants, as `src[i]` is in a loop
`for i in 0..length`", and 5,000 bars otherwise, with a warning. It doesn't say which indexes count
as bounded. A script can see the difference: a read further back than the script keeps gives the
empty value, the memory a script may use is limited ([ADR 0014](0014-the-vm.md)), and the warning
shows. Two compilers of one language version must agree on all three, and so must the checker, which
gives the warning, and the compiler, which reserves the memory.

## Options

1. **Constants and loop variables only.** `src[i]` is bounded and `src[i + 1]` isn't. The `rate`
   function in LANGUAGE.md §9 reads both, and "keeps 11 bars".
2. **Arithmetic on them too,** by working out the least and the most each part can be.
3. **Whatever a compiler can prove,** such as `min(i, 10)` or an `if` around the read. It keeps the
   least memory, and every improvement to the compiler changes what scripts see.

## Decision

Option 2, with these rules. A number is **bounded** when it's one of these:

- a constant (BUILTINS.md §2), whose least and most are its value;
- the variable of a `for` over a range whose two bounds are bounded. Its least is the least of the
  start. Its most is the most of the end, or one less for `..` when the least and the most of both
  bounds are whole numbers;
- `a + b`, `a - b`, `a * b` or `-a` of bounded numbers, with the least and the most that the ends
  give;
- a `let` that no statement assigns again and that holds a bounded number, or a parameter that's
  passed one.

Anything else isn't bounded: a call, an `if` expression, a name that a statement assigns again, `/`
and `mod` unless both sides are constants, and a result past the largest number.

A series keeps as many bars as the most of the indexes that read it, rounded down, and none for a
most below 0. If one of them isn't bounded, it keeps 5,000 bars, or more if a bounded one reads
further. Each copy of a function works this out with its own arguments, and each copy of an unrolled
loop's body with the number its variable has in it.

## Consequences

- `src[i + 1]` in `for i in 0..length` keeps `length` bars besides this one, as LANGUAGE.md §9 says.
- `src[min(i, 10)]` keeps 5,000 bars. Writing the loop to 10 keeps 10.
- The rules are part of the language version. A later version may bound more.
- The checker's warning for the 5,000 bars (ADR 0006) follows the same rules, once it's there.
