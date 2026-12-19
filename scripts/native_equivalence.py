#!/usr/bin/env python3
"""Checks that `ahsare build` binaries behave like `ahsare run` and writes a report.

For every benchmark task and general-purpose example it runs the program with the
interpreter (`ahsare run --no-return-value`, so stdout is only the program's own output),
compiles it with the real `ahsare build` pipeline (clang -O3 -g), runs the binary, and
compares the two runs:

* programs expected to succeed must exit with status 0 on both sides and print byte-identical
  standard output (read as bytes: a CRLF and an LF are different outputs);
* programs expected to fail (the negative set below) must exit with status 1 on both sides,
  print exactly the expected standard output before the error and exactly the expected first
  `error:` line, so two engines failing the same wrong way do not pass;
* a run killed by a signal, a timeout or a failed build is reported as its own result and is
  never counted as a match.

Exit status is non-zero if any program differs or a required program cannot be compiled.
"""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXAMPLES = ["word_freq.ahs", "finance_units.ahs", "fib_native.ahs", "contracts.ahs"]
RUN_TIMEOUT = 120
BUILD_TIMEOUT = 600

# Programs that must fail the same way on both sides: (name, source, the standard output
# printed before the error, the first `error:` line).
NEGATIVE = [
    (
        "division-by-zero",
        'fn main():\n    print("a")\n    print(1 / 0)\n',
        b"a\n",
        "error: Division by zero",
    ),
    (
        "integer-overflow",
        "fn main():\n    let x = 9223372036854775807\n    print(x + 1)\n",
        b"",
        "error: Integer overflow",
    ),
    (
        "index-out-of-range",
        'xs = [1,2]\nprint("b")\nprint(xs[5])\n',
        b"b\n",
        "error: List index 5 out of bounds (len=2)",
    ),
    ("type-error", 'print("a" + 1)\n', b"", "error: Cannot apply `+` to String and Int"),
    ("uncaught-raise", 'print(1)\nraise "stop"\n', b"1\n", "error: stop"),
    (
        "call-depth",
        "fn f(n):\n    return 1 + f(n + 1)\nfn main():\n    print(f(0))\n",
        b"",
        "error: Maximum call depth (1000) exceeded calling `f`",
    ),
    (
        "loop-limit",
        "fn main():\n    var i = 0\n    while true:\n        i += 1\n",
        b"",
        "error: Loop iteration limit (10000000) exceeded",
    ),
    (
        "else-keeps-overflow",
        "big = 9223372036854775807\nprint(big + 1 else 0)\n",
        b"",
        "error: Integer overflow",
    ),
    # The same errors from code the compiler keeps as plain C numbers beside a list.
    (
        "overflow-in-a-loop-beside-a-list",
        "xs = [1]\ntotal = 9223372036854775800\nfor i in 0..10:\n    total += xs[0]\nprint(total)\n",
        b"",
        "error: Integer overflow",
    ),
    (
        "float-division-by-zero",
        'xs = ["a"]\nx = 2.5\nprint(xs[0])\nprint(x / (x - 2.5))\n',
        b"a\n",
        "error: Division by zero",
    ),
    (
        "index-out-of-range-in-a-function",
        "fn at(xs, i):\n    return xs[i]\nprint(at([1, 2], 1))\nprint(at([1, 2], 2))\n",
        b"2\n",
        "error: List index 2 out of bounds (len=2)",
    ),
    (
        "error-after-a-caught-error",
        'n = 0\ntry:\n    n = 5\n    raise "x"\nexcept e:\n    print(n, e)\nprint(n / (n - 5))\n',
        b"5 x\n",
        "error: Division by zero",
    ),
    (
        "nested-else-keeps-overflow",
        'big = 9223372036854775807\nprint("x")\nprint((big + 1 else 0) else 5)\n',
        b"x\n",
        "error: Integer overflow",
    ),
]


@dataclass
class Outcome:
    """One run of a program: `returncode` is None after a timeout, negative after a signal.
    `stdout` and `stderr` are the bytes the process wrote."""

    returncode: object
    stdout: bytes
    stderr: bytes

    @property
    def kind(self):
        if self.returncode is None:
            return "timeout"
        if self.returncode < 0:
            return f"signal {-self.returncode}"
        return "ok" if self.returncode == 0 else f"exit {self.returncode}"

    @property
    def error_line(self):
        # Split on LF only, so a stray CR stays part of the line and is compared too.
        for line in self.stderr.decode("utf-8", "replace").split("\n"):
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
    """Runs `cmd` and keeps its output as bytes: no newline translation, no decoding."""
    try:
        # AHSARE_NATIVE=0: `ahsare run` is the interpreter here. Left to itself it would hand
        # a program that runs for a while to the very executable it is compared with.
        env = dict(os.environ, AHSARE_NATIVE="0")
        out = subprocess.run(cmd, capture_output=True, timeout=timeout, check=False, env=env)
    except subprocess.TimeoutExpired as exc:
        return Outcome(None, exc.stdout or b"", exc.stderr or b"")
    return Outcome(out.returncode, out.stdout, out.stderr)


def compare(interp, native, expect_success, expected=None):
    """Returns (status, detail): status is matched or mismatch. For a negative program,
    `expected` is (stdout bytes, first error line) both sides must produce."""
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
        if expected is not None:
            want_stdout, want_error = expected
            if interp.error_line != want_error:
                return "mismatch", f"both sides fail, but with {interp.error_line!r}, not {want_error!r}"
            if interp.stdout != want_stdout:
                return "mismatch", f"output before the error: {interp.stdout!r}, expected {want_stdout!r}"
    if interp.stdout != native.stdout:
        return "mismatch", f"output differs:\n  run:   {interp.stdout!r}\n  build: {native.stdout!r}"
    return "matched", ""


def check(ahsare, path, workdir, expect_success=True, expected=None):
    """Returns (status, detail) with status in matched / unsupported / build-error / mismatch."""
    interp = run([ahsare, "run", "--no-return-value", str(path)])
    binary = workdir / path.stem
    build = run([ahsare, "build", str(path), "-o", str(binary)], timeout=BUILD_TIMEOUT)
    if build.kind != "ok":
        message = (build.stderr or build.stdout).decode("utf-8", "replace").strip()
        if "does not yet support" in message:
            return "unsupported", message.splitlines()[0]
        return "build-error", f"{build.kind}: {message[:400]}"
    if not binary.exists() and binary.with_suffix(".exe").exists():
        binary = binary.with_suffix(".exe")
    native = run([str(binary)])
    return compare(interp, native, expect_success, expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--ahsare", default=str(ROOT / "target" / "release" / "ahsare"))
    parser.add_argument("--report", help="write a Markdown report to this file")
    args = parser.parse_args()

    if shutil.which("clang") is None:
        print("error: clang is required for native builds", file=sys.stderr)
        return 2
    tasks = sorted((ROOT / "bench" / "tokens" / "tasks").glob("*/main.ahs"))
    loops = sorted((ROOT / "bench" / "loops").glob("*.ahs"))
    programs = (
        [(p, True, True, None) for p in tasks]
        + [(ROOT / "examples" / e, False, True, None) for e in EXAMPLES]
        + [(p, True, True, None) for p in loops]
    )

    rows, failed = [], False
    with tempfile.TemporaryDirectory() as tmp:
        negatives = []
        for name, source, want_stdout, want_error in NEGATIVE:
            path = Path(tmp) / f"{name}.ahs"
            path.write_text(source, encoding="utf-8")
            negatives.append((path, True, False, (want_stdout, want_error)))
        for index, (path, required, expect_success, expected) in enumerate(programs + negatives):
            workdir = Path(tmp) / str(index)
            workdir.mkdir()
            status, detail = check(args.ahsare, path, workdir, expect_success, expected)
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
        f"loop programs: {len(loops)}, negative: {len(NEGATIVE)})",
        "- success programs: exit 0 on both sides, byte-identical stdout",
        "- negative programs: exit 1 on both sides, the expected stdout and first `error:` line",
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
