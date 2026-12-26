"""Synthetic local Git history. Check both worktree and index survive learning."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

from learn_demo import run, sample

with tempfile.TemporaryDirectory() as d:
    base = Path(d)
    source = base / "shop"
    path = sample(source, "warehouse", "quantity", "size")
    test = source / "tests/test_count.py"
    full = test.read_text()
    test.write_text(full.split("def test_partial")[0])

    def git(*args):
        return subprocess.check_output(
            [
                "git",
                "-C",
                source,
                "-c",
                "user.name=Demo",
                "-c",
                "user.email=demo@localhost",
                *args,
            ]
        )

    git("init", "-q")
    git("add", ".")
    git("commit", "-qm", "initial")
    test.write_text(full)
    path.write_text(
        "def count(quantity, size):\n    return (quantity + size - 1) // size\n"
    )
    git("commit", "-qam", "Fix partial boxes")
    path.write_text("pending local changes\n")
    git("add", str(path))
    test.write_text("uncommitted test")
    before = git("status", "--porcelain")
    bank = base / "store.json"
    proc = subprocess.run(
        [
            sys.executable,
            "scripts/learn_history.py",
            source,
            "--bank",
            bank,
            "--lang",
            "tr",
        ],
        check=True,
        text=True,
        capture_output=True,
    )
    stats = json.loads(proc.stdout)
    assert (
        stats["verified"] == 1
        and not stats["modelCalls"]
        and len(stats["records"]) == 2
    )
    assert (
        before == git("status", "--porcelain")
        and path.read_text() == "pending local changes\n"
        and test.read_text() == "uncommitted test"
    )
    other = base / "archive"
    sample(other, "books", "pages", "step")
    result = run(other, "tests/test_count.py", "--bank", bank)
    assert result["method"] == "learn/" + stats["records"][0]["rule"]
