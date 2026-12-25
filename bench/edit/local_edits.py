"""Cross-check local writes against a plain integer oracle and undo every edit."""

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from local_matrix import OPS


def check(binary):
    applied = probes = unchanged = 0
    with tempfile.TemporaryDirectory() as work:
        app = Path(work) / "app"
        (app / ".git").mkdir(parents=True)
        source = app / "rule.ahs"
        env = {
            "PATH": str(app / "empty"),
            "AHSARE_MEMORY_DIR": work + "/memory",
            "AHSARE_UNDO_DIR": work + "/undo",
            "AHSARE_UNDO": "1",
        }
        if "SYSTEMROOT" in os.environ:
            env["SYSTEMROOT"] = os.environ["SYSTEMROOT"]

        def cli(*args):
            return subprocess.check_output(
                [binary, *args], cwd=app, env=env, encoding="utf-8", timeout=30
            )

        for op, compare in OPS.items():
            rule = f"# @id A\nfn cap(n: Int) -> Bool:\n    return n {op} 10\n"
            source.write_text(rule)
            before = source.read_bytes()
            for verb, arg, limit in [
                ("set", "15", 15),
                ("scale", "3/2", 15),
                ("ceil", "4", 12),
                ("floor", "4", 8),
                ("clamp", "11..12", 11),
                ("clamp", "8..10", 10),
                ("tighten", "3", 7 if op.startswith("<") else 13),
                ("relax", "2", 12 if op.startswith("<") else 8),
                ("allow", "8..12", None),
                ("deny", "8..12", None),
                ("allow", "4,7,13,16", None),
                ("deny", "4,7,13,16", None),
            ]:
                args = ["local", verb, "@id:A", arg]
                plan = json.loads(cli(*args))
                assert source.read_bytes() == before
                if limit == 10:
                    assert plan["status"] == "unchanged" and "revision" not in plan
                    unchanged += 1
                    continue
                assert plan["status"] == "ready" and plan["proofs"] == 1
                done = json.loads(cli(*args, "--apply", plan["revision"]))
                assert done["status"] == "applied"
                applied += 1
                for n in range(3, 18):
                    expected = compare(n, 10)
                    if limit is not None:
                        expected = compare(n, limit)
                    elif 8 <= n <= 12 if ".." in arg else n in {4, 7, 13, 16}:
                        expected = verb == "allow"
                    actual = json.loads(cli("intent", "run", "@id:A", f"n={n}"))
                    assert actual is expected, (op, args, n, expected, actual)
                    probes += 1
                cli("undo")
                assert source.read_bytes() == before
    print("verified edits, interpreter probes, no-ops", applied, probes, unchanged)


if __name__ == "__main__":
    check(str(Path(sys.argv[1]).resolve()))
