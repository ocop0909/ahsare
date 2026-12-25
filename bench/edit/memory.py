"""Measure responses in new CLI processes. Run with a GitHub-built binary and tiktoken."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

import tiktoken


EXAMPLES = Path(__file__).resolve().parents[2] / "examples"
SHOP = """fn free(premium: Bool, amount: Int) -> Bool:
    return premium and amount >= 500

fn checkout(premium: Bool, amount: Int) -> Bool:
    return free(premium, amount)

fn order(amount: Int) -> Bool:
    return checkout(true, amount)
"""


def measure(binary):
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "shop"
        root.mkdir()
        (root / ".git").mkdir()
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
                   AHSARE_UNDO_DIR=str(Path(work) / "undo"))

        def call(*args):
            return subprocess.check_output([binary, *args], cwd=root, env=env,
                                           text=True, timeout=30)

        for file in ("contracts.ahs", "finance_units.ahs", "fib_native.ahs", "word_freq.ahs"):
            shutil.copyfile(EXAMPLES / file, root / file)
        (root / "shop.ahs").write_text(SHOP, encoding="utf-8")
        saved = call("memory", "save")
        unchanged = call("memory")
        assert json.loads(call("memory", "--json"))["changed_files"] == 0
        context = call("context", "@free")
        assert "premium&amount>=500" in context
        call("delta", "@free", "premium&amount>=500", "300", "--apply", context.split()[0])
        changed = call("memory")
        result = json.loads(call("memory", "--json"))
        assert result["changed_files"] == 1 and result["source_files"] == 5
        row = result["files"][0]
        assert row["path"] == "shop.ahs" and row["changed"] == ["free"]
        assert row["review"] == ["checkout", "order"]
        # A second reader sees the same changes, with a fresh rule and revision.
        assert call("memory") == changed
        updated = call("context", "@free")
        assert "premium&amount>=300" in updated and updated.split()[0] != context.split()[0]
        call("undo")
        assert call("memory") == unchanged
        return {"save": saved, "unchanged": unchanged, "threshold_edit": changed,
                "current_context": updated}


if __name__ == "__main__":
    answers = measure(Path(sys.argv[1]).resolve())
    for name, response in answers.items():
        print(name, response.strip())
    for encoding in ("cl100k_base", "o200k_base"):
        enc = tiktoken.get_encoding(encoding)
        print(encoding, {k: len(enc.encode_ordinary(v)) for k, v in answers.items()})
