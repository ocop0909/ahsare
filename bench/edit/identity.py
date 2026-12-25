"""Measure stable addresses and import review on a generated project, with no model calls.

Run python3 bench/edit/identity.py /path/to/ahsare [file-count] with tiktoken installed.
"""
from pathlib import Path
import json
import os
import subprocess
import sys
import tempfile

import tiktoken


def measure(binary, count):
    if not 3 <= count <= 10000:
        raise ValueError("use 3 to 10000 files")
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "shop"
        (root / "lib").mkdir(parents=True)
        (root / ".git").mkdir()
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
                   AHSARE_UNDO_DIR=str(Path(work) / "undo"))

        def call(*args, error=None):
            p = subprocess.run([binary, *args], cwd=root, env=env, text=True,
                               capture_output=True, timeout=60)
            if error:
                assert p.returncode and error in p.stderr and not p.stdout, p
            else:
                assert not p.returncode, p
            return p.stdout

        def write(file, text):
            (root / file).write_text(text, encoding="utf-8")

        def rule(name):
            return (f"# @id F82\nfn {name}(premium: Bool, amount: Int) -> Bool:\n"
                    "    return premium and amount >= 500\n")

        def checkout(path, name):
            return (f'import "{path}" as freight\nfn checkout(n: Int) -> Bool:\n'
                    f"    return freight.{name}(true, n)\n")

        write("lib/shop.ahs", rule("free"))
        write("cart.ahs", checkout("lib/shop", "free"))
        write("orders.ahs", 'import "cart" (checkout)\nfn order(n: Int) -> Bool:\n    return checkout(n)\n')
        # Same function name in unrelated files must not create spurious calls.
        for i in range(count - 3):
            write(f"other_{i}.ahs", "fn free(n: Int) -> Bool:\n    return n >= 500\n")
        saved = call("memory", "save")
        unchanged = call("memory")
        original = call("context", "@id:F82")
        if count > 3:
            call("context", "@free", error="E_AMBIGUOUS")
        impact = call("memory", "impact", "@id:F82")
        assert "review=cart.ahs:checkout,orders.ahs:order\n" in impact
        assert "unchecked=0" in impact
        call("memory", "impact", "@id:F82", "--bytes", str(len(impact.encode()) - 1), error="E_BUDGET")
        assert impact == call("memory", "impact", "@id:F82", "--bytes", str(len(impact.encode())))
        edit = ["delta", "@id:F82", "premium&amount>=500", "300", "--apply"]
        call(*edit, original.split()[0])
        changed = call("memory")
        data = json.loads(call("memory", "--json"))
        assert data["source_files"] == count and data["changed_files"] == 1
        assert data["files"][0]["review"] == ["cart.ahs:checkout", "orders.ahs:order"]
        call("undo")
        assert call("memory") == unchanged
        assert (root / "lib/shop.ahs").read_bytes() == rule("free").encode()
        (root / "lib/shop.ahs").unlink()
        write("rates.ahs", rule("waive"))
        write("cart.ahs", checkout("rates", "waive"))
        call(*edit, original.split()[0], error="E_STALE")
        moved = call("memory")
        assert "moved @id:F82 lib/shop.ahs:free -> rates.ahs:waive" in moved
        assert "waive(" in call("context", "@id:F82")
        assert "rates.ahs:2 waive" in call("memory", "find", "@id:F82")
        write("copy.ahs", rule("waive"))
        call("context", "@id:F82", error="E_AMBIGUOUS")
        return {"save": saved, "unchanged": unchanged, "impact": impact, "changed": changed,
                "move_rename": moved}


if __name__ == "__main__":
    replies = measure(Path(sys.argv[1]).resolve(), int(sys.argv[2]) if len(sys.argv) > 2 else 1000)
    for name, response in replies.items():
        print(name, response.strip())
    for encoding in ("cl100k_base", "o200k_base"):
        enc = tiktoken.get_encoding(encoding)
        print(encoding, {k: len(enc.encode_ordinary(v)) for k, v in replies.items()})
