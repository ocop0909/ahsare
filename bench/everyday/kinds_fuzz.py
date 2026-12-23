"""Random programs over tuples, sets and dicts, run by CPython and by Ahsare.

    python3 bench/everyday/kinds_fuzz.py <ahsare> [programs] [--built] [-v]

Every program makes values of these kinds, puts them in each other, compares, slices, joins
and prints them. Sets hold whole numbers, whose order CPython keeps from run to run; sets
of texts are printed sorted.
"""

import random
import subprocess
import sys
import tempfile
from pathlib import Path
import os

# What Ahsare lacks must show as an error here, not be run by Python for it.
os.environ["AHSARE_PYTHON"] = "0"


def scalar(r):
    return r.choice(["0", "1", "2", "5", "9", "17", "40", "-1", "1.0", "2.5", "'a'", "'bc'", "None", "True"])


def number(r):
    return str(r.choice([0, 1, 2, 3, 5, 8, 9, 13, 17, 33, 64, 100, -2, -7, 1000]))


def tup(r, depth=0):
    n = r.randint(0, 3)
    items = [value(r, depth + 1) if depth < 2 and r.random() < 0.3 else scalar(r) for _ in range(n)]
    return "(" + ", ".join(items) + ("," if n == 1 else "") + ")"


def value(r, depth=0):
    return r.choice([scalar, scalar, lambda r: tup(r, depth), lambda r: "[" + ", ".join(scalar(r) for _ in range(r.randint(0, 3))) + "]"])(r)


def nums(r):
    return "[" + ", ".join(number(r) for _ in range(r.randint(0, 9))) + "]"


def program(seed):
    r = random.Random(seed)
    out = [
        "def show(f):",
        "    try:",
        "        print(f())",
        "    except TypeError:",
        "        print('TypeError')",
        "    except (IndexError, KeyError):",
        "        print('missing')",
    ]
    for i in range(3):
        out.append(f"t{i} = {tup(r)}")
        listed = nums(r)
        out.append(f"s{i} = " + (f"set({listed})" if listed == "[]" or r.random() < 0.5 else "{" + listed[1:-1] + "}"))
        out.append(f"n{i} = tuple({nums(r)})")
    t = lambda: f"t{r.randrange(3)}"
    s = lambda: f"s{r.randrange(3)}"
    n = lambda: f"n{r.randrange(3)}"
    forms = [
        lambda: f"{t()} == {t()}, {t()} == list({t()}), {t()} != {t()}",
        lambda: f"{t()} + {t()}, {t()} * 2, len({t()})",
        lambda: f"{t()}[{r.randint(-2, 2)}:], {t()}[:{r.randint(-2, 3)}], {t()}[::-1]",
        lambda: f"{t()}[{r.randint(0, 2)}]",
        lambda: f"{n()} < {n()}, {n()} >= {n()}, max({n()}, {n()}), sorted([{n()}, {n()}, {n()}])",
        lambda: f"{s()} | {s()}, {s()} & {s()}, {s()} - {s()}, sorted({s()} ^ {s()})",
        lambda: f"{s()} == {s()}, {s()} <= {s()}, {s()} > {s()}, {s()}.isdisjoint({s()})",
        lambda: f"{s()}, list({s()}), sum({s()}), len({s()}), {number(r)} in {s()}",
        lambda: f"[x for x in {s()}], {{x % 5 for x in {s()}}}, sorted({s()})",
        lambda: f"{{{n()}: 1, {n()}: 2}}, {{{n()}: 'a'}}.get({n()}), {n()} in {{{n()}: 0}}",
        lambda: f"list(zip({n()}, {n()})), list(enumerate({n()})), dict(zip({n()}, {n()}))",
        lambda: f"{{{n()}, {n()}}} == {{{n()}, {n()}}}, len({{{n()}, {n()}, {n()}}})",
        lambda: f"isinstance({r.choice([t(), s(), n()])}, tuple), isinstance({r.choice([t(), s()])}, (set, list)), type({t()}).__name__",
        lambda: f"str({t()}), repr({s()}), f'{{{t()}}} {{{s()}}}'",
        lambda: f"frozenset({n()}) == {s()}, {{frozenset({n()}): 1}}, hash({n()}) == hash({n()})",
        lambda: f"{t()} + [1]",
        lambda: f"list({t()}), tuple({s()}), set({n()}), [{t()}, {s()}]",
        lambda: f"min({n()} + (3,)), {n()}.count(1), {n()}.index({number(r)}) if {number(r)} in {n()} else -1",
    ]
    for _ in range(14):
        what = r.random()
        if what < 0.12:
            out.append(f"{s()}.add({number(r)})")
        elif what < 0.18:
            out.append(f"{s()}.discard({number(r)})")
        elif what < 0.24:
            out.append(f"{s()}.update({nums(r)})")
        elif what < 0.30:
            i, j = r.randrange(3), r.randrange(3)
            out.append(f"k = t{i}\nt{i} += t{j}\nprint(k, t{i})")
        elif what < 0.36:
            out.append(f"for a, b in zip({n()}, {n()}):\n    print((a, b), a + b)")
        else:
            # Three in a tuple of their own: the print shows how they nest.
            out.append(f"show(lambda: ({r.choice(forms)()},))")
    return "\n".join(out) + "\n"


def run(cmd):
    try:
        p = subprocess.run(cmd, capture_output=True, text=True, timeout=60)
        return p.stdout, p.stderr, p.returncode
    except subprocess.TimeoutExpired:
        return "", "timeout", 1


def main():
    args = [a for a in sys.argv[1:] if not a.startswith("-")]
    built, verbose = "--built" in sys.argv, "-v" in sys.argv
    exe, count = str(Path(args[0]).resolve()), int(args[1]) if len(args) > 1 else 300
    odd, stops, unbuilt = [], 0, 0
    with tempfile.TemporaryDirectory() as d:
        path = Path(d) / "p.py"
        for seed in range(count):
            path.write_text(program(seed))
            want = run([sys.executable, str(path)])
            if want[2] != 0:
                continue  # an error the program does not expect
            if built:
                made = run([exe, "build", str(path), "-o", str(Path(d) / "p.bin")])
                if made[2] != 0:
                    unbuilt += 1
                    continue
                got = run([str(Path(d) / "p.bin")])
            else:
                got = run([exe, "run", "--interp", str(path)])
            if got[0] != want[0]:
                odd.append(seed)
                stops += got[2] != 0
                if verbose and len(odd) <= 5:
                    print(f"--- seed {seed}")
                    a, b = want[0].splitlines(), got[0].splitlines()
                    for i in range(max(len(a), len(b))):
                        x = a[i] if i < len(a) else "(nothing)"
                        y = b[i] if i < len(b) else "(nothing)"
                        if x != y:
                            print("  python", x, "\n  ahsare", y, got[1][:400])
                            break
    more = f" ({unbuilt} not built)" if built else ""
    print(f"{count} programs{more}: {len(odd)} are not as in Python ({stops} of them stop); seeds {odd[:20]}")
    sys.exit(1 if odd else 0)


main()
