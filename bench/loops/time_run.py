#!/usr/bin/env python3
"""What `ahsare run` costs from the first run on (docs/DESIGN_V14.md).

    python3 bench/loops/time_run.py AHSARE [RUNS] [--json FILE] [FILE.ahs ...]

For every loop program (or the given files), with a cache directory of its own that starts
empty, one after another:

    python       the Python twin, when there is one beside the program
    interpreter  `ahsare run --interp`
    run 1..3     `ahsare run`, three times; after each run the build it may have started in
                 the background is waited for (that wait is not part of the time)
    kept         `ahsare run` once the built program is in the cache
    build        `ahsare build` alone, and `built` the executable it makes run by its name:
                 the two steps the one command replaces

Every time is the median of RUNS repetitions (default 5), whole process, wall clock. For
`run 1..3` a repetition starts from an empty cache again. A run that prints something else than
the interpreter fails the script. clang is needed.
"""
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def timed(command, cwd, env):
    start = time.perf_counter()
    done = subprocess.run(command, capture_output=True, cwd=cwd, env=env)
    return (time.perf_counter() - start) * 1000, done


def engine(done):
    for line in done.stderr.decode("utf-8", "replace").splitlines():
        if line.startswith("ahsare: run engine="):
            return line.split("engine=", 1)[1]
    return "?"


def settle(cache):
    """Waits until no build is going on in `cache`."""
    time.sleep(0.25)
    quiet = 0
    while quiet < 3:
        busy = os.path.isdir(cache) and any(
            name.endswith(".lock") or name.startswith("tmp-") for name in os.listdir(cache)
        )
        quiet = 0 if busy else quiet + 1
        time.sleep(0.05)


def main():
    args = sys.argv[1:]
    json_path = None
    if "--json" in args:
        at = args.index("--json")
        json_path = args[at + 1]
        del args[at : at + 2]
    ahsare = os.path.abspath(args[0])
    runs = int(args[1]) if len(args) > 1 and args[1].isdigit() else 5
    files = [os.path.abspath(a) for a in args[1:] if a.endswith(".ahs")]
    if not files:
        files = sorted(os.path.join(HERE, n) for n in os.listdir(HERE) if n.endswith(".ahs"))
    work = tempfile.mkdtemp(prefix="ahsare_time_run_")
    cache = os.path.join(work, "cache")
    env = dict(os.environ, AHSARE_CACHE_DIR=cache, AHSARE_RUN_TRACE="1")
    env.pop("AHSARE_NATIVE", None)
    result = {}
    print("| Program | Python | Interpreter | Run 1 | Run 2 | Run 3 | Kept | `build` + built |")
    print("| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |")
    failed = 0
    for path in files:
        name = os.path.basename(path)[:-4]
        cwd = os.path.dirname(path)
        rows = {k: [] for k in ("python", "interpreter", "run1", "run2", "run3", "kept", "build", "built")}
        engines = {k: set() for k in ("run1", "run2", "run3", "kept")}
        twin = path[:-4] + ".py"
        _, wanted = timed([ahsare, "run", "--interp", "--no-return-value", path], cwd, env)
        exe = os.path.join(work, name + (".exe" if os.name == "nt" else ""))
        for _ in range(runs):
            if os.path.exists(twin):
                rows["python"].append(timed([sys.executable, twin], cwd, env)[0])
            rows["interpreter"].append(timed([ahsare, "run", "--interp", "--no-return-value", path], cwd, env)[0])
            shutil.rmtree(cache, ignore_errors=True)
            for key in ("run1", "run2", "run3", "kept"):
                ms, done = timed([ahsare, "run", "--no-return-value", path], cwd, env)
                rows[key].append(ms)
                engines[key].add(engine(done))
                if done.stdout != wanted.stdout or done.returncode != wanted.returncode:
                    print(f"{name}: {key} printed something else than the interpreter", file=sys.stderr)
                    failed += 1
                settle(cache)
            ms, done = timed([ahsare, "build", path, "-o", exe], cwd, env)
            if done.returncode == 0:
                rows["build"].append(ms)
                rows["built"].append(timed([exe], cwd, env)[0])
        med = {k: statistics.median(v) for k, v in rows.items() if v}
        result[name] = {"median_ms": med, "all_ms": rows, "engines": {k: sorted(v) for k, v in engines.items()}}
        cell = lambda k: f"{med[k]:.0f} ms" if k in med else "-"
        two = f"{med['build']:.0f} + {med['built']:.0f} ms" if "build" in med else "not built"
        print(
            f"| `{name}` | {cell('python')} | {cell('interpreter')} | {cell('run1')} | {cell('run2')} "
            f"| {cell('run3')} | {cell('kept')} | {two} |",
            flush=True,
        )
    shutil.rmtree(work, ignore_errors=True)
    if json_path:
        with open(json_path, "w", encoding="utf-8") as out:
            json.dump(result, out, indent=1)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
