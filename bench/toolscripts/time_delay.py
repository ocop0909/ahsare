#!/usr/bin/env python3
"""time_delay.py <ahsare> [delay_ms] [out.json]: times the scripts in `scripts/` (the ones the
models of the thirteenth round's trial wrote) against the benchmark server with a delay per
call (docs/DESIGN_V16.md): the Ahsare scripts one call at a time (`AHSARE_TOOLS_PARALLEL=1`)
and with read-ahead, and the Python scripts. Median of three runs, and the calls the server
got. Changes are planned (Ahsare) or made in a server that is started fresh (Python)."""
import json, os, statistics, subprocess, sys, tempfile, time

HERE = os.path.dirname(os.path.abspath(__file__))
exe = os.path.abspath(sys.argv[1])
delay = sys.argv[2] if len(sys.argv) > 2 else "100"
out = sys.argv[3] if len(sys.argv) > 3 else None


def run(cmd, env):
    times, calls, printed = [], 0, ""
    for _ in range(3):
        with tempfile.TemporaryDirectory() as tmp:
            log = os.path.join(tmp, "log")
            e = dict(os.environ, DESK_DELAY_MS=delay, DESK_LOG=log, PYTHONPATH=HERE, **env)
            start = time.time()
            p = subprocess.run(cmd, cwd=HERE, capture_output=True, text=True, env=e)
            times.append(time.time() - start)
            with open(log, encoding="utf-8") as f:
                calls = sum(1 for _ in f)
            printed = p.stdout
    return round(statistics.median(times), 2), calls, printed


rows = []
names = sorted(os.listdir(os.path.join(HERE, "scripts")))
for name in names:
    path = os.path.join("scripts", name)
    if name.endswith(".ahs"):
        cmd = [exe, "run", "--tools", "desk.json", path]
        one = run(cmd, {"AHSARE_TOOLS_PARALLEL": "1"})
        ahead = run(cmd, {})
        rows.append({"script": name, "one_at_a_time_s": one[0], "one_at_a_time_calls": one[1],
                     "read_ahead_s": ahead[0], "read_ahead_calls": ahead[1], "same_output": one[2] == ahead[2]})
    elif name.endswith(".py"):
        py = run([sys.executable, path], {})
        rows.append({"script": name, "python_s": py[0], "python_calls": py[1]})
    print(rows[-1], flush=True)
if out:
    with open(out, "w", encoding="utf-8") as f:
        json.dump({"delay_ms": int(delay), "rows": rows}, f, indent=1)
        f.write("\n")
