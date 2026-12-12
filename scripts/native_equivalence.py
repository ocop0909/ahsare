#!/usr/bin/env python3
"""Checks that `ahsare build` binaries behave like `ahsare run` and writes a report.

For every benchmark task and general-purpose example it runs the program with the
interpreter (`ahsare run --no-return-value`, so stdout is only the program's own output),
compiles it with the real `ahsare build` pipeline (clang -O3 -g), runs the binary, and
compares the two runs:

* programs expected to succeed must exit with status 0 on both sides and print byte-identical
  standard output;
* programs expected to fail (the negative set below) must exit with status 1 on both sides,
  print the same standard output before the error and the same first `error:` line;
* a run killed by a signal, a timeout or a failed build is reported as its own result and is
  never counted as a match.

Exit status is non-zero if any program differs or a required program cannot be compiled.
"""

import argparse
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ["word_freq.ahs", "finance_units.ahs", "fib_native.ahs"]
RUN_TIMEOUT = 120
BUILD_TIMEOUT = 600

# Programs that must fail the same way on both sides (status 1, same output, same message).
NEGATIVE = [
    ("division-by-zero", 'fn main():\n    print("a")\n    print(1 / 0)\n'),
    ("integer-overflow", "fn main():\n    let x = 9223372036854775807\n    print(x + 1)\n"),
    ("index-out-of-range", 'xs = [1,2]\nprint("b")\nprint(xs[5])\n'),
    ("type-error", 'print("a" + 1)\n'),
    ("uncaught-raise", 'print(1)\nraise "stop"\n'),
    ("call-depth", "fn f(n):\n    return 1 + f(n + 1)\nfn main():\n    print(f(0))\n"),
    ("loop-limit", "fn main():\n    var i = 0\n    while true:\n        i += 1\n"),
    ("else-keeps-overflow", "big = 9223372036854775807\nprint(big + 1 else 0)\n"),
]


@dataclass
class Outcome:
    """One run of a program: `returncode` is None after a timeout, negative after a signal."""

    returncode: object
    stdout: str
    stderr: str

    @property
    def kind(self):
        if self.returncode is None:
            return "timeout"
        if self.returncode < 0:
            return f"signal {-self.returncode}"
        return "ok" if self.returncode == 0 else f"exit {self.returncode}"

    @property
    def error_line(self):
        for line in self.stderr.splitlines():
            if line.startswith("error: "):
                return line
        return ""


def first_line(cmd):
    try:
        out = subprocess.run(cmd, capture_output=True, text=True, check=False)
    except OSError:
        return "unavailable"
    text = (out.stdout or out.stderr).strip()
    return text.splitlines()[0] if text else "unknown"


def run(cmd, timeout=RUN_TIMEOUT):
    try:
        out = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, check=False)
    except subprocess.TimeoutExpired as exc:
        def text(b):
            return b.decode("utf-8", "replace") if isinstance(b, bytes) else (b or "")
        return Outcome(None, text(exc.stdout), text(exc.stderr))
    return Outcome(out.returncode, out.stdout, out.stderr)


def compare(interp, native, expect_success):
    """Returns (status, detail): status is matched or mismatch."""
    for side, out in (("run", interp), ("build", native)):
        if out.kind == "timeout" or out.kind.startswith("signal"):
            return "mismatch", f"{side}: {out.kind}"
    if expect_success:
        if interp.kind != "ok" or native.kind != "ok":
            return "mismatch", (
                f"expected success: run {interp.kind} {interp.error_line!r}, "
                f"build {native.kind} {native.error_line!r}"
            )
    else:
        if interp.kind != "exit 1" or native.kind != "exit 1":
            return "mismatch", f"expected an error exit: run {interp.kind}, build {native.kind}"
        if interp.error_line != native.error_line:
            return "mismatch", f"error differs: run {interp.error_line!r}, build {native.error_line!r}"
        if not interp.error_line:
            return "mismatch", "no `error:` line"
    if interp.stdout != native.stdout:
        return "mismatch", f"output differs:\n  run:   {interp.stdout!r}\n  build: {native.stdout!r}"
    return "matched", ""


def check(ahsare, path, workdir, expect_success=True):
    """Returns (status, detail) with status in matched / unsupported / build-error / mismatch."""
    interp = run([ahsare, "run", "--no-return-value", str(path)])
    binary = workdir / path.stem
    build = run([ahsare, "build", str(path), "-o", str(binary)], timeout=BUILD_TIMEOUT)
    if build.kind != "ok":
        message = (build.stderr or build.stdout).strip()
        if "does not yet support" in message:
            return "unsupported", message.splitlines()[0]
        return "build-error", f"{build.kind}: {message[:400]}"
    if not binary.exists() and binary.with_suffix(".exe").exists():
        binary = binary.with_suffix(".exe")
    native = run([str(binary)])
    return compare(interp, native, expect_success)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--ahsare", default=str(ROOT / "target" / "release" / "ahsare"))
    parser.add_argument("--report", help="write a Markdown report to this file")
    args = parser.parse_args()

    if shutil.which("clang") is None:
        print("error: clang is required for native builds", file=sys.stderr)
        return 2
    tasks = sorted((ROOT / "bench" / "tokens" / "tasks").glob("*/main.ahs"))
    programs = [(p, True, True) for p in tasks] + [
        (ROOT / "examples" / e, False, True) for e in EXAMPLES
    ]

    rows, failed = [], False
    with tempfile.TemporaryDirectory() as tmp:
        negatives = []
        for name, source in NEGATIVE:
            path = Path(tmp) / f"{name}.ahs"
            path.write_text(source, encoding="utf-8")
            negatives.append((path, True, False))
        for index, (path, required, expect_success) in enumerate(programs + negatives):
            workdir = Path(tmp) / str(index)
            workdir.mkdir()
            status, detail = check(args.ahsare, path, workdir, expect_success)
            try:
                name = str(path.relative_to(ROOT))
            except ValueError:
                name = f"negative/{path.name}"
            rows.append((name, status, detail))
            if status in ("mismatch", "build-error") or (status == "unsupported" and required):
                failed = True
                print(f"FAIL {name}: {detail}", file=sys.stderr)

    statuses = ("matched", "unsupported", "build-error", "mismatch")
    counts = {s: sum(1 for _, st, _ in rows if st == s) for s in statuses}
    lines = [
        "# Native equivalence report",
        "",
        f"- commit: `{first_line(['git', '-C', str(ROOT), 'rev-parse', 'HEAD'])}`",
        f"- ahsare: `{first_line([args.ahsare, 'version'])}`",
        f"- clang: `{first_line(['clang', '--version'])}`",
        f"- rustc: `{first_line(['rustc', '--version'])}`",
        "- build profile: `ahsare build` (clang -std=c99 -O3 -g)",
        f"- programs: {len(rows)} (benchmark tasks: {len(tasks)}, examples: {len(EXAMPLES)}, "
        f"negative: {len(NEGATIVE)})",
        "- success programs: exit 0 on both sides, byte-identical stdout",
        "- negative programs: exit 1 on both sides, same stdout and first `error:` line",
        f"- compiled, run and matched: {counts['matched']}",
        f"- not compiled (unsupported feature, run on the interpreter): {counts['unsupported']}",
        f"- build failed: {counts['build-error']}",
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
