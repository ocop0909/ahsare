"""Look up a defect report in a known file, without giving either arm the diff."""

import json
import math
import os
import re
import subprocess
from collections import Counter
from pathlib import Path

from cases import digest, raw_file, select

CLI = str(Path(os.environ["AHSARE_CLI"]).resolve())
LIMIT = 4000
ARMS = ["bm25", "ahsare"]


def title(text):
    return " ".join(re.findall(r"[A-Za-z0-9_.]+", text.strip().splitlines()[0]))


def terms(text):
    return re.findall("[a-z0-9]+", re.sub(r"([a-z])([A-Z])", r"\1 \2", text).lower())


def windows(text, q):
    # Okapi BM25 on overlapping 21-line passages. Suppress duplicate source lines.
    lines = text.splitlines()
    chunks = [
        Counter(terms(" ".join(lines[i : i + 21]))) for i in range(0, len(lines), 10)
    ]
    n = len(chunks)
    mean = sum(map(Counter.total, chunks)) / n or 1
    df = Counter(k for doc in chunks for k in doc)
    words = sorted(set(terms(q)))

    def score(doc):
        normal = 1.2 * (0.25 + 0.75 * doc.total() / mean)
        return sum(
            math.log(1 + (n - df[w] + 0.5) / (df[w] + 0.5))
            * doc[w]
            * 2.2
            / (doc[w] + normal)
            for w in words
        )

    seen = set()
    out = bytearray()
    for j in sorted(range(n), key=lambda j: -score(chunks[j])):
        for k in range(10 * j, min(len(lines), 10 * j + 21)):
            if k in seen:
                continue
            prefix = (
                ("== line " + str(k + 1) + "\n")
                if k == 10 * j or k - 1 not in seen
                else ""
            )
            part = (prefix + lines[k] + "\n").encode()
            if len(out) + len(part) > LIMIT:
                return out.decode()
            out.extend(part)
            seen.add(k)
    return out.decode()


def context(root, path, issue, arm):
    q = title(issue)
    if arm in ("bm25", "bm25_full"):
        return windows((root / path).read_text(), q if arm == "bm25" else issue)
    if arm == "issue":
        p = subprocess.run(
            [CLI, "look", "--bytes", str(LIMIT), "--issue", path],
            cwd=root,
            input=issue.encode(),
            check=False,
            capture_output=True,
            timeout=30,
        )
        if p.returncode and not any(
            e in p.stderr for e in [b"E_NO_MATCH", b"E_BUDGET", b"E_ISSUE_SIZE"]
        ):
            raise RuntimeError(path, p.stderr.decode()[:160])
        assert len(p.stdout) <= LIMIT
        return p.stdout.decode()
    assert arm == "ahsare"
    p = subprocess.run(
        [CLI, "look", "--bytes", str(LIMIT), path, q],
        cwd=root,
        check=False,
        capture_output=True,
        timeout=30,
    )
    assert len(p.stdout) <= LIMIT
    return p.stdout.decode()


def old_text(patch):
    return next(s[1:].strip() for s in patch.splitlines()[3:] if s.startswith("-"))


def measure():
    for r in select():
        file = raw_file(r)
        root = file.parents[len(Path(r["path"]).parts) - 1]
        source = file.read_bytes()
        views = {
            arm: context(root, r["path"], r["problem_statement"], arm) for arm in ARMS
        }
        # Only the scorer reads the removed line.
        old = old_text(r["patch"])
        copies = sum(s.strip() == old for s in source.decode().splitlines())
        assert copies > 0
        result = {
            "id": r["instance_id"],
            "base": r["base_commit"],
            "source": digest(source),
            "copies": copies,
        }
        for arm, view in views.items():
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
                "visible": old in {s.strip() for s in view.splitlines()},
                "tokens": tokens,
                "bytes": len(view.encode()),
                "view": digest(view.encode()),
            }
        print(json.dumps(result), flush=True)


def repair_views():
    for r in select():
        if r["repo"] != "sympy/sympy":
            continue
        file = raw_file(r)
        root = file.parents[len(Path(r["path"]).parts) - 1]
        result = {"id": r["instance_id"], "source": digest(file.read_bytes())}
        for arm in ["bm25_full", "issue"]:
            view = context(root, r["path"], r["problem_statement"], arm)
            result[arm] = {
                "visible": old_text(r["patch"])
                in {s.strip() for s in view.splitlines()},
                "view": digest(view.encode()),
            }
        print(json.dumps(result))


if __name__ == "__main__":
    measure()
