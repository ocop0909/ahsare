"""One standalone deterministic solver. Input is a disposable checkout and test module."""

import json
import sys
from pathlib import Path

from expand import options
from localize import reproducer
from runner import check, digest, passed
from solve import patch, try_one


def solve(root, test):
    old = check(root, "trace", test)
    lines = old.pop("hits", [])
    assert lines and old["code"] == 1 and old["failed"]
    example = reproducer(root, test, old["failed"])
    ranked, pool = options(root, lines, example, include_aliases=True)
    for position, (i, new) in enumerate(pool[:40], 1):
        entry = {}
        if (
            try_one(root, test, old["failed"], ranked, i, new, entry, True)
            != "selected"
        ):
            continue
        path, no, _ = ranked[i][1]
        before = (root / path).read_bytes()
        candidate = patch(root, path, no, new)
        assert digest(candidate) == entry["candidate"]
        (root / path).write_bytes(candidate)
        try:
            suite = check(root, "suite", test.split("/")[0])
            assert passed(suite)
        finally:
            (root / path).write_bytes(before)
        return {
            "path": path,
            "line": no,
            "attempts": position,
            "candidate": digest(candidate),
            "original": digest(before),
            "suite": suite["counts"],
            "failuresBefore": len(old["failed"]),
        }
    raise RuntimeError("No candidate passed")


if __name__ == "__main__":
    print(json.dumps(solve(Path(sys.argv[1]).resolve(), sys.argv[2])))
