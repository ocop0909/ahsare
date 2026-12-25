"""Count all requests and replies for matched edits using a GitHub-built CLI."""
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

import tiktoken


def trial(binary, size, batch, retry):
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "shop"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
                   AHSARE_UNDO_DIR=str(Path(work) / "undo"), AHSARE_UNDO="1")
        original = {}
        for i in range(size):
            text = (f"# @id S{i}\nfn ship{i}(premium: Bool, total: Int) -> Bool:\n"
                    "    return premium and total >= 500\n")
            original[root / f"shop{i}.ahs"] = text.encode()
        for path, data in original.items():
            path.write_bytes(data)
        policy = "".join(f"never @id:S{i} premium=false=>true\n" for i in range(size))
        (root / "ahsare.never").write_bytes(policy.encode())
        pairs = []

        def call(*args, stdin="", error=None, count=True):
            proc = subprocess.run([binary, *args], input=stdin, cwd=root, env=env,
                                  text=True, timeout=30, capture_output=True)
            if error:
                assert proc.returncode and error in proc.stderr and not proc.stdout, proc
            else:
                assert not proc.returncode and not proc.stderr, proc
            if count:
                cmd = shlex.join(["ahsare", *args])
                pairs.append((cmd + ("\n" + stdin if stdin else ""), proc.stdout + proc.stderr))
            return proc.stdout.strip()

        good = "premium=true,total=300..499=>true"
        bad = "premium=true,total=300..500=>true"

        def single(i, spec):
            return ["delta", f"@id:S{i}", "total>=500", "300", "--preserve", spec]

        def request(first):
            return "".join(f"change @id:S{i} {good if i else first}\n" for i in range(size))

        if retry:
            if batch:
                call("change", "-", "--save", stdin=request(bad), error="E_PRESERVE")
            else:
                call(*single(0, bad), error="E_PRESERVE")
            assert all(p.read_bytes() == data for p, data in original.items())

        if batch:
            preview = call("change", "-", "--save", stdin=request(good))
            assert f"proved={size} " in preview
            revision = preview.split()[0]
            assert call("change", "--apply", revision) == "applied " + revision
        else:
            for i in range(size):
                args = single(i, good)
                preview = call(*args)
                assert "preserve=proved" in preview, preview
                revision = preview.split()[0]
                assert call(*args, "--apply", revision).startswith("applied " + revision)

        assert all(p.read_bytes() == data.replace(b">= 500", b">= 300")
                   for p, data in original.items())
        # Undo and byte comparison are harness checks outside the priced task.
        for _ in range(1 if batch else size):
            call("undo", count=False)
        assert all(p.read_bytes() == data for p, data in original.items())
        return pairs


if __name__ == "__main__":
    encodings = [tiktoken.get_encoding(n) for n in ("cl100k_base", "o200k_base")]
    print("files retry method calls cl100k_req cl100k_rep cl100k_total o200k_req o200k_rep o200k_total")
    for size in (1, 4, 12):
        for retry in (0, 1):
            for batch in (False, True):
                pairs = trial(Path(sys.argv[1]).resolve(), size, batch, retry)
                costs = []
                for enc in encodings:
                    req, rep = [sum(len(enc.encode_ordinary(text)) for text in part)
                                for part in zip(*pairs)]
                    costs.extend((req, rep, req + rep))
                print(size, retry, "change" if batch else "delta", len(pairs), *costs)
