"""Reconstruct selected edits with no search and compare against isolated outcomes."""

import ast
import json

from context import digest, pack
from env import check, grade, suite
from field import HERE, run
from guarded_edit import Guard
from memory import load, proposals
from preserve import preserve


def verify(c, root):
    row = lookup[c["fix"]]
    target, gold = grade(c)
    assert target == row["target"] and digest(gold) == row["reference"]
    summary = {}
    cache = {}
    for name in ("prior", "memory"):
        result = row[name]
        arm = result["lean"]
        if "selected" not in arm:
            continue
        path = arm["path"]
        p = root / path
        old = p.read_bytes()
        last = arm["trials"][-1]
        assert digest(old) == result["source"] and path in result["top"][:2]
        data = Guard(old, arm["visible"]).apply(json.dumps(arm["selected"]["answer"]))
        assert digest(data) == last["candidate"]
        if last["kind"].startswith("learn/"):
            n = arm["selected"]["answer"]["edits"][0]["line"]
            assert any(
                k == last["kind"] and d == data
                for k, _, d in proposals(Guard(old, [n]), [n], library)
            )
        same = path == target and ast.dump(ast.parse(gold)) == ast.dump(ast.parse(data))
        assert same == result["sameAST"]
        key = (path, digest(data))
        if key not in cache:
            try:
                assert pack(root, p, data) == last["payload"]
                cache[key] = {
                    "candidate": digest(data),
                    "focus": check(root, c, "focus", c["test"]),
                    "suite": check(root, c, "suite", suite(c)),
                    "preserve": preserve(root, c, path, old, data),
                }
            finally:
                p.write_bytes(old)
        summary[name] = cache[key]
    return summary


if __name__ == "__main__":
    lookup = {
        r["id"]: r
        for r in map(
            json.loads, (HERE / "results/compare.jsonl").read_text().splitlines()
        )
    }
    library = load(HERE / "results/rules.json")
    selected = [
        r["index"]
        for r in lookup.values()
        if any("selected" in r[k]["lean"] for k in ("prior", "memory"))
    ]
    run(selected, verify)
