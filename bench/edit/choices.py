"""Measure checked draft completion with a prebuilt CLI, without executing Ahsare code.

Run python3 bench/edit/choices.py /path/to/ahsare with tiktoken installed.
"""
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

import tiktoken

RULES = """fn high(n: Int) -> Bool:
    return n >= 500

fn low(n: Int) -> Bool:
    return n >= 300

fn log_order(n: Int) -> Bool:
    print(n)
    return true

fn label(s: Str) -> Bool:
    return false
"""
DRAFT = """import "rules" as r
# @id SHIP
fn ship(total: Int) -> Bool:
    return ?
"""


def measure(binary):
    rows = {}
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "shop"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"))
        sources = {"rules.ahs": RULES, "app.ahs": DRAFT}
        for path, text in sources.items():
            (root / path).write_bytes(text.encode())

        def query(label, *opts, error=None):
            args = ["choices", "@id:SHIP", *opts]
            out = subprocess.run([binary, *args], cwd=root, env=env, text=True,
                                 timeout=30, capture_output=True)
            if error:
                assert out.returncode and error in out.stderr and not out.stdout, out
                reply = out.stderr
            else:
                assert not out.returncode and not out.stderr, out
                reply = out.stdout
            assert all((root / p).read_bytes() == text.encode() for p, text in sources.items())
            rows[label] = (shlex.join(["ahsare", *args]), reply)
            return reply

        answer = query("ask")
        assert answer == "r.high(total)\nr.low(total)\nask total=300 1=false 2=true\n", answer
        for expected, name in (("true", "low"), ("false", "high")):
            result = query(expected, "--case", f"total=300=>{expected}")
            assert result == f"r.{name}(total)\n", result
        schema = query("schema", "--case", "total=300=>true", "--schema")
        assert json.loads(schema) == {"type": "string", "enum": ["r.low(total)"]}
        query("no_choice", "--case", "total=1=>true", error="E_NO_CHOICE")
        query("over_budget", "--bytes", "8", error=f"E_BUDGET need={len(answer.encode())}")
        query("bad_case", "--case", "total=false=>false", error="E_CASE")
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
