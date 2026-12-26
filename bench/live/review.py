"""Independent, assistant-written follow-up. No model benchmark imports these fixes."""

import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from common import BASE, HERE, check
from context import digest, pack


def verify(src, ids):
    with tempfile.TemporaryDirectory() as d:
        root = Path(d) / "tree"
        shutil.copytree(src, root)
        subprocess.run(
            ["git", "apply", *[HERE / "reviewed" / f"{k}.patch" for k in ids]],
            cwd=root,
            check=True,
        )
        changed = {}
        for p in (root / "src").rglob("*.py"):
            before = (src / p.relative_to(root)).read_bytes()
            if p.read_bytes() != before:
                changed[p] = p.read_bytes()
                p.write_bytes(before)
        red = check(root, "suite")
        assert (
            red["code"] == 1
            and f"{len(ids)} failed, 909 passed, 2 skipped" in red["summary"]
        ), red
        paths = {}
        for p, data in sorted(changed.items()):
            paths[str(p.relative_to(root))] = {
                "payload": pack(root, p, data),
                "result": digest(data),
            }
        passed = check(root, "suite")
        assert (
            passed["code"] == 0
            and f"{909 + len(ids)} passed, 2 skipped" in passed["summary"]
        ), passed
        task_checks = {}
        for k in ids:
            task_checks[k] = {
                mode: check(root, mode, k) for mode in ("public", "extra")
            }
            assert all(v["code"] == 0 for v in task_checks[k].values())
        return {
            "base": BASE,
            "ids": ids,
            "files": paths,
            "before": red,
            "after": passed,
            "checks": task_checks,
        }


if __name__ == "__main__":
    ids = [524, 566, 578, 602]
    with open("review.jsonl", "x") as out:
        for group in [[i] for i in ids] + [ids]:
            result = verify(Path(sys.argv[1]), group)
            print(group, result["after"], flush=True)
            print(json.dumps(result), file=out, flush=True)
