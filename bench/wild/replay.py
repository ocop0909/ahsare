"""Recompute localization, rebuild chosen bytes and regrade without inference."""

import ast
import json
import os

from context import digest, pack
from env import check, grade, run, suite
from guarded_edit import Guard
from improved import locate
from localize import reproducer
from report import records
from search import rank


def replay(c, root):
    test = c["test"]
    trace = check(root, c, "trace", test)
    if trace["code"] == 124:
        old = check(root, c, "focus", test)
        trace = check(root, c, "trace", *old["failed"][:3])
    top = []
    revised = []
    if trace["code"] == 1 and trace["failed"] and not trace["counts"].get("collection"):
        sample = reproducer(root, test, trace["failed"])
        ranked = rank(root, trace, sample)
        revised = list(
            dict.fromkeys(r[0] for _, r in locate(root, test, trace, sample))
        )[:5]
        top = list(dict.fromkeys(r[0] for _, r in ranked))[:5]
    target, gold = grade(c)
    results = []
    witness = None

    def additional(original, proposal):
        values = []
        try:
            for data in [original, gold, proposal]:
                (root / target).write_bytes(data)
                values.append(check(root, c, "witness")["values"])
        finally:
            (root / target).write_bytes(original)
        before, reference, actual = values
        assert len(actual) == len(reference) == len(before) > 0
        return {
            "calls": len(actual),
            "beforeDifferences": sum(
                a != b for a, b in zip(before, reference, strict=True)
            ),
            "afterDifferences": sum(
                a != b for a, b in zip(actual, reference, strict=True)
            ),
            "digest": [digest(json.dumps(value).encode()) for value in values],
        }

    for row, expected in [
        (r, top) for r in [*records("trials"), *records("explore")]
    ] + [(r, revised) for r in records("improved")]:
        if row["id"] != c["fix"]:
            continue
        assert target == row["target"] and digest(gold) == row["reference"]
        assert row["top"][:1] == expected[:1], (row["top"], expected)
        for key in ["wide", "lean"]:
            arm = row[key]
            if "selected" not in arm:
                continue
            last = arm["trials"][-1]
            path = root / expected[0]
            before = path.read_bytes()
            if "source" in row:
                assert digest(before) == row["source"]
            visible = arm.get("visible", range(1, before.count(b"\n") + 2))
            data = Guard(before, visible).apply(json.dumps(arm["selected"]["answer"]))
            assert digest(data) == last["candidate"]
            if row["index"] in (14, 62) and expected[0] == target:
                witness = additional(before, data)
            try:
                assert pack(root, path, data) == last["payload"]
                assert check(root, c, "focus", test) == arm["selected"]["focus"]
                assert check(root, c, "suite", suite(c)) == arm["suite"]
                results.append(
                    {
                        "candidate": last["candidate"],
                        "sameAST": expected[0] == target
                        and ast.dump(ast.parse(gold)) == ast.dump(ast.parse(data)),
                    }
                )
            finally:
                path.write_bytes(before)
    return {
        "top": top[:1],
        "revised": revised[:1],
        "verified": results,
        "witness": witness,
    }


if __name__ == "__main__":
    valid = [r["index"] for r in records("checked") if r["eligible"]]
    run(valid[int(os.environ["SHARD"]) :: 6], replay)
