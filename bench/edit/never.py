"""Compare two checked transfers with a prebuilt CLI, counting every command and response.
Run python3 bench/edit/never.py /path/to/ahsare with tiktoken installed.
"""
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

import tiktoken


OLD = """# @id OLD
fn reference(premium: Bool, total: Int) -> Bool:
    return premium and total > 299
"""
NEW = """# @id NEW
fn ship(premium: Bool, total: Int) -> Bool:
    return ?
"""
RULES = """never @id:NEW premium=false=>true
never @id:NEW total=..299=>true
"""


def measure(binary):
    rows = {}
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "shop"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
                   AHSARE_UNDO_DIR=str(Path(work) / "undo"))
        baseline = {"ref.ahs": OLD, "main.ahs": NEW, "ahsare.never": RULES}
        for path, text in baseline.items():
            (root / path).write_bytes(text.encode())

        def call(label, *args, error=None):
            p = subprocess.run([binary, *args], cwd=root, env=env, text=True,
                               timeout=30, capture_output=True)
            if error:
                assert p.returncode and error in p.stderr and not p.stdout, p
                reply = p.stderr
            else:
                assert not p.returncode and not p.stderr, p
                reply = p.stdout
            if label:
                rows[label] = shlex.join(["ahsare", *args]), reply
            return reply.strip()

        for method in ["manual", "direct"]:
            if method == "manual":
                table = call("manual/table", "never", "table", "@id:OLD")
                args = ["fill", "@id:NEW", "--infer", "--table", table]
            else:
                args = ["fill", "@id:NEW", "--from", "@id:OLD"]
            preview = call(method + "/preview", *args)
            assert "premium and total >= 300 never=2" in preview, preview
            assert (root / "main.ahs").read_bytes() == NEW.encode()
            revision = preview.split()[0]
            assert call(method + "/write", *args, "--apply", revision) == "applied " + revision
            assert (root / "main.ahs").read_bytes() == NEW.replace("?", "premium and total >= 300").encode()
            proof = call(method + "/proof" if method == "manual" else None,
                         "compare", "@id:OLD", "@id:NEW")
            assert "preserve=proved" in proof
            if method == "direct":
                assert "same=@id:OLD" in preview
                assert "proved=2" in call("check", "never", "check")
                assert "total=299" in call("blocked", "delta", "@id:NEW", "total>=300", "299",
                                           error="E_NEVER")
                assert "premium=true,total=300" in call("gap", "never", "gaps", "@id:NEW")
                assert "never @id:NEW" in call("suggest", "never", "suggest", "@id:NEW")
            call(None, "undo")
            assert all((root / p).read_bytes() == text.encode() for p, text in baseline.items())
    return rows


if __name__ == "__main__":
    answers = measure(Path(sys.argv[1]).resolve())
    for name, (_, reply) in answers.items():
        print(name, reply.strip())
    for tokenizer in ("cl100k_base", "o200k_base"):
        enc = tiktoken.get_encoding(tokenizer)
        print(tokenizer, "request reply")
        counts = {}
        for name, pair in answers.items():
            counts[name] = [len(enc.encode_ordinary(text)) for text in pair]
            print(name, *counts[name])
        for method in ["manual", "direct"]:
            print(method, sum(sum(c) for name, c in counts.items() if name.startswith(method + "/")))
