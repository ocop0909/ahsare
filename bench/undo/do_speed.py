"""What `ahsare do` costs on a folder of many small files (docs/DESIGN_V92.md).

    python3 bench/undo/do_speed.py <ahsare> [files]

Makes a folder of its own, runs a command that changes nothing, one that removes everything,
and the undo; checks that every file is back.
"""

import hashlib
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

exe = str(Path(sys.argv[1]).resolve())
files = int(sys.argv[2]) if len(sys.argv) > 2 else 40_000


def state(root):
    h = hashlib.sha256()
    for p in sorted(root.rglob("*")):
        h.update(str(p.relative_to(root)).encode())
        if p.is_file():
            h.update(p.read_bytes())
    return h.hexdigest()


with tempfile.TemporaryDirectory() as d:
    work = Path(d) / "project"
    for i in range(files):
        p = work / "node_modules" / f"p{i // 40}" / f"f{i}.js"
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(f"module {i}\n" * 60)
    env = dict(os.environ, AHSARE_UNDO_DIR=str(Path(d) / "runs"))
    before = state(work)

    def timed(what, *args):
        start = time.perf_counter()
        r = subprocess.run([exe, *args], cwd=work, env=env, capture_output=True, text=True)
        print(f"{what:34} {time.perf_counter() - start:6.2f} s  {(r.stdout + r.stderr).strip().splitlines()[-1:]}")
        assert r.returncode == 0, r.stderr

    timed("do true, the first time", "do", "true")
    time.sleep(3)
    timed("do true, a second time", "do", "true")
    timed("do true, a third time", "do", "true")
    timed("do rm -rf node_modules", "do", "rm", "-rf", "node_modules")
    assert not (work / "node_modules").exists()
    timed("undo", "undo")
    print(f"{files} files:", "every file is back" if state(work) == before else "DIFFERENT")
    sys.exit(state(work) != before)
