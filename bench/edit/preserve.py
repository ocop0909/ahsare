"""Count CLI requests and responses for policy previews using a prebuilt CLI.

Run python3 bench/edit/preserve.py /path/to/ahsare with tiktoken installed.
No generated program runs and no change is applied.
"""
from pathlib import Path
import os
import shlex
import subprocess
import sys
import tempfile

import tiktoken


POLICY = "premium=true,amount=300..499=>true"
SOURCE = """# @id F82
fn free(premium: Bool, amount: Int) -> Bool:
    return premium and amount >= 500
"""


def measure(binary):
    rows = {}
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "shop"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"))
        path = root / "shop.ahs"

        def preview(label, source, spec, expected, success=False):
            path.write_text(source, encoding="utf-8")
            original = path.read_bytes()
            args = ["delta", "@id:F82", "amount>=500", "300", "--preserve", spec]
            out = subprocess.run([binary, *args], cwd=root, env=env, text=True,
                                 timeout=30, capture_output=True)
            assert (out.returncode == 0) == success, out
            assert not (out.stderr if success else out.stdout), out
            response = out.stdout if success else out.stderr
            assert expected in response, response
            assert path.read_bytes() == original
            rows[label] = (shlex.join(["ahsare", *args]), response)

        preview("match", SOURCE, POLICY, "preserve=proved scope=return cells=6", True)
        preview("wrong_bound", SOURCE, POLICY.replace("499", "498"),
                "amount=499 expected=same got=false->true")
        preview("extra_guard", SOURCE.replace(">= 500", ">= 500 and amount != 401"),
                POLICY, "amount=401 expected=false->true got=false->false")
        preview("side_effect", SOURCE.replace("return", "print(amount)\n    return"),
                POLICY, "E_UNPROVEN")
        preview("same", SOURCE.replace(">= 500", ">= 500 and amount < 200"),
                "same", "preserve=proved scope=return", True)
    return rows


if __name__ == "__main__":
    answers = measure(Path(sys.argv[1]).resolve())
    for name, (_, reply) in answers.items():
        print(name, reply.strip())
    for tokenizer in ("cl100k_base", "o200k_base"):
        enc = tiktoken.get_encoding(tokenizer)
        print(tokenizer, "request reply")
        for name, pair in answers.items():
            print(name, *(len(enc.encode_ordinary(text)) for text in pair))
