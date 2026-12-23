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
   function in LANGUAGE.md §9 reads both, and needs the 10 bars before this one.
2. **Arithmetic on them too,** by working out the least and the most each part can be.
3. **Whatever a compiler can prove,** such as `min(i, 10)` or an `if` around the read. It keeps the
   least memory, and every improvement to the compiler changes what scripts see.

## Decision

Option 2, with these rules. A number is **bounded** when it's one of these:

- a constant (BUILTINS.md §2), whose least and most are its value;
- the variable of a `for` over a range whose start and end are both bounded. Its least is the least
  of the start. Its most is the most of the end, or one less for `..` when the start is always whole
  and the most of the end is a whole number. If that's below its least, as in a loop that never
  runs, its most is its least;
- `a + b`, `a - b`, `a * b` or `-a` of bounded numbers. Its least and most are the smallest and the
  largest result that the ends of `a` and `b` give, each rounded as the script's own arithmetic is;
- a `let` that no statement assigns again and that holds a bounded number, or a parameter that's
  passed one and never assigned.

A bounded number is **always whole** when it's a whole constant, the variable of a loop whose start is
always whole, a `+`, `-` or `*` of numbers that are always whole, or the negative of one. A name that
holds one is too. The least and the most don't say this: in `for i in 0..=2`, the ends of `i * 0.5`
are 0 and 1, and a loop `for j in i * 0.5..3` still reaches 2.5 on the pass where `i` is 1.

Anything else isn't bounded: a call, an `if` expression, a record's field, a name that a statement
assigns again, `/` and `mod` unless both sides are constants, and any of the above whose least or
most would be `na`, because it's past the largest number or made from `na`.

A script keeps history for each name, input or computed value that it reads with `[…]`. The bar's own
fields, such as `close`, cost it nothing, because the engine has them. It keeps as many bars before
this one as the largest index can reach, rounded down, and none if that's below 0. All the fields of
a record that are read with history keep the same number of bars, that of the furthest read. If one
index isn't bounded, it keeps 5,000 bars, or more if a bounded one reads further. A `state` read at
most one bar back needs no ring (ADR 0014).

Each copy of a function works this out with its own arguments, and each copy of an unrolled loop's
body with the number its variable has in it. A read that's in no copy, as in an unrolled loop that
makes no pass, keeps nothing.

## Consequences

- `src[i + 1]` in `for i in 0..length` keeps the `length` bars before this one.
- `src[min(i, 10)]` keeps 5,000 bars. Writing the loop to 10 keeps 10.
- The rules are part of the language version. A later version may bound more.
- The checker doesn't warn about the 5,000 bars yet (#128). When it does, it follows these rules.
