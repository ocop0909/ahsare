"""Cross-check native local operations without any external executable on PATH."""

import itertools
import json
import operator
import os
import subprocess
import sys
import tempfile
from pathlib import Path

OPS = {"<": operator.lt, "<=": operator.le, ">": operator.gt, ">=": operator.ge}
VALUES = range(-7, 17)


def runs(binary):
    count = 0
    with tempfile.TemporaryDirectory() as w:
        root = Path(w)
        app = root / "app"
        (app / ".git").mkdir(parents=True)
        path = app / "rules.ahs"
        env = {
            "PATH": str(root / "empty"),
            "AHSARE_MEMORY_DIR": str(root / "memory"),
            "AHSARE_UNDO_DIR": str(root / "undo"),
            "AHSARE_UNDO": "1",
        }
        if "SYSTEMROOT" in os.environ:
            env["SYSTEMROOT"] = os.environ["SYSTEMROOT"]

        def call(*args):
            nonlocal count
            out = subprocess.check_output(
                [binary, "local", *args], cwd=app, env=env, encoding="utf-8", timeout=30
            )
            result = json.loads(out)
            assert result["model_calls"] == 0 and result["status"] == "answered", (args, result)
            count += 1
            return result["result"]

        def span(values):
            return [min(values), max(values)] if values else None

        for (op1, a), (op2, b) in itertools.product(itertools.product(OPS, (0, 5, 11)), repeat=2):
            path.write_text(
                f"# @id A\nfn left(n: Int) -> Bool:\n    return n {op1} {a}\n"
                f"# @id B\nfn right(n: Int) -> Bool:\n    return n {op2} {b}\n"
            )
            yes = {x for x in VALUES if OPS[op1](x, a)}
            peer = {x for x in VALUES if OPS[op2](x, b)}
            assert call("test", "@id:A", *map(str, VALUES))["answers"] == [x in yes for x in VALUES]
            assert call("count", "@id:A", "-7..16") == {
                "accepted": str(len(yes)),
                "rejected": str(len(VALUES) - len(yes)),
            }
            assert call("gap", "@id:A", "@id:B", "-7..16")["gap"] == span(set(VALUES) - yes - peer)
            overlap = call("overlap", "@id:A", "@id:B")["overlap"]
            assert {x for x in VALUES if overlap and overlap[0] <= x <= overlap[1]} == yes & peer
            result = call("implies", "@id:A", "@id:B")
            assert result["implies"] == (yes <= peer)
            if yes - peer:
                assert result["counterexample"] in yes - peer
            for desired in (True, False):
                options = yes if desired else set(VALUES) - yes
                assert call("nearest", "@id:A", "4", str(desired).lower())["input"] == min(
                    options, key=lambda x: abs(x - 4)
                )
        print("native calls without Python on PATH", count)


if __name__ == "__main__":
    runs(str(Path(sys.argv[1]).resolve()))
