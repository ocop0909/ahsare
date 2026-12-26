"""Public snapshot. Store third-party files in the runner's temp directory only."""

import hashlib
import os
import re
import subprocess
from pathlib import Path

DATA = "https://huggingface.co/datasets/princeton-nlp/SWE-bench_Verified/resolve/c104f840cc67f8b6eec6f759ebc8b2693d585d4a/data/test-00000-of-00001.parquet"
DIGEST = "a45b1fe4e2f0c8390b2b2938ac83e92ed5979000856808f3679c07812e9e6dcd"
ROOT = Path(os.environ["FIELD"]).resolve()
ROOT.mkdir(exist_ok=True, parents=True)


def fetch(url, dest):
    if not dest.exists():
        part = dest.with_suffix(".partial")
        subprocess.run(
            [
                "curl",
                "-fsSL",
                "--retry",
                "4",
                "--retry-all-errors",
                "--max-time",
                "180",
                url,
                "-o",
                part,
            ],
            check=True,
        )
        part.rename(dest)
    return dest


def digest(data):
    return hashlib.sha256(data).hexdigest()


def select():
    import pyarrow.parquet as pq

    snapshot = fetch(DATA, ROOT / "data.parquet")
    assert digest(snapshot.read_bytes()) == DIGEST
    selected = []
    for r in pq.read_table(snapshot).to_pylist():
        p = r["patch"]
        if not (
            p.count("diff --git") == 1
            and p.count("\n@@ ") == 1
            and ".py\n@@" in p
            and p.count("\n-") == p.count("\n+") == 2
        ):
            continue
        path = p.splitlines()[2][6:]
        assert (
            re.fullmatch(r"[A-Za-z0-9_./-]+\.py", path)
            and ".." not in path
            and not path.startswith("/")
        )
        assert re.fullmatch(r"[0-9a-f]{40}", r["base_commit"])
        assert re.fullmatch(r"[a-zA-Z0-9_-]+/[a-zA-Z0-9_-]+", r["repo"])
        selected.append({**r, "path": path})
    assert len(selected) == 71
    return selected


def targets():
    subset = [r for r in select() if r["repo"] == "sympy/sympy"]
    assert len(subset) == 17
    return subset


def raw_file(r):
    path = ROOT / "files" / r["instance_id"] / r["path"]
    path.parent.mkdir(parents=True, exist_ok=True)
    return fetch(
        "https://raw.githubusercontent.com/"
        + r["repo"]
        + "/"
        + r["base_commit"]
        + "/"
        + r["path"],
        path,
    )
