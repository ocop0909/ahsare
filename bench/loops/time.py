#!/usr/bin/env python3
"""Time the loop programs on Ahsare builds and on Python, and check that they print the same.

    python3 bench/loops/time.py --check target/release/ahsare
        one run of each program; fails when a program does not print what its Python twin prints

    python3 bench/loops/time.py OLD_AHSARE NEW_AHSARE [RUNS]
        RUNS runs (default 5) of every program on both builds and on Python, one after another;
        prints the median wall time of each as a table; --json FILE also writes every
        single time to FILE
"""
import json
import os
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
NAMES = sorted(name[:-4] for name in os.listdir(HERE) if name.endswith(".ahs"))


def run(command):
    start = time.perf_counter()
    done = subprocess.run(command, capture_output=True, cwd=HERE)
    return time.perf_counter() - start, done.stdout, done.returncode


def check(ahsare):
    failed = 0
    for name in NAMES:
        _, ours, status = run([ahsare, "run", "--no-return-value", name + ".ahs"])
        _, theirs, _ = run([sys.executable, name + ".py"])
        same = status == 0 and ours == theirs
        print(f"{name:10} {'same output' if same else 'DIFFERENT'}")
        failed += not same
    return failed


def measure(old, new, runs, json_path):
    times = {}
    print("| Program | Before | After | Python | Speed-up | After / Python |")
    print("| :--- | ---: | ---: | ---: | ---: | ---: |")
    for name in NAMES:
        row = {"before": [], "after": [], "python": []}
        outputs = set()
        commands = (
            ("before", [old, "run", "--no-return-value", name + ".ahs"]),
            ("after", [new, "run", "--no-return-value", name + ".ahs"]),
            ("python", [sys.executable, name + ".py"]),
        )
        for _ in range(runs):
            for key, command in commands:
                seconds, output, status = run(command)
                if status != 0:
                    sys.exit(f"{name}: {key} exited with status {status}")
                row[key].append(round(seconds, 4))
                outputs.add(output)
        if len(outputs) != 1:
            sys.exit(f"{name}: the three runs did not print the same")
        before, after, python = (statistics.median(row[key]) for key in ("before", "after", "python"))
        print(
            f"| `{name}` | {before:.2f} s | {after:.2f} s | {python:.2f} s "
            f"| {before / after:.2f}x | {after / python:.1f}x |",
            flush=True,
        )
        times[name] = row
    if json_path:
        with open(json_path, "w") as out:
            json.dump(times, out, indent=1)


def main(args):
    json_path = None
    if "--json" in args:
        at = args.index("--json")
        json_path = args[at + 1]
        del args[at : at + 2]
    if len(args) == 2 and args[0] == "--check":
        sys.exit(1 if check(os.path.abspath(args[1])) else 0)
    if len(args) in (2, 3):
        runs = int(args[2]) if len(args) == 3 else 5
        measure(os.path.abspath(args[0]), os.path.abspath(args[1]), runs, json_path)
        return
    sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
