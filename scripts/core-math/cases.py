"""Writes the hard inputs of `exp`, `log` and `pow` and their results, for the tests. See README.md.

Each result is worked out with Python's `decimal` to far more digits than a number has, so nothing here depends
on the functions under test, or on CORE-MATH."""

import math
import random
import struct
import sys
from decimal import Decimal, getcontext
from fractions import Fraction
from multiprocessing import Pool
from pathlib import Path

from tables import Source

COMMIT = "441f0ee772d5643ff21b223ebdaf320505302694"
DIGITS = {"exp": 70, "log": 80, "pow": 100}
NA = 0x7FF8000000000000
MIDDLE = Decimal(10) ** -40  # A result nearer to the middle than this has to be exactly there.
LEAST_NORMAL = 2.0**-1022


def bits(number):
    return struct.unpack("<Q", struct.pack("<d", number))[0]


def number(value):
    return struct.unpack("<d", struct.pack("<Q", value))[0]


def is_exact_power(power, x, y):
    """Whether `x^y` is exactly `power`, for an `x` above 0."""
    exponent = Fraction(y)
    fraction, places = math.frexp(x)
    if fraction == 0.5:
        # x is 2^(places - 1), so the power is one of 2 as well.
        places = (places - 1) * exponent
        return places.denominator == 1 and power == Fraction(2) ** int(places)
    return power**exponent.denominator == Fraction(x) ** exponent.numerator


def rounded(exact, x, y=None):
    """The bits of the number nearest `exact`, and how far `exact` is from the middle between two, in last places:
    below 0 if it's below the middle. For one exactly in the middle that's 0, or -0 if it rounds down."""
    near = float(exact)
    if math.isinf(near):
        return NA, None
    other = math.nextafter(near, math.inf if exact > Decimal(near) else -math.inf)
    middle = (Fraction(near) + Fraction(other)) / 2 if math.isfinite(other) else None
    apart = abs(Decimal(other) - Decimal(near)) if middle else Decimal(math.ulp(near))
    distance = Decimal("0.5") - abs(exact - Decimal(near)) / apart
    if exact > Decimal(near):
        distance = -distance
    if abs(distance) < MIDDLE:
        assert y is not None and is_exact_power(middle, x, y), (x, y)
        near = min(near, other, key=lambda one: bits(one) & 1)
        return bits(near), 0.0 if near > middle else -0.0
    return bits(near), float(distance)


def exp_result(x):
    if math.isnan(x) or x > 800:
        return NA, None
    if x < -800:
        return 0, None
    return rounded(Decimal(x).exp(), x)


def log_result(x):
    if not math.isfinite(x) or x <= 0:
        return NA, None
    if x == 1:
        return 0, None
    return rounded(Decimal(x).ln(), x)


def pow_result(x, y):
    if not (math.isfinite(x) and math.isfinite(y)):
        return NA, None
    if y == 0:
        return bits(1.0), None
    is_whole, is_odd = y % 1 == 0, y % 2 == 1
    if x == 0:
        return (NA if y < 0 else bits(x) if is_odd else 0), None
    if x < 0 and not is_whole:
        return NA, None
    sign = 1 << 63 if x < 0 and is_odd else 0
    exponent = Decimal(y) * Decimal(abs(x)).ln()
    if exponent > 720:
        return NA, None
    if exponent < -760:
        return sign, None
    result, distance = rounded(exponent.exp(), abs(x), y)
    return (result if result == NA else result | sign), distance


RESULTS = {"exp": exp_result, "log": log_result, "pow": pow_result}


def inputs_in(path):
    """The inputs of a `.wc` file, each once, with the number of its first line."""
    seen = set()
    for line, text in enumerate(path.read_text().splitlines(), 1):
        values = text.split("#")[0].strip()
        if not values:
            continue
        found = tuple(map(parsed, values.split(",")[: 2 if path.stem == "pow" else 1]))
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
        value = kind(*one[1]), math.copysign(1, one[3])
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


def pow_rows(source):
    """For each table of `pow`, what gives the row or entry it uses for `x^y`. The two tables of powers are the same
    for both calculations, but for a step that lies halfway."""
    inverses = [
        Fraction(bits_of_one[0] << 128 | bits_of_one[1], 1 << 255 - exponent)
        for bits_of_one, exponent, _ in source.wide("_INVERSE_3_1", ["hh", "hl", "lh", "ll"])
    ]

    def step(x, places):
        m = math.frexp(x)[0]
        return int((m if m * 2 > math.sqrt(2) else m * 2) * 2**places)

    def fine_step(x):
        m = math.frexp(x)[0]
        near = Fraction(m if m * 2 > math.sqrt(2) else m * 2) * inverses[step(x, 7) - 90]
        return int(near * 8192)

    def power_step(x, y):
        return int(Decimal(y) * Decimal(x).ln() * 4096 / Decimal(2).ln())

    return {
        "the quick calculation's `INVERSES`": lambda x, _: step(x, 8),
        "the accurate one's `INVERSES`": lambda x, _: step(x, 7),
        "`FINE_INVERSES`": lambda x, _: fine_step(x),
        "`COARSE`": lambda x, y: power_step(x, y) >> 6 & 63,
        "`FINE`": lambda x, y: power_step(x, y) & 63,
    }


def cubes_in_the_middle():
    """Powers exactly in the middle: the cube of an odd number has 54 bits if it's 2^53 or more, and `(x^2)^1.5` is the
    same."""
    for root in range(1, 2**18, 2):
        if root**3 >= 2**53:
            for x, y in ((float(root), 3.0), (float(root * root), 1.5)):
                yield 0, (x, y), *pow_result(x, y)


def shows_in_the_quick_calculation(x, y):
    """Whether an error in a table of the quick calculation counts for `x^y`: the calculation isn't left out, as for
    a subnormal result, and the logarithm isn't made much smaller by `y`."""
    return abs(y) > 0.5 and -650 < y * math.log(x) < 700


def pow_groups(sources):
    getcontext().prec = DIGITS["pow"]
    finite, hard = results_of("pow", sources)
    # For the others `pow` doesn't work out a logarithm.
    worked_out = [one for one in hard if one[1][0] > 0 and one[1][1] not in (0.5, 1, 2)]
    middle = [one for one in hard if one[3] == 0]
    worked_out_middle = [one for one in worked_out if one[3] == 0]
    others = [one for one in worked_out if one[3] != 0]
    special = [one for one in finite if one[3] is None or one[1][0] <= 0 or abs(one[1][0]) == 1]
    every = lambda ones, count: ones[:: max(1, len(ones) // count)][:count]
    rows = pow_rows(Source(sources / "pow/qint.h"))
    in_quick = [one for one in others if shows_in_the_quick_calculation(*one[1])]
    return [
        *(
            (f"The first power exactly in the middle that rounds up, and the first that rounds down, for each entry of {table}", first_of_each(worked_out_middle, row, 1))
            for table, row in rows.items()
        ),
        *(
            (f"The 3 other powers nearest the middle on each side of it, for each entry of {table}", first_of_each(in_quick, row, 3))
            for table, row in rows.items()
        ),
        ("A cube exactly in the middle that rounds up, and one that rounds down, for each entry of `FINE_INVERSES`", first_of_each(cubes_in_the_middle(), rows["`FINE_INVERSES`"], 1)),
        ("Powers that are exactly in the middle between two numbers, from all of CORE-MATH's", every(middle, 100)),
        ("The other powers nearest to one", others[:1000]),
        ("The other powers with a subnormal result nearest to one", [one for one in others if is_subnormal(one[2])][:200]),
        ("Powers with an x of 0 or below, no result, or an x of 1 in size, from all of CORE-MATH's", every(special, 300)),
    ]


ABOUT = {
    "exp": ("Inputs of `exp` that are hard to round", "x", "e^x", "`exp.wc` and `exp.c` in `src/binary64/exp/`"),
    "log": ("Inputs of `log` that are hard to round", "x", "ln x", "`src/binary64/log/log.wc`"),
    "pow": ("Powers that are hard to round", "x, of y", "x^y", "`src/binary64/pow/pow.wc`"),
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
    groups = {"exp": exp_groups, "log": log_groups, "pow": pow_groups}
    for name in sys.argv[2:] or groups:
        write(name, groups[name](sources), tests)


if __name__ == "__main__":
    main()
