"""Small independent truth-table and range checks using a prebuilt CLI. No user code runs."""
from itertools import product
import json
import operator
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def verify(binary):
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "rules"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
                   AHSARE_UNDO_DIR=str(Path(work) / "undo"))
        policy = root / "ahsare.never"
        source = root / "main.ahs"

        def call(*args, error=None):
            p = subprocess.run([binary, *args], cwd=root, env=env, text=True,
                               timeout=15, capture_output=True)
            if error is not None:
                assert p.returncode and error in p.stderr and not p.stdout, p
                assert "panicked" not in p.stderr, p
                return p.stderr.strip()
            assert not p.returncode and not p.stderr, p
            return p.stdout.strip()

        flags = {False: "false", True: "true"}
        comparisons = {">=": operator.ge, "<": operator.lt, ">": operator.gt,
                       "<=": operator.le, "==": operator.eq, "!=": operator.ne}
        combinations = 0
        probes = 0
        for op, invert, join in product(comparisons, [True, False], ["and", "or"]):
            gate = "not member" if invert else "member"
            program = ("# @id D\nfn decision(member: Bool, n: Int) -> Bool:\n"
                       f"    return {gate} {join} n {op} -1\n")
            source.write_bytes(program.encode())
            if policy.exists():
                policy.unlink()
            suggested = call("never", "suggest", "@id:D")
            assert all(line.startswith("never @id:D ") for line in suggested.splitlines())
            policy.write_bytes(suggested.encode())
            result = json.loads(call("never", "require", "@id:D", "--json"))
            assert result["covered"] == result["regions"] > 0
            for flag, n in product([True, False], [-2**63, -2, -1, 0, 2**63 - 1]):
                a = flag != invert
                b = comparisons[op](n, -1)
                expected = (a and b) if join == "and" else (a or b)
                point = f"member={flags[flag]},n={n}"
                out = call("never", "probe", "@id:D", point)
                assert f"result={flags[expected]} covered" in out, (program, point, out)
                probes += 1
            first = suggested.splitlines()[0]
            prefix, forbidden = first.split("=>")
            policy.write_text(prefix + "=>" + flags[forbidden == "false"], encoding="utf-8")
            call("never", "check", error="E_NEVER L1")
            assert source.read_bytes() == program.encode()
            combinations += 1

        print("policy roundtrips", combinations, "probes", probes, "inverted rules", combinations)
        policy.unlink()
        source.write_text("# @id D\nfn decision(n: Int) -> Bool:\n    return ?\n", encoding="utf-8")
        count = 0
        for lo, hi in [(-2**63+1, -2**63+2), (-10, -1), (-1, 1),
                       (0, 1), (18, 121), (2**63-2, 2**63-1)]:
            for outside in [False, True]:
                left, inner = flags[outside], flags[not outside]
                table = f"n;{lo-1}=>{left};{lo}=>{inner};{hi-1}=>{inner};{hi}=>{left}"
                rule = call("choices", "@id:D", "--range", "--table", table)
                expected = f"n < {lo} or n >= {hi}" if outside else f"n >= {lo} and n < {hi}"
                assert rule == expected, (rule, expected)
                count += 1
        print("interval and complement fixtures", count)


if __name__ == "__main__":
    verify(Path(sys.argv[1]).resolve())
