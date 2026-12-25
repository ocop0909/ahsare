"""Cross-check edited decisions at signed limits, holes and guard boundaries."""
from itertools import product
import operator
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def verify(binary):
    low, high = -(2**63), 2**63 - 1
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "shop"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
                   AHSARE_UNDO_DIR=str(Path(work) / "undo"), AHSARE_UNDO="1")
        path = root / "main.ahs"

        def call(*args, error=None):
            p = subprocess.run([binary, *args], cwd=root, env=env, text=True,
                               timeout=15, capture_output=True)
            if error is not None:
                assert p.returncode and error in p.stderr and not p.stdout, p
                return p.stderr.strip()
            assert not p.returncode and not p.stderr, p
            return p.stdout.strip()

        probes = edits = rejected = 0

        def check(expr, spec, oracle, numbers):
            nonlocal probes, edits, rejected
            code = ("# @id D\nfn decision(member: Bool, n: Int) -> Bool:\n"
                    f"    return {expr}  # keep\n").encode()
            path.write_bytes(code)
            cmd = ["change", "@id:D", spec, "--strict"]
            preview = call(*cmd, "--save")
            assert path.read_bytes() == code
            call("change", "--apply", preview.split()[0])
            assert path.read_bytes().endswith(b"  # keep\n")
            edits += 1
            for flag, n in product([True, False], sorted(set(numbers))):
                point = f"member={str(flag).lower()},n={n}"
                out = call("never", "probe", "@id:D", point)
                expected = str(oracle(flag, n)).lower()
                assert f"result={expected} " in out, (expr, spec, point, expected, out)
                probes += 1
            call(*cmd, error="E_PRESERVE")
            rejected += 1
            call("undo")
            assert path.read_bytes() == code

        for op, cmp in [(">=", operator.ge), ("<=", operator.le),
                        (">", operator.gt), ("<", operator.lt)]:
            for join, new in product(["and", "or"], [2, 9]):
                active = join == "and"
                changes = [n for n in range(12) if cmp(n, 5) != cmp(n, new)]
                want = str(cmp(changes[0], new)).lower()
                spec = f"member={str(active).lower()},n={min(changes)}..{max(changes)}=>{want}"
                check(f"member {join} n {op} 5", spec,
                      lambda f, n: cmp(n, new) if f == active else f,
                      [low, high, *range(12)])

        for lo, hi in [(low, low), (low, -7), (-5, -2), (-1, 1),
                       (0, 0), (7, high), (high, high), (low, high)]:
            bounds = str(lo) if lo == hi else f"{lo}..{hi}"
            points = [low, high, -1, 0, 1, lo, hi, max(low, lo-1), min(high, hi+1)]
            for base in (True, False):
                spec = f"member=false,n={bounds}=>{str(not base).lower()}"
                check(str(base).lower(), spec,
                      lambda f, n: (not base) if not f and lo <= n <= hi else base,
                      points)
        print("edits", edits, "probes", probes, "repeated changes rejected", rejected)


if __name__ == "__main__":
    verify(Path(sys.argv[1]).resolve())
