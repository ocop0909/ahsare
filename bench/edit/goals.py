"""Reproduce the two-vocabulary cost and checked compression fixtures."""

import json
import os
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
        other = Path(work) / "other"
        env = dict(
            os.environ,
            AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
            AHSARE_UNDO_DIR=str(Path(work) / "runs"),
        )
        ids = ["@id:S" + str(i) for i in range(8)]
        for app in [root, other]:
            (app / ".git").mkdir(parents=True)
            (app / "main.ahs").write_text(
                "".join(
                    f"# @id S{i}\nfn ship{i}(p: Bool, n: Int) -> Bool:\n    return p and n >= {500 if i < 7 else 400}\n"
                    for i in range(8)
                ),
                encoding="utf-8",
            )

        def call(*args, error=None, cwd=root):
            words = list(args)
            if args[0] != "native":
                words.extend(["--encoding", encoding])
            p = subprocess.run(
                [binary, "agent", *words],
                cwd=cwd,
                env=env,
                capture_output=True,
                text=True,
                timeout=60,
                check=False,
            )
            if error:
                assert p.returncode and error in p.stderr and not p.stdout, p
            else:
                assert not p.returncode and not p.stderr, p
            return p.stdout.rstrip("\n")

        packed = call("native", "pack", *ids)
        plain = [call("native", "pack", target) for target in ids]
        groups = json.loads(packed)
        assert [x[0] for x in groups] == [ids[:-1], ids[-1:]]
        separate = sum(cost(x + "\n") for x in plain)
        shared = cost(packed + "\n")
        assert shared < separate
        specs = [f"p=true,n={n}..499=>true" for n in (300, 301, 302, 303)]
        call("define", "vip", specs[0], "--tokens", "1", error="E_BUDGET")
        call("expand", "~vip", error="E_ALIAS")
        assert call("define", "vip", specs[0]) == "~vip"
        assert call("expand", "~vip") == specs[0]
        call("expand", "~vip", cwd=other, error="E_ALIAS")
        assert call("encode", specs[0]) == "~vip"
        assert call("preview", ids[0], "~vip") == call("preview", ids[0], specs[0])

        def estimate(model):
            return json.loads(call("estimate", model, ids[0], "~vip", *specs[1:]))

        cold = estimate("small")
        data = cold["methods"]
        best = cold["best"]
        assert data[best]["per_pass"] == min(v["input"] + v["max_reply"] for v in data.values())
        chosen = json.loads(call("choose", "small", ids[0], *specs))
        assert chosen["method"] == best and cost(chosen["prompt"]) == data[best]["input"]
        call("outcome", "small", best, "fail", "500", "90")
        assert estimate("small")["best"] != best and estimate("other")["best"] == best
        for method in ["plain", "regions"]:
            call("outcome", "keys-demo", method, "fail", "200", "30")
        call("outcome", "keys-demo", "keys", "pass", "45", "1")
        picked = json.loads(call("choose", "keys-demo", ids[0], *specs))
        assert picked["method"] == "keys"
        assert call("select", picked["ref"], "A") == call("preview", ids[0], specs[0])
        print(encoding, separate, shared, cost(specs[0]), cost("~vip"), data)


if __name__ == "__main__":
    for name in ("cl100k_base", "o200k_base"):
        trial(Path(sys.argv[1]).resolve(), name)
