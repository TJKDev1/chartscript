"""Writes the tables of `exp`, `log` and `pow` from the C sources of CORE-MATH. See README.md."""

import re
import struct
import sys
from pathlib import Path

COMMIT = "441f0ee772d5643ff21b223ebdaf320505302694"
SIBIDANOV = "2022-2026 Alexei Sibidanov <sibid@uvic.ca>."
LOG_AUTHORS = "2022-2026 INRIA and CERN. Authors: Paul Zimmermann and Tom Hubrecht."
HUBRECHT = "2022 CERN. Author: Tom Hubrecht."
POW_AUTHORS = "2022-2025 CERN and Inria. Authors: Tom Hubrecht and Paul Zimmermann."
QINT_AUTHORS = "2022, 2023 CERN and Inria. Authors: Tom Hubrecht and Paul Zimmermann."


def grouped(digits):
    return "0x" + "_".join(digits[i : i + 4] for i in range(0, len(digits), 4))


def double(text):
    """The bits of the C literal `text`."""
    return grouped("%016X" % struct.unpack("<Q", struct.pack("<d", float.fromhex(text)))[0])


def bits_128(value):
    return grouped("%032X" % value)


class Source:
    """A C file, without its comments."""

    def __init__(self, path):
        self.text = re.sub(r"/\*.*?\*/", "", path.read_text(), flags=re.S)

    def body(self, name):
        found = re.search(r"\b%s ?(?:\[\w*\])+ ?= ?\{(.*?)\};" % re.escape(name), self.text, re.S)
        return found[1]

    def numbers(self, name):
        return [part.strip() for part in self.body(name).split(",") if part.strip()]

    def rows(self, name):
        rows = re.findall(r"\{([^{}]*)\}", self.body(name))
        return [[part.strip() for part in row.split(",")] for row in rows]

    def wide(self, name, limbs):
        """The rows of a table of structs, as (128-bit parts, exponent, whether it's below 0)."""
        rows = []
        for row in re.findall(r"\{([^{}]*)\}", self.body(name)):
            field = dict(re.findall(r"\.(\w+) = (-?\w+)", row))
            parts = [int(field[limb], 16) for limb in limbs]
            pairs = [high << 64 | low for high, low in zip(parts[::2], parts[1::2])]
            rows.append((pairs, int(field["ex"]), int(field["sgn"], 16) == 1))
        return rows


def wide(kind, row):
    """A Rust constructor for `row`."""
    parts, exponent, is_negative = row
    if not any(parts):
        return f"{kind}::ZERO"
    assert exponent <= 0 and parts[0] >> 127 == 1, row
    values = [bits_128(part) for part in parts]
    bits = values[0] if kind == "Wide128" else f"[{', '.join(values)}]"
    return f"{kind}::{'minus' if is_negative else 'plus'}({-exponent}, {bits})"


def header(what, file, copyright_line):
    return f"""//! The tables of {what}. `scripts/core-math/tables.py` wrote them.
//!
//! Ported from `src/binary64/{file}` of CORE-MATH, commit
//! {COMMIT}.
//! Copyright (c) {copyright_line}
//! MIT licence, see LICENSE-CORE-MATH.
"""


def comment(text):
    return "".join(f"/// {line}\n" for line in text.strip().splitlines())


def table(doc, name, kind, rows):
    lines = "".join(f"    {row},\n" for row in rows)
    return f"\n{comment(doc)}pub(super) const {name}: [{kind}; {len(rows)}] = [\n{lines}];\n"


def first_step(value, doc, name="FIRST_STEP"):
    return f"\n{comment(doc)}pub(super) const {name}: u64 = {value};\n"


def row_of(*values):
    return f"[{', '.join(values)}]"


def exp_tables(sources):
    c = Source(sources / "exp/exp.c")
    swapped = lambda name: [row_of(double(high), double(low)) for low, high in c.rows(name)]
    return (
        header("[`exp`](super::exp())", "exp/exp.c", SIBIDANOV)
        + table(
            """`2^(i/64)` for each `i` below 64: a number and the small number to add to it. CORE-MATH moved some of
the small ones a little, so that fewer inputs need [`EXCEPTIONS`]. In C it's `t0`, with the two swapped.""",
            "COARSE",
            "[u64; 2]",
            swapped("t0"),
        )
        + table(
            "`2^(i/4096)` for each `i` below 64, as in [`COARSE`]. In C it's `t1`.",
            "FINE",
            "[u64; 2]",
            swapped("t1"),
        )
        + table(
            """CORE-MATH's `db`: the inputs its accurate calculation gets wrong in at least one rounding mode, in
increasing order. Four of them matter only in modes we don't use. Each row is the input, and the number
nearest `e^x` before its power of two. CORE-MATH adds a third, which only counts in the other modes.""",
            "EXCEPTIONS",
            "[u64; 2]",
            [row_of(*map(double, row[:2])) for row in c.rows("db")],
        )
    )


def quick_inverses(c, places, doc_first):
    rows = zip(c.numbers("_INVERSE"), c.rows("_LOG_INV"))
    return table(
        f"""For each step of 1/{2**places} from [`FIRST_STEP`] on, the bits of a number `r` near the inverse of what's in the
step, and of the two numbers whose sum is `-ln r`. `r` has {doc_first} bits, so that `r × m - 1` is exact, and
it's 1 on both sides of 1, so that nothing cancels there. In C they're `_INVERSE` and `_LOG_INV`.""",
        "INVERSES",
        "[u64; 3]",
        [row_of(double(inverse), *map(double, logarithm)) for inverse, logarithm in rows],
    )


def log_quick_tables(sources):
    c = Source(sources / "log/log.c")
    return (
        header("the quick calculation of [`log`](super::log())", "log/log.c", LOG_AUTHORS)
        + first_step(362, "The first step of [`INVERSES`]: 362/512 is just below the least `m`.")
        + quick_inverses(c, 9, 10)
    )


def log_accurate_tables(sources):
    c = Source(sources / "log/dint.h")
    limbs = ["hi", "lo"]
    kind = "Wide128"
    # Below the entry 53 is what a smaller `m` would use.
    rows = zip(c.wide("_INVERSE_2", limbs)[53:235], c.wide("_LOG_INV_2", limbs)[53:235])
    return (
        header("the accurate calculation of [`log`](super::log())", "log/dint.h", HUBRECHT)
        + "\nuse super::super::wide128::Wide128;\n"
        + first_step(181, "The first step of [`INVERSES`]: 181/256 is just below the least `m`.")
        + table(
            """For each step of 1/256 from [`FIRST_STEP`] on: a number `r`, and `-ln r`. `r` is the inverse of the step's
start to 64 bits, but 1 for the step that ends at 1, so that nothing cancels just below 1. In C they're the
entries 53 to 234 of `_INVERSE_2` and `_LOG_INV_2`.""",
            "INVERSES",
            "[Wide128; 2]",
            [row_of(wide(kind, inverse), wide(kind, logarithm)) for inverse, logarithm in rows],
        )
        + table(
            """The coefficients of `z^13` down to `z` of a polynomial near `ln (1 + z)`, made by CORE-MATH with Sollya. In C
it's `P_2`.""",
            "POLYNOMIAL",
            kind,
            [wide(kind, row) for row in c.wide("P_2", limbs)],
        )
    )


def pow_quick_tables(sources):
    c = Source(sources / "pow/pow.h")
    pairs = lambda name: [row_of(*map(double, row)) for row in c.rows(name)]
    return (
        header("the quick calculation of [`pow`](super::pow())", "pow/pow.h", POW_AUTHORS)
        + first_step(181, "The first step of [`INVERSES`]: 181/256 is just below the least `m`.")
        + quick_inverses(c, 8, 9)
        + table(
            """`2^(i/64)` for each `i` below 64: a number and the small number to add to it. In C it's `T1`. That's
nearly the table of `exp`, but without its changes.""",
            "COARSE",
            "[u64; 2]",
            pairs("T1"),
        )
        + table(
            "`2^(i/4096)` for each `i` below 64, as in [`COARSE`]. In C it's `T2`.",
            "FINE",
            "[u64; 2]",
            pairs("T2"),
        )
    )


def pow_accurate_tables(sources):
    c = Source(sources / "pow/qint.h")
    limbs = ["hh", "hl", "lh", "ll"]
    kind = "Wide256"
    single = lambda name: [wide(kind, row) for row in c.wide(name, limbs)]
    pairs = lambda a, b: [row_of(*both) for both in zip(single(a), single(b))]
    return (
        header("the accurate calculation of [`pow`](super::pow())", "pow/qint.h", QINT_AUTHORS)
        + "\nuse super::super::wide256::Wide256;\n"
        + first_step(90, "The first step of [`INVERSES`]: 90/128 is just below the least `m`.")
        + table(
            """For each step of 1/128 from [`FIRST_STEP`] on, a number `r` near the inverse of what's in the step, and
`-ln r`. In C they're `_INVERSE_3_1` and `_LOG_INV_3_1`.""",
            "INVERSES",
            "[Wide256; 2]",
            pairs("_INVERSE_3_1", "_LOG_INV_3_1"),
        )
        + first_step(8128, "The first step of [`FINE_INVERSES`].", "FIRST_FINE_STEP")
        + table(
            """For each step of 1/8192 from [`FIRST_FINE_STEP`] on, the same for `m × r`. In C they're `_INVERSE_3_2` and
`_LOG_INV_3_2`.""",
            "FINE_INVERSES",
            "[Wide256; 2]",
            pairs("_INVERSE_3_2", "_LOG_INV_3_2"),
        )
        + table(
            """The coefficients of `z^18` down to `z` of a polynomial near `ln (1 + z)`, made by CORE-MATH with Sollya: off
by less than 2^-268.16 for a `z` below 2^-13 in size. In C it's `P_3`.""",
            "LOGARITHM",
            kind,
            single("P_3"),
        )
        + table("`2^(i/64)` for each `i` below 64. In C it's `T1_3`.", "COARSE", kind, single("T1_3"))
        + table("`2^(i/4096)` for each `i` below 64. In C it's `T2_3`.", "FINE", kind, single("T2_3"))
        + table(
            """The coefficients of `z^14` down to 1 of a polynomial near `e^z`, made by CORE-MATH with Sollya: off by less
than 2^-242.18 for a `z` below 0.00016923 in size. In C it's `Q_3`.""",
            "EXPONENTIAL",
            kind,
            single("Q_3"),
        )
    )


def main():
    sources = Path(sys.argv[1]) / "src/binary64"
    ports = Path(__file__).parents[2] / "crates/chartscript-maths/src/core_math"
    for file, tables in {
        "exp/tables.rs": exp_tables,
        "log/quick_tables.rs": log_quick_tables,
        "log/accurate_tables.rs": log_accurate_tables,
        "pow/quick_tables.rs": pow_quick_tables,
        "pow/accurate_tables.rs": pow_accurate_tables,
    }.items():
        (ports / file).write_text(tables(sources), encoding="utf-8")


if __name__ == "__main__":
    main()
