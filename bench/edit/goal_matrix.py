"""Cross-check goal lowering and replay against Python comparisons, without executing Ahsare."""

import json
import operator
import os
import subprocess
import sys
import tempfile
from itertools import product
from pathlib import Path


def run(binary):
    comparisons = {">=": operator.ge, ">": operator.gt, "<=": operator.le, "<": operator.lt}
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "app"
        (root / ".git").mkdir(parents=True)
        env = dict(
            os.environ,
            AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
            AHSARE_UNDO_DIR=str(Path(work) / "undo"),
            AHSARE_UNDO="1",
        )

        def call(*args, fail=None):
            p = subprocess.run(
                [binary, *args],
                text=True,
                cwd=root,
                env=env,
                timeout=30,
                capture_output=True,
                check=False,
            )
            if fail:
                assert p.returncode and fail in p.stderr and not p.stdout, p
            else:
                assert not p.returncode and not p.stderr, p
            return p.stdout

        probes = edits = 0
        high = 2**63 - 1
        for sign, guard, (old, new) in product(
            comparisons, ["", "and", "or"], [(500, 300), (300, 500), (1, 0), (high - 1, high)]
        ):
            prefix = f"p {guard} " if guard else ""
            original = f"# @id D\nfn decide(p: Bool, n: Int) -> Bool:\n    return {prefix}n {sign} {old}  # keep\n"
            source = root / "main.ahs"
            source.write_bytes(original.encode())
            tag = f"v{edits}"
            call("behavior", "record", "@id:D", tag)
            args = ["goal", "@id:D", f"n{sign}{new}", "--strict"]
            preview = json.loads(call(*args, "--json", "--tests", "--save", "--bytes", "65536"))
            assert source.read_bytes() == original.encode() and preview["proofs"] == 1
            call("change", "--apply", preview["revision"])
            assert source.read_bytes().endswith(b"  # keep\n")
            replay = json.loads(call("behavior", "replay", "@id:D", tag))
            assert replay["changed"] > 0
            for row in preview["tests"]:
                assert row.pop("id") == "D"
            assert replay["cases"] == preview["tests"]
            tested = set()
            for row in replay["cases"]:
                p, n = row["input"].split(",")
                flag = p == "p=true"
                x = int(n[2:])
                tested.add((flag, x))
                for field, cut in [("before", old), ("after", new)]:
                    result = comparisons[sign](x, cut)
                    if guard == "and":
                        result = flag and result
                    elif guard == "or":
                        result = flag or result
                    assert row[field] == str(result).lower(), (original, args, row)
                probes += 1
            assert set(product([True, False], [-(2**63), 0, high])).issubset(tested)
            call("change", "--apply", preview["revision"], fail="E_STALE")
            call("undo")
            assert source.read_bytes() == original.encode()
            edits += 1
        print("edits", edits, "verified before/after points", probes)


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())
