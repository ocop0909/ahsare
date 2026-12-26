"""Measure transport of a known change. No model gets credit for these fixes."""

import json
import os
import subprocess
import tempfile
from pathlib import Path

from cases import ROOT, digest, raw_file, select
from compact import anchor
from search import CLI


def replay(r):
    path = r["path"]
    original = raw_file(r).read_bytes()
    with tempfile.TemporaryDirectory(dir=ROOT) as folder:
        root = Path(folder)
        work = root / "work"
        file = work / path
        file.parent.mkdir(parents=True)
        file.write_bytes(original)
        env = {
            **os.environ,
            "AHSARE_UNDO_DIR": str(root / "undo"),
            "AHSARE_PYTHON": "0",
            "AHSARE_JIT": "0",
        }

        def call(*args, data=b"", check=True):
            return subprocess.run(
                args,
                cwd=work,
                input=data,
                env=env,
                timeout=60,
                check=check,
                capture_output=True,
            )

        def tokens(payload):
            return int(call(CLI, "tokens", "o200k_base", data=payload).stdout)

        call("git", "apply", "--whitespace=nowarn", "-", data=r["patch"].encode())
        expected = file.read_bytes()
        left, right = original.split(b"\n"), expected.split(b"\n")
        assert len(left) == len(right)
        # One addition and one deletion can move a line. Encode the same
        # contiguous changed span in both formats, including intervening lines.
        different = [k for k, (a, b) in enumerate(zip(left, right)) if a != b]
        start, end = different[0], different[-1] + 1
        span = str(start + 1) + (f",{end - start}" if end - start != 1 else "")

        def body(separator):
            return b"".join(
                prefix + separator + line + b"\n"
                for prefix, source in [(b"-", left), (b"+", right)]
                for line in source[start:end]
            )

        file.write_bytes(original)
        diff = f"--- a/{path}\n+++ b/{path}\n@@ -{span} +{span} @@\n".encode() + body(
            b""
        )
        call("git", "apply", "--unidiff-zero", "--whitespace=nowarn", "-", data=diff)
        assert file.read_bytes() == expected
        file.write_bytes(original)
        prefix = anchor(left, start, end) if os.getenv("FIELD_ANCHOR") == "1" else b""
        change = f"@ {path}\n".encode() + prefix + body(b" ")
        if os.getenv("FIELD_PACK") == "1":
            packed = call(CLI, "edit", "--pack", path, data=expected).stdout
            assert file.read_bytes() == original and packed == change
            change = packed
        apply = call(CLI, "edit", data=change, check=False)
        after = file.read_bytes()
        status = (
            "exact"
            if after == expected and not apply.returncode
            else ("unchanged" if after == original else "unexpected")
        )
        restored = None
        if after != original:
            undo = call(CLI, "undo", check=False)
            restored = not undo.returncode and file.read_bytes() == original
        return {
            "id": r["instance_id"],
            "source": digest(original),
            "reference": digest(expected),
            "after": digest(after),
            "status": status,
            "restored": restored,
            "span": end - start,
            "gitTokens": tokens(diff),
            "editTokens": tokens(change),
        }


if __name__ == "__main__":
    for case in select():
        print(json.dumps(replay(case)), flush=True)
