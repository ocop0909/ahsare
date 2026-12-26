"""Non-overlapping retrieval check. Ground truth stays out of both rankers."""

import json
import re
import subprocess
from collections import Counter
from pathlib import Path

import pyarrow.parquet as pq
from cases import ROOT, digest, raw_file, select
from search import CLI, LIMIT, context


def fresh():
    first = {r["instance_id"] for r in select()}
    for r in pq.read_table(ROOT / "data.parquet").to_pylist():
        p = r["patch"]
        if (
            r["instance_id"] in first
            or p.count("diff --git") != 1
            or p.count("\n@@ ") != 1
            or ".py\n@@" not in p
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
        yield {**r, "path": path}


def measure(r):
    result = {"id": r["instance_id"], "base": r["base_commit"]}
    removed = {
        s[1:].strip()
        for s in r["patch"].splitlines()[3:]
        if s.startswith("-") and s[1:].strip()
    }
    if not removed:
        return {**result, "excluded": "no deletion"}
    file = raw_file(r)
    root = file.parents[len(Path(r["path"]).parts) - 1]
    source = file.read_bytes()
    text = source.decode()
    frequencies = Counter(s.strip() for s in text.splitlines())
    wanted = [
        s.strip()
        for s in text.splitlines()
        if s.strip() in removed and frequencies[s.strip()] == 1
    ]
    if not wanted:
        return {**result, "excluded": "no unique deletion"}
    result.update(source=digest(source), unique=len(wanted))
    issue = r["problem_statement"]
    views = {
        name: context(root, r["path"], issue, arm)
        for name, arm in [
            ("bm25_title", "bm25"),
            ("look_title", "ahsare"),
            ("bm25_full", "bm25_full"),
            ("issue", "issue"),
        ]
    }
    for arm, view in views.items():
        assert len(view.encode()) <= LIMIT
        shown = {s.strip() for s in view.splitlines()}
        tokens = (
            int(
                subprocess.check_output(
                    [CLI, "tokens", "o200k_base"], input=view.encode()
                )
            )
            if view
            else 0
        )
        result[arm] = {
            "visible": wanted[0] in shown,
            "hits": len(shown.intersection(wanted)),
            "bytes": len(view.encode()),
            "tokens": tokens,
            "view": digest(view.encode()),
        }
    return result


if __name__ == "__main__":
    rows = list(fresh())
    assert len(rows) == 209
    for r in rows:
        print(json.dumps(measure(r)), flush=True)
