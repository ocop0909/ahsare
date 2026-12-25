"""Measure checked shipping edits in separate CLI processes with a prebuilt CLI.

python3 bench/edit/callers.py /path/to/ahsare     # requires tiktoken
"""
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

import tiktoken


RULE = """# @id S1
fn free(premium: Bool, amount: Int) -> Bool:
    return premium and amount >= 500
"""
CART = """import "rules" as rates
fn quote(n: Int, member: Bool) -> Bool:
    return rates.free(member, n)
"""
APP = """import "cart" (quote)
# @id REG
fn regular(total: Int) -> Bool:
    return quote(total, false)
# @id VIP
fn special(total: Int) -> Bool:
    return quote(total, true)
"""


def measure(binary):
    rows = {}
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "shop"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
                   AHSARE_UNDO_DIR=str(Path(work) / "undo"), AHSARE_MCP_ROOT=str(root))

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
                rows[label] = (shlex.join(["ahsare", *args]), reply)
            return reply

        def write(path, source):
            (root / path).write_text(source, encoding="utf-8")

        def contents():
            return {p.name: p.read_bytes() for p in root.glob("*.ahs")}

        write("rules.ahs", RULE)
        write("cart.ahs", CART)
        write("app.ahs", APP)
        before = contents()
        edit = ["delta", "@id:S1", "amount>=500"]
        checks = ["--caller", "@id:REG", "same", "--caller", "@id:VIP", "total=300..499=>true"]
        error = call("remember", *edit, "299", *checks, "--remember", error="E_PRESERVE")
        assert "total=299" in error and "caller=@id:VIP saved=" in error
        assert contents() == before
        saved = json.loads(call(None, "memory", "cases", "--json"))
        assert len(saved) == 1
        assert next(iter(saved.values())) == {"id": "VIP", "check": {"inputs": {"total": 299}, "expected": False}}
        call(None, "memory", "save")
        assert "passed=1" in call("replay", "memory", "test")
        call("repeat", *edit, "299", error="E_REGRESSION")
        ok = call("preview", *edit, "300", *checks)
        assert "callers=proved:2 cases=1" in ok
        revision = ok.split()[0]
        write("cart.ahs", CART + "# changed\n")
        call(None, *edit, "300", *checks, "--apply", revision, error="E_STALE")
        assert (root / "rules.ahs").read_bytes() == before["rules.ahs"]
        write("cart.ahs", CART)
        receipt = call("apply", *edit, "300", *checks, "--apply", revision)
        assert receipt == f"applied {revision} callers=proved:2 cases=1\n"
        assert contents() == {**before, "rules.ahs": RULE.replace("500", "300").encode()}
        assert "passed=1" in call(None, "memory", "test")
        call(None, "undo")
        assert contents() == before
        write("app.ahs", APP.replace("special(", "priority("))
        assert "passed=1" in call(None, "memory", "test")
        call(None, *edit, "299", error="E_REGRESSION")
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
