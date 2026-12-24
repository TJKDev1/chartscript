# Tables and test data from CORE-MATH

`exp`, `log` and `pow` in `chartscript-maths` are ported from
[CORE-MATH](https://core-math.gitlabpages.inria.fr/) (ADR 0013). These scripts wrote their tables and
the hard inputs of their tests, so that nobody copies a digit by hand. They need Python 3.12 or later and
nothing else.

Get CORE-MATH at the commit that everything here comes from:

```sh
git clone https://gitlab.inria.fr/core-math/core-math.git
git -C core-math checkout 441f0ee772d5643ff21b223ebdaf320505302694
```

Then, from the root of this repository:

```sh
# crates/chartscript-maths/src/core_math/{exp,log,pow}/*tables.rs
python3 scripts/core-math/tables.py path/to/core-math && cargo fmt --package chartscript-maths

# crates/chartscript-maths/tests/numbers/{exp,log,pow}.txt, which takes a minute or two
python3 scripts/core-math/cases.py path/to/core-math
```

Both give the files as they are in the repository, byte for byte. The results in the test data come from
Python's `decimal`, not from CORE-MATH or from our functions.
