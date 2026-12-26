"""Rebuild both policies' chosen patches. Reveal gold only in this offline audit."""

import ast
import json

from batch import HERE, batch
from context import digest, pack
from env import check, grade, suite
from guarded_edit import Guard
from improved import locate
from localize import reproducer
from preserve import preserve


def functions(data):
    return {
        f.name: ast.dump(f)
        for f in ast.parse(data).body
        if isinstance(f, ast.FunctionDef)
    }


def neighbors(root, c, path, before, gold, data):
    old = functions(before)
    changed = {
        k
        for candidate in (gold, data)
        for k, v in functions(candidate).items()
        if old.get(k) != v
    }
    if not changed:
        return None

    def sample(blob):
        (root / path).write_bytes(blob)
        state = check(root, c, "edges", path, json.dumps(sorted(changed)), c["test"])
        return state.get("edges", {}) if state["code"] in (0, 1) else {}

    try:
        # Keep only repeatable outcomes in all three versions.
        samples = []
        for blob in (before, gold, data):
            a = sample(blob)
            if not a:
                return None
            b = sample(blob)
            samples.append({k: v for k, v in a.items() if b.get(k) == v})
    finally:
        (root / path).write_bytes(before)
    original, reference, proposal = samples
    common = sorted(original.keys() & reference.keys() & proposal.keys())
    if not common:
        return None
    return {
        "calls": len(common),
        "before": sum(original[k] != reference[k] for k in common),
        "after": sum(proposal[k] != reference[k] for k in common),
        "digests": [
            digest(json.dumps([(k, r[k]) for k in common]).encode()) for r in samples
        ],
    }


def audit(c, root):
    test = c["test"]
    trace = check(root, c, "trace", test)
    if trace["code"] == 124:
        failed = check(root, c, "focus", test)["failed"]
        trace = check(root, c, "trace", *failed[:3])
    top = []
    if trace["code"] == 1 and trace["failed"] and not trace["counts"].get("collection"):
        sample = reproducer(root, test, trace["failed"])
        ranked = locate(root, test, trace, sample)
        top = list(dict.fromkeys(r[0] for _, r in ranked))[:5]
    target, gold = grade(c)
    out = {"top": top, "target": target, "reference": digest(gold)}
    cache = {}
    for name in ("frozen", "assist"):
        row = rows[name][c["fix"]]
        assert row["target"] == target and row["reference"] == digest(gold)
        arm = row["lean"]
        if "selected" not in arm:
            continue
        path = arm.get("path", row["top"][0])
        last = arm["trials"][-1]
        assert path in row["top"][:2]
        p = root / path
        before = p.read_bytes()
        assert digest(before) == row["source"]
        data = Guard(before, arm["visible"]).apply(
            json.dumps(arm["selected"]["answer"])
        )
        assert digest(data) == last["candidate"]
        key = (path, digest(data))
        if key not in cache:
            try:
                assert pack(root, p, data) == last["payload"]
                cache[key] = {
                    "candidate": digest(data),
                    "sameAST": path == target
                    and ast.dump(ast.parse(gold)) == ast.dump(ast.parse(data)),
                    "focus": check(root, c, "focus", test),
                    "suite": check(root, c, "suite", suite(c)),
                    "preserve": preserve(root, c, path, before, data),
                    "neighbors": neighbors(root, c, path, before, gold, data)
                    if path == target
                    else None,
                }
            finally:
                p.write_bytes(before)
        out[name] = cache[key]
    return out


if __name__ == "__main__":
    rows = {
        name: {
            r["id"]: r
            for r in map(
                json.loads,
                (HERE / "results" / (name + ".jsonl")).read_text().splitlines(),
            )
        }
        for name in ("frozen", "assist")
    }
    batch(json.loads((HERE / "selected.json").read_text()), audit)
