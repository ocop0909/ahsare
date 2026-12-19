#!/usr/bin/env python3
"""Time the loop programs on Ahsare builds and on Python, and check that they print the same.

    python3 bench/loops/time.py --check target/release/ahsare
        one run of each program; fails when a program does not print what its Python twin prints

    python3 bench/loops/time.py OLD_AHSARE NEW_AHSARE [RUNS]
        RUNS runs (default 5) of every program on both builds and on Python, one after another;
        prints the median wall time of each as a table; --json FILE also writes every
        single time to FILE

    python3 bench/loops/time.py --native OLD_AHSARE NEW_AHSARE [RUNS]
        compiles every program with `ahsare build` of both builds (clang is needed), then RUNS
        runs (default 5) of the two binaries, of `NEW_AHSARE run` and of Python, one after
        another; fails when a binary does not print what the Python twin prints; --json as above

    --dir DIR in front of any of these takes the programs and their twins from DIR
    (bench/fill has the three programs of the nineteenth round's last step)
"""
import json
import os
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
if "--dir" in sys.argv:
    HERE = os.path.abspath(sys.argv.pop(sys.argv.index("--dir") + 1))
    sys.argv.remove("--dir")
NAMES = sorted(name[:-4] for name in os.listdir(HERE) if name.endswith(".ahs"))


# `ahsare run` is timed as the interpreter: since the fourteenth round it would otherwise answer
# from a built program after the first run (docs/DESIGN_V14.md; `time_run.py` times that).
INTERPRETER = dict(os.environ, AHSARE_NATIVE="0")


def run(command):
    start = time.perf_counter()
    done = subprocess.run(command, capture_output=True, cwd=HERE, env=INTERPRETER)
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


def native(old, new, runs, json_path):
    import tempfile

    times = {}
    print("| Program | Python | `ahsare run` | `ahsare build` before | `ahsare build` after | Speed-up | After / Python |")
    print("| :--- | ---: | ---: | ---: | ---: | ---: | ---: |")
    with tempfile.TemporaryDirectory() as tmp:
        for name in NAMES:
            binaries = {}
            for key, ahsare in (("before", old), ("after", new)):
                binaries[key] = os.path.join(tmp, f"{name}-{key}")
                _, _, status = run([ahsare, "build", name + ".ahs", "-o", binaries[key]])
                if status != 0:
                    sys.exit(f"{name}: `{ahsare} build` exited with status {status}")
            commands = (
                ("python", [sys.executable, name + ".py"]),
                ("run", [new, "run", "--no-return-value", name + ".ahs"]),
                ("before", [binaries["before"]]),
                ("after", [binaries["after"]]),
            )
            row = {key: [] for key, _ in commands}
            outputs = set()
            for _ in range(runs):
                for key, command in commands:
                    seconds, output, status = run(command)
                    if status != 0:
                        sys.exit(f"{name}: {key} exited with status {status}")
                    row[key].append(round(seconds, 4))
                    outputs.add(output)
            if len(outputs) != 1:
                sys.exit(f"{name}: the four runs did not print the same")
            python, interp, before, after = (
                statistics.median(row[key]) * 1000 for key, _ in commands
            )
            print(
                f"| `{name}` | {python:.0f} ms | {interp:.0f} ms | {before:.0f} ms | {after:.0f} ms "
                f"| {before / after:.1f}x | {after / python:.3f}x |",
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
    if len(args) in (3, 4) and args[0] == "--native":
        runs = int(args[3]) if len(args) == 4 else 5
        native(os.path.abspath(args[1]), os.path.abspath(args[2]), runs, json_path)
        return
    if len(args) in (2, 3):
        runs = int(args[2]) if len(args) == 3 else 5
        measure(os.path.abspath(args[0]), os.path.abspath(args[1]), runs, json_path)
        return
    sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv[1:])
