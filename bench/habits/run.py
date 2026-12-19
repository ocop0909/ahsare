#!/usr/bin/env python3
"""run.py <ahsare> [out.json]: runs every program in `programs/` with python3 and with
`ahsare run` (interpreter) and compares what they print (docs/DESIGN_V21.md).

The programs are small pieces of Python as a model writes it, one habit each. A program
counts as running the same when both end without an error and print the same after the
spellings of values are made alike: `True`/`true`, `None`/`()`, quotes, `2.0`/`2`."""
import json, os, re, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
exe = os.path.abspath(sys.argv[1])
out = sys.argv[2] if len(sys.argv) > 2 else None


def alike(text):
    text = re.sub(r"\bTrue\b", "true", text)
    text = re.sub(r"\bFalse\b", "false", text)
    text = re.sub(r"\bNone\b", "()", text)
    text = text.replace("'", '"')
    text = re.sub(r"(\d)\.0\b", r"\1", text)
    return text.strip()


rows = []
names = sorted(n for n in os.listdir(os.path.join(HERE, "programs")) if n.endswith(".py"))
for name in names:
    path = os.path.join(HERE, "programs", name)
    py = subprocess.run([sys.executable, path], capture_output=True, text=True, timeout=30)
    env = dict(os.environ, AHSARE_NATIVE="0")
    ah = subprocess.run([exe, "run", "--no-return-value", path], capture_output=True, text=True, timeout=30, env=env)
    if ah.returncode != 0:
        first = (ah.stderr.strip().splitlines() or ["(no message)"])[0]
        result = "error"
    elif alike(ah.stdout) == alike(py.stdout):
        first, result = "", "same"
    else:
        first, result = f"prints {ah.stdout.strip()[:60]!r}, Python {py.stdout.strip()[:60]!r}", "different"
    rows.append({"program": name[:-3], "result": result, "note": first})
count = {k: sum(1 for r in rows if r["result"] == k) for k in ("same", "different", "error")}
for r in rows:
    if r["result"] != "same":
        print(f'{r["result"]:9} {r["program"]:24} {r["note"][:120]}')
print(f'{len(rows)} programs: {count["same"]} run the same as in Python, {count["different"]} print something else, {count["error"]} stop with an error')
if out:
    with open(out, "w", encoding="utf-8") as f:
        json.dump({"count": count, "rows": rows}, f, indent=1)
        f.write("\n")
