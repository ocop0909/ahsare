"""Measure both budgets, then reveal upstream target only for grading."""

import json
import os
import time

from context import digest, pack
from env import HERE, check, grade, passed, run, suite
from search import solve


def repair(c, root, strategy, preserve=None):
    start = time.monotonic()
    test = c["test"]
    trace = check(root, c, "trace", test)
    if trace["code"] == 124:
        old = check(root, c, "focus", test)
        trace = check(root, c, "trace", *old["failed"][:3])
    trace.setdefault("hits", [])
    trace.setdefault("error", "")
    trace.setdefault("stack", [])
    original = {}
    chosen = {}

    def assess(path, data, kind, answer, attempt):
        p = root / path
        original.setdefault(path, p.read_bytes())
        assert p.read_bytes() == original[path]
        entry = {"kind": kind, "candidate": digest(data)}
        attempt["trials"].append(entry)
        try:
            try:
                entry["payload"] = pack(root, p, data)
            except ValueError:
                entry["packFailed"] = True
                return False
            short = check(root, c, "fast", *trace["failed"][:3])
            entry["fast"] = short["code"]
            if not passed(short):
                return False
            check_module = check(root, c, "focus", test)
            entry["focus"] = check_module["code"]
            if not passed(check_module):
                return False
            if preserve:
                stats = preserve(root, c, path, original[path], data)
                entry["preserve"] = stats
                if stats["changed"] or stats["error"]:
                    entry["veto"] = entry.pop("focus")
                    return False
            attempt["selected"] = {"answer": answer, "focus": check_module}
            chosen[entry["candidate"]] = data
            return True
        finally:
            p.write_bytes(original[path])

    if trace["code"] == 1 and trace["failed"] and not trace["counts"].get("collection"):
        result = strategy(root, test, trace, assess)
    else:
        result = {"top": [], "wide": {}, "lean": {}}
    result["seconds"] = round(time.monotonic() - start, 2)
    result["trace"] = {
        "code": trace["code"],
        "failures": len(trace["failed"]),
        "hits": len(trace["hits"]),
        "files": len({h[0] for h in trace["hits"]}),
    }
    for arm in ("wide", "lean"):
        item = result[arm]
        if "selected" not in item:
            continue
        path = item.get("path", result["top"][0])
        data = chosen[item["trials"][-1]["candidate"]]
        try:
            (root / path).write_bytes(data)
            item["suite"] = check(root, c, "suite", suite(c))
        finally:
            (root / path).write_bytes(original[path])
    return result, chosen


def trial(c, root, strategy=solve, preserve=None):
    result, _ = repair(c, root, strategy, preserve)
    target, gold = grade(c)
    result.update(target=target, reference=digest(gold))
    print(
        "summary",
        c["fix"][:8],
        result["trace"],
        result["top"][:1] == [target],
        [
            (a, result[a].get("model", {}).get("input"), "suite" in result[a])
            for a in ("wide", "lean")
        ],
        flush=True,
    )
    return result


if __name__ == "__main__":
    selected = json.loads((HERE / "selected.json").read_text())
    run(selected[int(os.environ["SHARD"]) :: 10], trial)
