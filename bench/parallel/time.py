#!/usr/bin/env python3
"""Time the programs of this folder on Python and on Ahsare with 1, 2 and 4 threads.

    python3 bench/parallel/make_data.py        (once: the texts the word counts read)
    python3 bench/parallel/time.py AHSARE [RUNS]

Each `.py` program is its own Python twin; `.ahs` programs have none. The interpreter is
timed (`AHSARE_NATIVE=0`); best of RUNS (default 3). Fails when Ahsare prints something else
than Python, or than itself on one thread.
"""
import os
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
exe = os.path.abspath(sys.argv[1])
runs = int(sys.argv[2]) if len(sys.argv) > 2 else 3


def best(cmd, env):
    t, out = 1e9, None
    for _ in range(runs):
        start = time.perf_counter()
        r = subprocess.run(cmd, capture_output=True, text=True, env=env, cwd=HERE)
        t = min(t, time.perf_counter() - start)
        if r.returncode != 0:
            sys.exit(f"{cmd} failed:\n{r.stderr}")
        out = r.stdout
    return t, out


print("| Program | Python | 1 thread | 2 threads | 4 threads | 4 vs 1 |")
print("| --- | ---: | ---: | ---: | ---: | ---: |")
for name in sorted(os.listdir(HERE)):
    if not name.endswith((".py", ".ahs")) or name in ("time.py", "make_data.py"):
        continue
    py, want = ("", None)
    if name.endswith(".py"):
        t, want = best([sys.executable, name], os.environ)
        py = f"{t * 1000:,.0f}"
    times = []
    for threads in ("1", "2", "4"):
        env = dict(os.environ, AHSARE_NATIVE="0", AHSARE_THREADS=threads)
        t, out = best([exe, "run", name], env)
        if want is None:
            want = out
        if out != want:
            sys.exit(f"{name} with {threads} threads printed\n{out}instead of\n{want}")
        times.append(t)
    cells = " | ".join(f"{t * 1000:,.0f}" for t in times)
    print(f"| {name} | {py} | {cells} | {times[0] / times[2]:.1f}x |")
