"""Measure exact BPE budgets, reference reuse, metering and project isolation."""

import json
import os
import shlex
import subprocess
import sys
import tempfile
from pathlib import Path

import tiktoken


def trial(binary, name):
    enc = tiktoken.get_encoding(name)

    def cost(text):
        return len(enc.encode_ordinary(text))

    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "app"
        (root / ".git").mkdir(parents=True)
        other = Path(work) / "other"
        (other / ".git").mkdir(parents=True)
        env = dict(
            os.environ,
            AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
            AHSARE_UNDO_DIR=str(Path(work) / "undo"),
        )
        source = (
            "# @id S\nfn ship(p: Bool, n: Int) -> Bool:\n    return p and n >= 500\n"
            "# @id VIP\nfn vip(n: Int) -> Bool:\n    return ship(true,n)\n"
        )
        source += "".join(
            f"fn buyer{i}(n: Int) -> Bool:\n    return ship(false,n)\n" for i in range(24)
        )
        for folder in [root, other]:
            (folder / "app.ahs").write_text(source, encoding="utf-8")
            (folder / "ahsare.never").write_text("never @id:VIP n=..299=>true\n", encoding="utf-8")
        sent = received = failures = calls = 0

        def call(*args, error=None, cwd=root):
            nonlocal sent, received, failures, calls
            words = ["agent", "--encoding", name, *args]
            p = subprocess.run(
                [binary, *words],
                cwd=cwd,
                env=env,
                text=True,
                timeout=60,
                check=False,
                capture_output=True,
            )
            if error:
                assert p.returncode and error in p.stderr and not p.stdout, p
            else:
                assert not p.returncode and not p.stderr, p
            if cwd == root and args[0] != "cost":
                sent += cost(shlex.join(["ahsare", *words]))
                received += cost(p.stdout + p.stderr)
                calls += 1
                failures += int(p.returncode != 0)
            return p.stdout if not error else p.stderr

        full = call("context", "ship")
        assert "return " not in full and "buyer23" in full and "VIP" in full
        call("context", "@id:S", "--tokens", "2", error="E_BUDGET")
        args = ["context", "@id:S", "--tokens", "165"]
        short = call(*args)
        assert cost(short) <= 165 and '"never"' in short and "buyer23" not in short
        known = short.split()[0].split("=")[1]
        repeated = call(*args, "--known", known)
        assert repeated == f"same {known}\n"
        call("note", "@id:S", "özel teslimat", "--tokens", "1", error="E_BUDGET")
        assert json.loads(call("history", "@id:S")) == []
        call("handoff", "next", "verify thresholds")
        call("note", "@id:S", "özel teslimat")
        assert "özel teslimat" in call(*args, "--known", known)
        assert json.loads(call("history", "@id:S", cwd=other)) == []
        assert "özel teslimat" in call("resume", "next")
        assert "ship(" in call("meter", "--", "context", "@id:S")
        call("meter", "--", "change", "@id:S", "n=1=>true", "--save", error="E_READ_ONLY")
        rows = json.loads(call("cost"))
        assert all(r["unit"] == name for r in rows)
        observed = [sum(r[f] for r in rows) for f in ("request", "reply", "failed", "calls")]
        assert observed == [sent, received, failures, calls], (
            observed,
            sent,
            received,
            failures,
            calls,
        )
        print(
            name,
            "full",
            cost(full),
            "budgeted",
            cost(short),
            "same",
            cost(repeated),
            "ledger",
            *observed,
        )


if __name__ == "__main__":
    for tokenizer in ("cl100k_base", "o200k_base"):
        trial(Path(sys.argv[1]).resolve(), tokenizer)
