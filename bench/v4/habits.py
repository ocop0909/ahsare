#!/usr/bin/env python3
"""Habits from Python and JavaScript on two ahsare binaries: `habits.py NEW OLD`.

32 short programs written the way a model trained on other languages writes them. 14 use
forms that 0.4 added and must run and print the expected output; 18 use spellings Ahsare
does not have and must fail with a message that names the Ahsare spelling. The programs
were chosen to cover the 0.4 additions, so the old binary is expected to score low.
"""

import subprocess, sys, tempfile, os

NEW, OLD = sys.argv[1], sys.argv[2]
# (source, expected stdout if it should simply run, or None; substring the error must contain to count as naming the fix)
H = [
    (
        "def area(w, h):\n    return w * h\nprint(area(2, 3))\n",
        None,
        "starts with `fn`",
    ),
    ("x = True\nprint(x)\n", None, "lower case"),
    ("x = None\n", None, "no null"),
    ("xs = [1, 2]\nprint(len(xs), xs.length)\n", None, "`x.len`"),
    ("s = ' a '\nprint(s.strip())\n", None, "trim"),
    ("for i in range(3):\n    print(i)\n", None, "0..n"),
    ("i = 0\ni++\n", None, "+= 1"),
    ("f = lambda x: x * 2\n", None, "anonymous functions"),
    ("class P:\n    pass\n", None, "model Name"),
    ("import math\n", None, "need no import"),
    ("x: int = 3\n", None, "`Int`"),
    ("fn f(a, b=2):\n    return a + b\n", None, "default"),
    ("if 1 > 0 {\n    print(1)\n}\n", None, "no braces"),
    ("x = 5\nprint(x > 3 ? 1 : 0)\n", None, "a if cond else b"),
    ("print('a' + 1)\n", None, "str("),
    ("d = {'a': 1}\nprint(d.get('b'))\n", None, "else default"),
    ("xs = [1]\nxs.add(2)\n", None, "push"),
    ("n = 7\nprint(n // 2)\n", None, "Integer division"),
    ("for i in 0..10:\n    if i == 3:\n        break\n    print(i)\n", "0\n1\n2\n", ""),
    (
        "for i in 0..4:\n    if i % 2 == 0:\n        continue\n    print(i)\n",
        "1\n3\n",
        "",
    ),
    (
        "count = 0\nfn bump():\n    count += 1\nbump()\nbump()\nprint(count)\n",
        "2\n",
        "",
    ),
    ("print(2 ** 10)\n", "1024\n", ""),
    ("x = 5\nprint(0 < x < 10)\n", "true\n", ""),
    ("x = 5\nprint(not x > 10)\n", "true\n", ""),
    ("xs = [1, 2]\nprint(not 3 in xs)\n", "true\n", ""),
    (
        "xs = [1, 2, 3]\nxs.insert(0, 9)\nxs.remove(2)\nprint(xs, xs.pop(0))\n",
        "[9, 1, 3] 9\n",
        "",
    ),
    ("print(round(3.14159, 2), round(2.4))\n", "3.14 2\n", ""),
    ("x = 3\nx *= 4\nprint(x)\n", "12\n", ""),
    ("fn f():\n    pass\nf()\nprint(1)\n", "1\n", ""),
    ("print(sqrt(16.0), 1e3)\n", "4 1000\n", ""),
    (
        "total = 0\nfor i in 0..200000:\n    total += i\nprint(total)\n",
        "19999900000\n",
        "",
    ),
    ("xs = [5, 6, 7]\nprint(xs[0..2])\n", "[5, 6]\n", ""),
]


def run(binary, src):
    with tempfile.TemporaryDirectory() as d:
        p = os.path.join(d, "t.ahs")
        open(p, "w").write(src)
        r = subprocess.run(
            [binary, "run", "--no-return-value", p],
            capture_output=True,
            text=True,
            timeout=60,
        )
        return r.returncode, r.stdout, r.stderr


def score(binary):
    runs = hints = 0
    rows = []
    for src, out, needle in H:
        code, so, se = run(binary, src)
        if out is not None:
            ok = code == 0 and so == out
            runs += ok
            rows.append(("run", ok))
        else:
            ok = code != 0 and needle in se
            hints += ok
            rows.append(("hint", ok))
    return runs, hints, rows


n_run = sum(1 for h in H if h[1] is not None)
n_hint = len(H) - n_run
for name, b in (("old", OLD), ("new", NEW)):
    r, h, rows = score(b)
    print(f"{name}: runs {r}/{n_run}, error names the fix {h}/{n_hint}")
    if name == "new":
        for (src, _, _), (kind, ok) in zip(H, rows):
            if not ok:
                print("  MISS", kind, repr(src[:40]))
