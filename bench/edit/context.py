"""Measure standalone source queries and check the shipping example with a prebuilt CLI.

python3 bench/edit/context.py /path/to/ahsare     # requires tiktoken
"""
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

import tiktoken

ROOT = Path(__file__).resolve().parents[2]
BIN = Path(sys.argv[1]).resolve()


def run(*args, cwd=ROOT):
    result = subprocess.run([BIN, *args], cwd=cwd, capture_output=True, text=True,
                            timeout=30, env={**os.environ, "AHSARE_UNDO_DIR": str(cwd / ".undo")})
    if result.returncode:
        raise RuntimeError((args, result.stderr, result.stdout))
    return result.stdout


def shipping():
    amounts = [299, 300, 499, 500]
    cases = [(p, a) for p in (False, True) for a in amounts]
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        path = root / "shop.ahs"
        src = ("fn free(premium: Bool, amount: Int) -> Bool:\n"
               "    return premium and amount >= 500\n"
               "fn main():\n" + "".join(
                   f"    print(free({str(p).lower()}, {a}))\n" for p, a in cases))
        path.write_text(src, encoding="utf-8")
        original = path.read_bytes()
        for limit in (500, 300):
            if limit == 300:
                rev = run("context", path.name, "free", cwd=root).split()[0]
                run("delta", path.name, "free", "premium&amount>=500", "300", "--apply", rev, cwd=root)
            got = run("run", "--interp", "--no-return-value", path.name, cwd=root)
            want = [str(p and a >= limit).lower() for p, a in cases]
            assert got.lower().split() == want, (limit, got, want)
        run("undo", cwd=root)
        assert path.read_bytes() == original
        print("shipping: 8 cases before and after, undo byte-identical")


def measure():
    rows = []
    for stem in ("contracts", "fib_native", "finance_units", "word_freq"):
        file = f"examples/{stem}.ahs"
        source = (ROOT / file).read_text(encoding="utf-8")
        for name in re.findall(r"^fn (\w+)\(", source, re.M):
            look = run("look", file, name)
            context = run("context", file, name)
            assert name + "(" in context and len(context.encode()) <= 1024
            rows.append((file, name, source, look, context))
    for encoding in ("cl100k_base", "o200k_base"):
        enc = tiktoken.get_encoding(encoding)
        print(encoding, "file function full look context")
        counts = []
        for file, name, *texts in rows:
            sizes = [len(enc.encode_ordinary(t)) for t in texts]
            print(file, name, *sizes)
            counts.append(sizes)
        print("total", len(rows), *map(sum, zip(*counts)))
        print("context longer than look", sum(c > b for _, b, c in counts))


if __name__ == "__main__":
    shipping()
    measure()
