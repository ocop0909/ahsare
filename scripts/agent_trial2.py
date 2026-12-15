#!/usr/bin/env python3
"""The second agent trial: six general tasks (search on a grid, a sorted and aligned report,
a recursive-descent calculator, a prime sieve, a stateful log, a dependency order).

The tasks were written, with their Python references and hidden cases, before the language
changes they were used to measure (docs/DESIGN_V5.md). The scoring is the first pilot's
(scripts/agent_pilot.py): a session succeeds when its program prints the expected text for
every hidden case, none of which it saw.

Commands:

* ``build``: writes each task's ``hidden.json`` from ``hidden_inputs`` with the output of
  ``reference.py``; then scores ``reference.py`` and, when it exists, ``reference.ahs``.
* ``score-file TASK FILE``: runs one solution (``.py`` or ``.ahs``) on the hidden cases.
"""

import json
import os
import random
import shutil
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import agent_pilot as ap  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
TASKS = ROOT / "bench" / "agent_trial2" / "tasks"
ap.TASKS = TASKS
SEED = 11
TIMEOUT = 20


def maze(rng, rows, cols, wall, sealed=False):
    grid = [["#" if (r in (0, rows - 1) or c in (0, cols - 1) or rng.random() < wall) else "."
             for c in range(cols)] for r in range(rows)]
    free = [(r, c) for r in range(1, rows - 1) for c in range(1, cols - 1)]
    (sr, sc), (er, ec) = rng.sample(free, 2)
    grid[sr][sc], grid[er][ec] = "S", "E"
    if sealed:
        for dr, dc in ((1, 0), (-1, 0), (0, 1), (0, -1)):
            if grid[er + dr][ec + dc] != "S":
                grid[er + dr][ec + dc] = "#"
    return {"maze.txt": "\n".join("".join(row) for row in grid) + "\n"}


def spiral(n):
    """A corridor that winds through an n x n grid: a long shortest path."""
    grid = [["#"] * n for _ in range(n)]
    for r in range(1, n - 1, 2):
        for c in range(1, n - 1):
            grid[r][c] = "."
        if r + 2 < n - 1:
            grid[r + 1][n - 2 if (r // 2) % 2 == 0 else 1] = "."
    grid[1][1] = "S"
    last = max(r for r in range(1, n - 1, 2))
    grid[last][1 if ((last // 2) % 2 == 0) else n - 2] = "E"
    return {"maze.txt": "\n".join("".join(row) for row in grid) + "\n"}


def scores(players):
    return {"scores.json": json.dumps(players) + "\n"}


def deps(obj):
    return {"deps.json": json.dumps(obj) + "\n"}


def hidden_inputs(task):
    rng = random.Random(f"{SEED}-{task}")
    cases = []
    if task == "1-maze":
        cases += [
            ("given", {"maze.txt": (TASKS / task / "visible" / "maze.txt").read_text()}),
            ("neighbours", {"maze.txt": "SE\n"}),
            ("one row", {"maze.txt": "S...#..E\n"}),
            ("open room", {"maze.txt": "S....\n.....\n.....\n....E\n"}),
            ("sealed exit", maze(rng, 12, 14, 0.15, sealed=True)),
            ("no final newline", {"maze.txt": "#####\n#S.E#\n#####"}),
            ("random 30", maze(rng, 30, 30, 0.28)),
            ("random 60x90", maze(rng, 60, 90, 0.3)),
            ("random 150", maze(rng, 150, 150, 0.25)),
            ("open 150", maze(rng, 150, 150, 0.0)),
            ("winding 101", spiral(101)),
        ]
    elif task == "2-leaderboard":
        def player(name, team, points):
            return {"name": name, "team": team, "points": points}
        names = ["Ada", "bo", "cy", "Dmitri", "Eve", "fay", "Gus", "hal", "Ines", "jo", "Kim", "lu", "Zed", "amy",
                 "Bartholomew", "x"]
        many = []
        for i in range(40):
            k = rng.choice([1, 2, 4, 5, 10])
            many.append(player(f"p{i:02d}" if i % 3 else f"P{i}", rng.choice(["red", "blue", "Green", "x"]),
                               [rng.choice([-5, 0, 5, 10, 20, 25]) for _ in range(k)]))
        cases += [
            ("given", {"scores.json": (TASKS / task / "visible" / "scores.json").read_text()}),
            ("empty", scores([])),
            ("one", scores([player("solo", "t", [7])])),
            ("ties skip ranks", scores([player("a", "t", [5, 5]), player("b", "t", [10]), player("c", "u", [10]),
                                        player("d", "u", [4, 6]), player("e", "v", [1])])),
            ("name order", scores([player("amy", "t", [3]), player("Zed", "t", [3]), player("Amy", "u", [3]),
                                   player("zed", "u", [3]), player("_x", "u", [3])])),
            ("negative totals", scores([player("lo", "a", [-100, -50]), player("mid", "b", [-1]),
                                        player("zero", "b", [0, 0, 0, 0]), player("hi", "a", [7, -2, 0, 0, 0])])),
            ("fractions", scores([player("q", "a", [1, 0, 0, 0]), player("r", "a", [1, 0, 0, 0, 0]),
                                  player("s", "b", [0, 0, 0, 0, 0, 0, 0, 0, 0, 1]), player("t", "b", [-1, 0, 0, 0]),
                                  player("u", "c", [-3, 0, 0, 0, 0, 0, 0, 0, 0, 0]), player("v", "c", [1, 2])])),
            ("ten or more", scores([player(n, "team" + str(i % 3), [100 - i // 2 * 7]) for i, n in enumerate(names)])),
            ("team ties", scores([player("a", "zeta", [5]), player("b", "Alpha", [5]), player("c", "beta", [2, 3]),
                                  player("d", "beta", [0]), player("e", "omega", [-5]), player("f", "omega", [5])])),
            ("many", scores(many)),
        ]
    elif task == "3-calc":
        def prog(lines, end="\n"):
            return {"program.txt": end.join(lines) + end}
        deep = "(" * 100 + "7" + ")" * 100
        nested = "1"
        for i in range(2, 60):
            nested = f"({nested} * 1 + {i})" if i % 2 else f"-(-{nested} - {i})"
        long_sum = " + ".join(str(i) for i in range(1, 401))
        long_mix = "".join(f"{'+' if i % 3 else '-'}{i}*{i % 7}" for i in range(1, 300))
        rnd = []
        for i in range(40):
            a, b, c = rng.randint(-50, 50), rng.randint(0, 99), rng.randint(1, 20)
            rnd.append(f"v{i} = ({abs(a)} - {b}) * {c} - -{b}" + (f" + v{i - 1}" if i else ""))
            if i % 4 == 0:
                rnd.append(f"print v{i} * 2 - (v{i})")
        cases += [
            ("given", {"program.txt": (TASKS / task / "visible" / "program.txt").read_text()}),
            ("precedence", prog(["print 2 + 3 * 4 - 5", "print 2 * 3 + 4 * 5", "print 10 - 4 - 3", "print 2 * (3 + 4) * 5",
                                 "print 100 - 2 * 3 * 4 - 1"])),
            ("unary", prog(["print -3", "print --3", "print ---3", "print 2 - -3", "print -2 * -3", "print -(2 + 3) * 2",
                            "print 2 * -(3)", "a = 4", "print -a * a", "print - - a"])),
            ("no spaces", prog(["a=1+2", "b=a*a-1", "print(a+b)*2", "print a*-b", "print\t( a )"])),
            ("spaces and tabs", prog(["  x1 =\t 5 ", "", "   ", "print  x1  *  ( x1 + 1 ) ", "\tprint x1"])),
            ("undefined", prog(["print q", "a = b + 1", "print a", "a = 1", "b = a + zz * yy", "print a + nope + other",
                                "print a"])),
            ("reassign", prog(["n = 1", "n = n + n", "n = n * n", "n = n - 1", "print n", "long_name_2 = n * 1000",
                               "print long_name_2"])),
            ("deep parentheses", prog([f"print {deep}", f"d = -{deep} * 2", "print d"])),
            ("deep mixed", prog([f"print {nested}"])),
            ("long", prog([f"print {long_sum}", f"print 0{long_mix}"])),
            ("large values", prog(["a = 3037000499", "print a * a", "print -a * a - 1", "print 9223372036854775807"])),
            ("windows lines", prog(["a = 2", "print a * 21"], end="\r\n")),
            ("many", prog(rnd)),
        ]
    elif task == "4-primes":
        for n in (100, 0, 1, 2, 3, 4, 10, 97, 1000, 65536, 1000000, 2999999, 3000000):
            cases.append((f"N={n}", {"limit.txt": f"{n}\n"}))
    elif task == "5-inventory":
        def log(lines):
            return {"log.txt": "\n".join(lines) + "\n"}
        items = ["bolt", "nut", "gear", "Axle", "belt"]
        rnd, ids = [], []
        for i in range(160):
            roll = rng.random()
            if roll < 0.3:
                rnd.append(f"stock {rng.choice(items)} {rng.randint(1, 9)}")
            elif roll < 0.7:
                chosen = rng.sample(items, rng.randint(1, 3))
                ids.append(f"o{len(ids) + 1}")
                rnd.append(f"order {ids[-1]} " + " ".join(f"{it} {rng.randint(1, 8)}" for it in chosen))
            elif roll < 0.9 and ids:
                rnd.append(f"cancel {rng.choice(ids + ['o999'])}")
            else:
                rnd.append("report")
        rnd.append("report")
        cases += [
            ("given", {"log.txt": (TASKS / task / "visible" / "log.txt").read_text()}),
            ("empty", {"log.txt": "\n"}),
            ("report only", log(["report"])),
            ("exact stock", log(["stock a 3", "order x a 3", "report", "order y a 1", "report"])),
            ("waiting order filled later", log(["order w1 a 2 b 1", "stock a 2", "report", "stock b 1", "report"])),
            ("oldest first", log(["order w1 a 5", "order w2 a 2", "order w3 a 2", "stock a 4", "report", "stock a 1",
                                  "report", "stock a 4", "report"])),
            ("one pass", log(["order w1 a 1 b 1", "order w2 a 1", "stock a 1", "report", "stock b 1", "report"])),
            ("cancel waiting", log(["order w1 a 1", "cancel w1", "cancel w1", "stock a 1", "report"])),
            ("cancel filled refills", log(["stock a 2", "order f1 a 2", "order w1 a 1", "order w2 a 1", "cancel f1",
                                           "report", "cancel f1", "cancel nobody"])),
            ("cancel filled from waiting", log(["order w1 a 2", "stock a 2", "cancel w1", "report"])),
            ("sorted report", log(["stock zinc 1", "stock Brass 2", "stock alloy 3", "stock _tin 4", "order o1 zinc 1",
                                   "report"])),
            ("many", log(rnd)),
        ]
    elif task == "6-build-order":
        chain = {f"s{i:03d}": [f"s{i + 1:03d}"] for i in range(400)}
        wide = {"top": [f"leaf{i}" for i in range(300)]}
        layered = {}
        for layer in range(1, 30):
            for j in range(20):
                layered[f"L{layer:02d}_{j:02d}"] = [f"L{layer - 1:02d}_{rng.randrange(20):02d}" for _ in range(rng.randint(1, 3))]
        big = {}
        for i in range(1500):
            big[f"t{i}"] = [f"t{rng.randrange(i)}" for _ in range(rng.randint(0, 3))] if i else []
        for i in range(0, 60, 7):
            big[f"t{i}"] = big[f"t{i}"] + [f"t{1400 + i}"]
        cyc = {"a": ["b"], "b": ["c"], "c": ["a"], "d": ["c", "e"], "e": [], "f": ["e"], "g": ["g"], "h": ["g", "f"]}
        cases += [
            ("given", {"deps.json": (TASKS / task / "visible" / "deps.json").read_text()}),
            ("empty", deps({})),
            ("one", deps({"only": []})),
            ("only in a list", deps({"app": ["libz", "liba"]})),
            ("name order", deps({"b": [], "B": [], "a": ["B"], "_": ["b"], "10": [], "9": []})),
            ("duplicates and self", deps({"x": ["y", "y"], "y": [], "z": ["z"], "w": ["x", "x", "y"]})),
            ("cycles", deps(cyc)),
            ("levels", deps({"e": ["d", "a"], "d": ["c"], "c": ["b"], "b": ["a"], "a": [], "f": ["a"]})),
            ("ready order", deps({"z": [], "m": ["z"], "a": ["m"], "b": [], "c": ["b"], "y": ["c"]})),
            ("long chain", deps(chain)),
            ("wide", deps(wide)),
            ("layered", deps(layered)),
            ("big with cycles", deps(big)),
        ]
    return [(name, files, None) for name, files in cases]


def build(ahsare):
    for task_dir in sorted(TASKS.iterdir()):
        task = task_dir.name
        cases = []
        for name, files, _ in hidden_inputs(task):
            with tempfile.TemporaryDirectory() as tmp:
                for fname, text in files.items():
                    Path(tmp, fname).write_bytes(text.encode("utf-8"))
                shutil.copy(task_dir / "reference.py", Path(tmp, "main.py"))
                rc, out, err = ap.run_solution(tmp, "py", ahsare, timeout=TIMEOUT)
            if rc != 0:
                sys.exit(f"{task}/{name}: the reference failed: {err}")
            cases.append({"name": name, "files": files, "stdout": out})
        (task_dir / "hidden.json").write_text(json.dumps({"cases": cases}, indent=1) + "\n", encoding="utf-8")
        line = f"{task}: {len(cases)} hidden cases; reference.py passes"
        for ref, lang in (("reference.py", "py"), ("reference.ahs", "ahs")):
            if not (task_dir / ref).exists():
                continue
            failed = [r["case"] for r in score_file(task, task_dir / ref, ahsare) if not r["passed"]]
            if failed:
                sys.exit(f"{task}: {ref} fails hidden cases {failed}")
            if lang == "ahs":
                line += "; reference.ahs passes"
        print(line)


def score_file(task, path, ahsare):
    """Like the first pilot's scoring, with this trial's time limit per case."""
    lang = "py" if str(path).endswith(".py") else "ahs"
    hidden = json.loads((TASKS / task / "hidden.json").read_text(encoding="utf-8"))
    results = []
    for case in hidden["cases"]:
        with tempfile.TemporaryDirectory() as tmp:
            for name, text in case["files"].items():
                Path(tmp, name).write_bytes(text.encode("utf-8"))
            shutil.copy(path, Path(tmp, f"main.{lang}"))
            rc, out, err = ap.run_solution(tmp, lang, ahsare, timeout=TIMEOUT)
        results.append({"case": case["name"], "passed": rc == 0 and ap.normalize(out) == ap.normalize(case["stdout"]),
                        "timeout": rc is None})
    return results


def main():
    ahsare = os.environ.get("AHSARE", str(ROOT / "target" / "release" / "ahsare"))
    if len(sys.argv) == 2 and sys.argv[1] == "build":
        build(ahsare)
    elif len(sys.argv) == 4 and sys.argv[1] == "score-file":
        res = score_file(sys.argv[2], Path(sys.argv[3]), ahsare)
        print(json.dumps(res, indent=1))
        sys.exit(0 if all(r["passed"] for r in res) else 1)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
