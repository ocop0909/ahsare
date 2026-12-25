"""Reconstruct context deltas, independently price tool calls and audit feedback."""

import json
import os
import shlex
import subprocess
import sys
import tempfile
from pathlib import Path

import tiktoken


def trial(binary, encoding):
    enc = tiktoken.get_encoding(encoding)

    def cost(s):
        return len(enc.encode_ordinary(s))

    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "app"
        (root / ".git").mkdir(parents=True)
        env = dict(
            os.environ,
            AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
            AHSARE_UNDO_DIR=str(Path(work) / "undo"),
        )
        source = "# @id S\nfn ship(p: Bool, n: Int) -> Bool:\n    return p and n >= 500\n"
        source += "".join(
            f"# @id D{i}\nfn deal{i}(n: Int) -> Bool:\n    return ship(true,n)\n" for i in range(14)
        )
        path = root / "shop.ahs"
        path.write_text(source)
        (root / "ahsare.never").write_text("never @id:D0 n=..299=>true\n")
        ledger = 0

        def call(*args, error=None):
            nonlocal ledger
            words = ["agent", *args, "--encoding", encoding]
            p = subprocess.run(
                [binary, *words],
                cwd=root,
                env=env,
                text=True,
                capture_output=True,
                timeout=60,
                check=False,
            )
            if error:
                assert p.returncode and error in p.stderr and not p.stdout, p
            else:
                assert not p.returncode and not p.stderr, p
            if "--task" in args and error != "E_TASK_BUDGET":
                ledger += cost(shlex.join(["ahsare", *words])) + cost(p.stdout + p.stderr)
            return p.stdout

        def patch(records, reply):
            data = json.loads(reply)
            if "reset" in data:
                return data["reset"]
            rows = [row for i, row in enumerate(records) if i not in data["remove"]]
            for i, v in data["insert"]:
                rows.insert(i, v)
            return rows

        for line in [source, "a\t b\n\n", "çğış🛰️\n", "<|endoftext|>", "A" * 60, ""]:
            n = subprocess.check_output(
                [binary, "tokens", encoding], cwd=root, env=env, text=True, input=line, timeout=45
            )
            assert int(n) == cost(line), (line, n, cost(line))
        call("budget", "story", "20000")
        args = ["sync", "cart", "@id:S", "--task", "story"]
        start = call(*args)
        old = json.loads(start)
        assert any('"never"' in s for s in old["reset"])
        same = call(*args, "--known", old["ref"])
        assert patch(old["reset"], same) == old["reset"]
        call("note", "@id:S", "Recheck domestic orders.")
        delta = call(*args, "--known", old["ref"])
        rows = patch(old["reset"], delta)
        assert rows == json.loads(call("sync", "check", "@id:S"))["reset"]
        assert cost(delta) < cost(start)
        call(*args, "--known", old["ref"], error="E_STALE")
        call("failed", "@id:S", "expired issue")
        path.write_text(source.replace("500", "400"))
        change = call(*args, "--known", json.loads(delta)["ref"])
        now = patch(rows, change)
        assert now == json.loads(call("sync", "check", "@id:S"))["reset"]
        assert any("n>=400" in v for v in now) and not any("expired issue" in v for v in now)
        focus = call("sync", "cart", "@id:D0", "--known", json.loads(change)["ref"])
        assert patch(now, focus) == json.loads(call("sync", "check", "@id:D0"))["reset"]
        assert "deal13" not in str(patch(now, focus))
        assert ledger == json.loads(call("budget", "story"))["spent"]
        call("budget", "tiny", "47")
        call("note", "@id:S", "a long note " * 100, "--task", "tiny", error="E_TASK_BUDGET")
        assert "a long note" not in call("history", "@id:S")
        specs = [f"p=true,n={n}..399=>true" for n in [300, 305, 310, 315]]
        model = ["compact", "@id:S", *specs]
        initial = json.loads(call("choose", *model, "--learn"))
        ticket = initial["trial"]
        feedback = json.loads(call("judge", ticket, "invalid", specs[0]))
        assert not feedback["pass"] and feedback["tokens"] == cost(initial["prompt"]) + cost(
            "invalid"
        )
        call("judge", ticket, "invalid", specs[0], error="E_TRIAL")
        second = json.loads(call("choose", *model, "--learn"))
        assert initial["method"] != second["method"]
        answer = {"regions": specs[0], "plain": "change @id:S " + specs[0], "keys": "A"}[
            second["method"]
        ]
        assert json.loads(call("judge", second["trial"], answer, specs[0]))["pass"]
        print(
            encoding,
            "full, same, note delta, source delta, ledger",
            *(cost(s) for s in [start, same, delta, change]),
            ledger,
            initial["method"],
            second["method"],
        )


if __name__ == "__main__":
    for unit in ["cl100k_base", "o200k_base"]:
        trial(Path(sys.argv[1]).resolve(), unit)
