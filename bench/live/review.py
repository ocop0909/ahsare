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
        staged = Path(d) / "staged"
        shutil.copytree(src, staged)
        changed = []
        for k in ids:
            change = HERE / "reviewed" / f"{k}.patch"
            subprocess.run(
                ["git", "apply", "--include=tests/*", change], cwd=root, check=True
            )
            before = {p: p.read_bytes() for p in (staged / "src").rglob("*.py")}
            subprocess.run(
                ["git", "apply", "--include=src/*", change], cwd=staged, check=True
            )
            (target,) = [
                p for p, original in before.items() if p.read_bytes() != original
            ]
            changed.append((k, root / target.relative_to(staged), target.read_bytes()))
        red = check(root, "suite")
        assert (
            red["code"] == 1
            and f"{len(ids)} failed, 909 passed, 2 skipped" in red["summary"]
        ), red
        paths = {}
        for k, p, data in changed:
            paths[k] = {
                "file": str(p.relative_to(root)),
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
