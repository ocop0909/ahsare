#!/usr/bin/env python3
"""run.py <ahsare> [out.json]: runs every program in `programs/` with python3 and with
`ahsare run`, each in a fresh folder that holds a copy of `data/`, and compares what they
print, how they end and the files they leave (docs/DESIGN_V64.md). Nothing is made alike
first: a program counts only when the output is the same byte for byte."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

# What Ahsare lacks must show as an error here, not be run by Python for it.
os.environ["AHSARE_PYTHON"] = "0"

HERE = Path(__file__).resolve().parent
exe = str(Path(sys.argv[1]).resolve())


def files(folder):
    out = {}
    for root, _, names in os.walk(folder):
        if "__pycache__" in root:
            continue
        for n in names:
            p = Path(root) / n
            out[str(p.relative_to(folder))] = p.read_bytes()
    return out


def run(cmd, program):
    with tempfile.TemporaryDirectory() as d:
        work = Path(d) / "w"
        work.mkdir()
        shutil.copytree(HERE / "data", work / "data")
        shutil.copy(program, work / "p.py")
        env = dict(os.environ, AHSARE_NATIVE="0", AHSARE_UNDO="0", PYTHONDONTWRITEBYTECODE="1")
        r = subprocess.run(cmd + ["p.py"], cwd=work, capture_output=True, text=True, timeout=60, env=env)
        return r, files(work)


rows = []
for program in sorted((HERE / "programs").glob("*.py")):
    py, py_files = run([sys.executable], program)
    ah, ah_files = run([exe, "run"], program)
    if (py.stdout, py.returncode, py_files) == (ah.stdout, ah.returncode, ah_files):
        result, note = "same", ""
    elif ah.returncode != 0 and ah.returncode != py.returncode:
        result, note = "error", (ah.stderr.strip().splitlines() or [""])[0]
    else:
        result = "different"
        pairs = zip(py.stdout.splitlines() + [""], ah.stdout.splitlines() + [""])
        note = next((f"{b!r}, Python {a!r}" for a, b in pairs if a != b), "files or status")
    rows.append({"program": program.stem, "result": result, "note": note})
    if result != "same":
        print(f"{result:9} {program.stem:16} {note[:150]}")
count = {k: sum(r["result"] == k for r in rows) for k in ("same", "different", "error")}
print(f'{len(rows)} programs: {count["same"]} the same as Python, {count["different"]} print something else, {count["error"]} stop with an error')
if len(sys.argv) > 2:
    Path(sys.argv[2]).write_text(json.dumps({"count": count, "rows": rows}, indent=1) + "\n")
