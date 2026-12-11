#!/usr/bin/env python3
"""Checks that `ahsare build` binaries behave like `ahsare run` and writes a report.

For every benchmark task and general-purpose example it runs the program with the
interpreter, compiles it with the real `ahsare build` pipeline (clang -O3 -g), runs the
binary, and compares exit status and standard output. `ahsare run` additionally prints the
entry function's non-Unit return value as `Return value: ...`; that trailer is not program
output and is left out of the comparison.

Exit status is non-zero if any program differs or a benchmark task cannot be compiled.
"""

import argparse
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ["word_freq.ahs", "finance_units.ahs", "fib_native.ahs"]


def first_line(cmd):
    try:
        out = subprocess.run(cmd, capture_output=True, text=True, check=False)
    except OSError:
        return "unavailable"
    return (out.stdout or out.stderr).strip().splitlines()[0] if (out.stdout or out.stderr).strip() else "unknown"


def run(cmd, timeout=120):
    return subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)


def interpreter_lines(stdout):
    lines = stdout.splitlines()
    if lines and lines[-1].startswith("Return value: "):
        lines = lines[:-1]
    return lines


def check(ahsare, path, workdir):
    """Returns (status, detail) with status in matched / unsupported / mismatch."""
    interp = run([ahsare, "run", str(path)])
    binary = workdir / path.stem
    build = run([ahsare, "build", str(path), "-o", str(binary)], timeout=600)
    if build.returncode != 0:
        message = (build.stderr or build.stdout).strip()
        if "does not yet support" in message:
            return "unsupported", message.splitlines()[0]
        return "mismatch", f"build failed: {message[:400]}"
    if not binary.exists() and binary.with_suffix(".exe").exists():
        binary = binary.with_suffix(".exe")
    native = run([str(binary)])
    if (interp.returncode == 0) != (native.returncode == 0):
        return "mismatch", f"exit status run={interp.returncode} build={native.returncode}"
    if interp.returncode == 0 and interpreter_lines(interp.stdout) != native.stdout.splitlines():
        return "mismatch", f"output differs:\n  run:   {interp.stdout!r}\n  build: {native.stdout!r}"
    return "matched", ""


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--ahsare", default=str(ROOT / "target" / "release" / "ahsare"))
    parser.add_argument("--report", help="write a Markdown report to this file")
    args = parser.parse_args()

    if shutil.which("clang") is None:
        print("error: clang is required for native builds", file=sys.stderr)
        return 2
    tasks = sorted((ROOT / "bench" / "tokens" / "tasks").glob("*/main.ahs"))
    programs = [(p, True) for p in tasks] + [(ROOT / "examples" / e, False) for e in EXAMPLES]

    rows, failed = [], False
    with tempfile.TemporaryDirectory() as tmp:
        for index, (path, required) in enumerate(programs):
            workdir = Path(tmp) / str(index)
            workdir.mkdir()
            status, detail = check(args.ahsare, path, workdir)
            name = str(path.relative_to(ROOT))
            rows.append((name, status, detail))
            if status == "mismatch" or (status == "unsupported" and required):
                failed = True
                print(f"FAIL {name}: {detail}", file=sys.stderr)

    counts = {s: sum(1 for _, st, _ in rows if st == s) for s in ("matched", "unsupported", "mismatch")}
    lines = [
        "# Native equivalence report",
        "",
        f"- commit: `{first_line(['git', '-C', str(ROOT), 'rev-parse', 'HEAD'])}`",
        f"- ahsare: `{first_line([args.ahsare, 'version'])}`",
        f"- clang: `{first_line(['clang', '--version'])}`",
        f"- rustc: `{first_line(['rustc', '--version'])}`",
        "- build profile: `ahsare build` (clang -std=c99 -O3 -g)",
        f"- programs: {len(rows)} (benchmark tasks: {len(tasks)}, examples: {len(EXAMPLES)})",
        f"- compiled, run and matched: {counts['matched']}",
        f"- not compiled (unsupported feature, run on the interpreter): {counts['unsupported']}",
        f"- mismatched: {counts['mismatch']}",
        "",
        "| program | result | detail |",
        "|---|---|---|",
    ]
    for name, status, detail in rows:
        lines.append(f"| `{name}` | {status} | {detail.splitlines()[0] if detail else ''} |")
    report = "\n".join(lines) + "\n"
    print(report)
    if args.report:
        Path(args.report).write_text(report)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
