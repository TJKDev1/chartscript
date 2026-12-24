"""Writes the hard inputs of `exp` and `log` and their results, for the tests. See README.md.

Each result is worked out with Python's `decimal` to far more digits than a number has, so nothing here depends
on the functions under test, or on CORE-MATH."""

import math
import random
import struct
import sys
from decimal import Decimal, getcontext
from multiprocessing import Pool
from pathlib import Path

COMMIT = "441f0ee772d5643ff21b223ebdaf320505302694"
DIGITS = {"exp": 70, "log": 80}
NA = 0x7FF8000000000000
LEAST_NORMAL = 2.0**-1022


def bits(number):
    return struct.unpack("<Q", struct.pack("<d", number))[0]


def number(value):
    return struct.unpack("<d", struct.pack("<Q", value))[0]


def rounded(exact):
    """The bits of the number nearest `exact`, and how far `exact` is from the middle between two, in last places:
    below 0 if it's below the middle."""
    near = float(exact)
    if math.isinf(near):
        return NA, None
    other = math.nextafter(near, math.inf if exact > Decimal(near) else -math.inf)
    apart = Decimal(math.ulp(near)) if math.isinf(other) else abs(Decimal(other) - Decimal(near))
    distance = Decimal("0.5") - abs(exact - Decimal(near)) / apart
    # Neither function has a result exactly in the middle, so these digits have to tell the side.
    assert distance > Decimal(10) ** -40, exact
    return bits(near), float(-distance if exact > Decimal(near) else distance)


def exp_result(x):
    if math.isnan(x) or x > 800:
        return NA, None
    if x < -800:
        return 0, None
    return rounded(Decimal(x).exp())


def log_result(x):
    if not math.isfinite(x) or x <= 0:
        return NA, None
    if x == 1:
        return 0, None
    return rounded(Decimal(x).ln())


RESULTS = {"exp": exp_result, "log": log_result}


def inputs_in(path):
    """The inputs of a `.wc` file, each once, with the number of its first line."""
    seen = set()
    for line, text in enumerate(path.read_text().splitlines(), 1):
        values = text.split("#")[0].strip()
        if not values:
            continue
        found = (parsed(values),)
        key = tuple(map(bits, found))
        if key not in seen:
            seen.add(key)
            yield line, found


def parsed(text):
    text = text.split()[0]
    return math.nan if "nan" in text.lower() else float.fromhex(text)


def work(job):
    name, inputs = job
    getcontext().prec = DIGITS[name]
    return [(line, values, *RESULTS[name](*values)) for line, values in inputs]


def results_of(name, sources):
    inputs = list(inputs_in(sources / name / f"{name}.wc"))
    jobs = [(name, inputs[at : at + 4000]) for at in range(0, len(inputs), 4000)]
    with Pool() as pool:
        found = [one for part in pool.imap(work, jobs) for one in part]
    finite = [one for one in found if all(map(math.isfinite, one[1]))]
    hard = [one for one in finite if one[3] is not None]
    # By the bits of the inputs too, so that the order doesn't depend on that of the file.
    hard.sort(key=lambda one: (abs(one[3]), [bits(value) for value in one[1]]))
    return finite, hard


def first_of_each(ones, kind, count):
    """The first `count` of `ones` for each value of `kind`, on each side of the middle. An error in a table moves a
    result one way, so only the inputs on one side can show it."""
    seen = {}
    kept = []
    for one in ones:
        value = kind(one[1][0]), one[3] > 0
        seen[value] = seen.get(value, 0) + 1
        if seen[value] <= count:
            kept.append(one)
    return kept


def exp_steps(x):
    """The whole number of steps of ln 2 / 4096 nearest `x`. Its lowest 6 bits are the entry of `FINE` that `exp`
    uses for it, and the 6 above them that of `COARSE`."""
    return round(x * 4096 / math.log(2))


def log_row(x):
    """The row of the accurate table that `log` uses for `x`."""
    m = math.frexp(x)[0] * 2
    return int(m * 128 if m > math.sqrt(2) else m * 256)


def found_near_one(job):
    """Inputs near 1 that the quick calculation of `log` alone would round the wrong way, and is off for by more than
    an eighth of the error it allows for. It has the steps of `cr_log_tiny` in `log.c`, and Python rounds each as
    the C code does."""
    seed, coefficients, bound = job
    getcontext().prec = 45
    numbers = random.Random(seed)
    found = []
    for _ in range(100_000):
        x = 1 + (numbers.random() - 0.5) / 256
        r, rest = quick_near_one(x, coefficients)
        exact = Decimal(x).ln()
        error = abs((Decimal(r) + Decimal(rest) - exact) / Decimal(r))
        if r + rest != float(exact) and error > Decimal(bound) / 8:
            found.append((0, (x,), *log_result(x)))
    return found


def quick_near_one(x, coefficients):
    c2, c3, c4, c5, c6, c7 = coefficients
    r = x - 1
    square = r * r
    high = (c4 + r * c5) + square * (c6 + r * c7)
    polynomial = (c2 + r * c3) + square * high
    return r, square * polynomial


def is_subnormal(result):
    return result & 0x7FF0000000000000 == 0


def exp_groups(sources):
    finite, hard = results_of("exp", sources)
    getcontext().prec = DIGITS["exp"]
    source = (sources / "exp/exp.c").read_text()
    rows = source.split("static const double db[][3] = {")[1].split("};")[0].splitlines()
    exceptions = [(0, (x,), *exp_result(x)) for x in (parsed(row.split("{")[1].split(",")[0]) for row in rows if "{" in row)]
    special = [one for one in finite if one[0] in range(1110925, 1111196) or one[0] >= 1129419]
    underflow = [one for one in finite if one[0] in range(68082, 68096)]
    return [
        ("The inputs that CORE-MATH has a table for", exceptions),
        ("The inputs with a normal result nearest the middle between two numbers", [one for one in hard if not is_subnormal(one[2])][:1000]),
        ("The inputs with a subnormal result nearest the middle", [one for one in hard if is_subnormal(one[2])][:200]),
        ("The 5 inputs nearest the middle on each side of it, for each entry of the table `COARSE`", first_of_each(hard, lambda x: exp_steps(x) >> 6 & 63, 5)),
        ("The 5 inputs nearest the middle on each side of it, for each entry of the table `FINE`", first_of_each(hard, lambda x: exp_steps(x) & 63, 5)),
        ("CORE-MATH's cases for underflow and for code coverage, and its special values", underflow + special),
    ]


def log_groups(sources):
    finite, hard = results_of("log", sources)
    getcontext().prec = DIGITS["log"]
    near_one = [one for one in hard if abs(one[1][0] - 1) < 1 / 512]
    source = (sources / "log/log.c").read_text()
    body = source.split("static const double c[] = {")[1].split("}")[0]
    coefficients = [float.fromhex(part.strip()) for part in body.split(",")]
    bound = float.fromhex(source.split("static const double eps = ")[1].split(";")[0])
    with Pool() as pool:
        jobs = [(seed, coefficients, bound) for seed in range(20)]
        quick_is_wrong = [one for part in pool.imap(found_near_one, jobs) for one in part]
    # The accurate calculation is least precise here, and this result is nearest the middle for that.
    least_precise = number(0x3FEFE5755F3A16E2)
    return [
        ("The inputs whose result is nearest the middle between two numbers", hard[:1000]),
        ("The inputs within 1/512 of 1 whose result is nearest the middle", near_one[:200]),
        ("Inputs near 1, found at random, that the quick calculation alone would round the wrong way", quick_is_wrong),
        ("The 2 inputs nearest the middle on each side of it, for each row of the accurate table", first_of_each(hard, log_row, 2)),
        ("An input whose result is nearer the middle than the error of the accurate calculation", [(0, (least_precise,), *log_result(least_precise))]),
        ("The subnormal inputs whose result is nearest the middle", [one for one in hard if one[1][0] < LEAST_NORMAL][:100]),
        ("CORE-MATH's special values, and its cases for code coverage", [one for one in finite if one[0] >= 134971]),
    ]


ABOUT = {
    "exp": ("Inputs of `exp` that are hard to round", "x", "e^x", "`exp.wc` and `exp.c` in `src/binary64/exp/`"),
    "log": ("Inputs of `log` that are hard to round", "x", "ln x", "`src/binary64/log/log.wc`"),
}


def write(name, groups, folder):
    title, inputs, result, files = ABOUT[name]
    out = [
        f"# {title}, and special cases: the bits of each {inputs}, and of the number nearest {result}.",
        "# 0x7FF8000000000000 is `na`. `scripts/core-math/cases.py` wrote this file.",
        "#",
        f"# The inputs are from {files} of CORE-MATH, commit",
        f"# {COMMIT}. MIT licence, see LICENSE-CORE-MATH.",
        f"# The results were worked out with Python's `decimal`, to {DIGITS[name]} digits.",
    ]
    seen = set()
    for about, ones in groups:
        lines = []
        for _, values, value, _ in ones:
            key = tuple(map(bits, values))
            if key not in seen:
                seen.add(key)
                lines.append(" ".join(f"0x{part:016X}" for part in (*key, value)))
        above = f", {len(ones) - len(lines)} of them above" if len(lines) < len(ones) else ""
        out += ["", f"# {about}: {len(ones):,}{above}.", *lines]
    (folder / f"{name}.txt").write_text("\n".join(out) + "\n")
    print(f"{name}.txt: {len(seen)} cases")


def main():
    sources = Path(sys.argv[1]) / "src/binary64"
    tests = Path(__file__).parents[2] / "crates/chartscript-maths/tests/numbers"
    groups = {"exp": exp_groups, "log": log_groups}
    for name in sys.argv[2:] or groups:
        write(name, groups[name](sources), tests)


if __name__ == "__main__":
    main()
