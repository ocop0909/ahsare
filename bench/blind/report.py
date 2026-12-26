"""Recompute the evidence without fetching external source or loading any model."""

import json
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).parent
DATA = HERE / "results"


def inputs():
    return json.loads((HERE / "cases.json").read_text()) + json.loads(
        (HERE / "extra.json").read_text()
    )


def load(path):
    return [json.loads(row) for row in path.read_text().splitlines()]


def index(rows, ids):
    result = {r["id"]: r for r in rows}
    assert len(rows) == len(result) and set(result) == set(ids)
    return result


def green(outcome):
    return (
        outcome["code"] == 0
        and outcome["counts"].get("passed", 0) > 0
        and not outcome["failed"]
    )


def decision(record, arm, ref):
    attempts = record["attempts"]
    assert len(attempts) <= (40 if arm == "rules" else 2)
    assert all(t["result"] != "selected" for t in attempts[:-1])
    selected = bool(attempts and attempts[-1]["result"] == "selected")
    assert selected == ("suite" in record)
    if arm == "model":
        assert len(attempts) == 2 or (len(attempts) == 1 and selected)
    counters = Counter(
        attempts=len(attempts),
        selected=int(selected),
        input=0,
        output=0,
        seconds=record.get("seconds", 0),
    )
    for attempt in attempts:
        assert attempt["result"] in (
            "invalid",
            "pack",
            "edit",
            "test",
            "module",
            "selected",
        )
        if arm == "model":
            assert attempt["input"] > 0 and attempt["output"] > 0
            counters.update(input=attempt["input"], output=attempt["output"])
        else:
            assert "input" not in attempt and "output" not in attempt
            if "smoke" in attempt:
                assert attempt.get("payload")
        counters.update(tested=int("smoke" in attempt))
    counters["tokens"] = counters["input"] + counters["output"]
    if selected:
        last = attempts[-1]
        assert last["smoke"] == 0 and last["module"].get("passed", 0) > 0
        assert record["exact"] == (record["file"] and last["candidate"] == ref)
    return counters


def audit(case, control, result):
    details = {"project": case.get("repo", "networkx"), "id": case["fix"]}
    if "excluded" in control:
        assert case["test"].endswith("/conftest.py") and control == result
        return {**details, "reason": "fixture"}
    assert control["before"] == result["before"]
    before = control["before"]
    assert bool(control["valid"]) == bool(
        before["code"] == 1
        and before["counts"].get("failed")
        and control["lines"]
        and green(control["after"])
        and green(control["suite"])
    )
    if "excluded" in result:
        assert not control["valid"] or result["excluded"] == "empty trace"
        reason = result["excluded"]
        if before["code"] and not result["lines"]:
            reason = "no production trace"
        return {**details, "reason": reason}
    assert before["code"] == 1 and before["counts"].get("failed") and result["lines"]
    details.update(
        valid=control["valid"], fileRank=result["fileRank"], lineRank=result["lineRank"]
    )
    for key in ["rules", "model"]:
        arm = result[key]
        metrics = decision(arm, key, result["reference"])
        # Do not reward disabled tests or existing environment failures.
        ok = bool(
            control["valid"]
            and metrics["selected"]
            and green(arm["suite"])
            and arm["suite"]["counts"] == control["suite"]["counts"]
        )
        metrics.update(suitePass=int(ok), exact=int(ok and arm["exact"]))
        details[key] = metrics
    hybrid = details["rules"].copy()
    if not hybrid["selected"]:
        hybrid.update(details["model"])
    details["replay"] = hybrid
    return details


def summarize(tasks):
    tried = [r for r in tasks if "rules" in r]
    valid = [r for r in tried if r["valid"]]
    totals = {}
    for key in ("rules", "model", "replay", "context", "exception"):
        c = Counter()
        for r in tried:
            c.update(r.get(key, {}))
        if not c:
            continue
        if key in ("context", "exception"):
            del c["seconds"]
        else:
            c["seconds"] = round(c["seconds"], 2)
        c["tokensPerExact"] = c["tokens"] / c["exact"] if c["exact"] else None
        totals[key] = c
    return {
        "screened": len(tasks),
        "tried": len(tried),
        "valid": len(valid),
        "excluded": Counter(t["reason"] for t in tasks if "reason" in t),
        "firstFile": sum(t["fileRank"] == 1 for t in valid),
        "fileSeen": sum(t["fileRank"] is not None for t in valid),
        "lineSeen": sum(t["lineRank"] is not None for t in valid),
        "lineTop10": sum(
            t["lineRank"] is not None and t["lineRank"] <= 10 for t in valid
        ),
        **totals,
    }


def followup(details, arm, ref, control):
    assert arm.get("before") == control.get("before")
    if "rules" not in details:
        assert arm.get("excluded")
        return None
    if "suite" in arm:
        assert arm["reference"] == ref
    counters = decision(arm, "rules", ref)
    passed = bool(
        control["valid"]
        and counters["selected"]
        and green(arm["suite"])
        and arm["suite"]["counts"] == control["suite"]["counts"]
    )
    counters.update(suitePass=int(passed), exact=int(passed and arm["exact"]))
    return counters


def cohort(root, cases, prefix=""):
    ids = [c["fix"] for c in cases]
    assert len(set(ids)) == len(ids)

    def rows(name):
        return index(load(root / (prefix + name + ".jsonl")), ids)

    controls, trials = rows("controls"), rows("trial")
    others = {"context": rows("context")}
    if not prefix:
        others["exception"] = rows("exception")
    results = []
    for case in cases:
        k = case["fix"]
        d = audit(case, controls[k], trials[k])
        for name, records in others.items():
            step = followup(d, records[k], trials[k].get("reference"), controls[k])
            if step is not None:
                d[name] = step
        results.append(d)
    return results


def comparisons(root, rows):
    ids = [r["id"] for r in rows]
    outcomes = {r["id"]: r for r in rows}
    pairs = load(root / "witness.jsonl")
    assert len(pairs) == len({r["id"] for r in pairs}) == 3
    for row in pairs:
        k = row["id"]
        run = row["source"]
        entry = index(load(root / (run + ".jsonl")), ids)[k]
        arm = entry["rules"] if run == "trial" else entry
        assert arm["attempts"][-1]["candidate"] == row["hash"]
        assert entry["reference"] == row["reference"]
        assert green(arm["suite"])
        assert len({row[a]["count"] for a in ("before", "candidate", "upstream")}) == 1
        same = row["candidate"]["digest"] == row["upstream"]["digest"]
        assert not same or row["before"]["digest"] != row["upstream"]["digest"]
        outcomes[k]["differential"] = {
            "search": run,
            "calls": row["candidate"]["count"],
            "matches": same,
        }


def report(root):
    initial = cohort(root, inputs())
    extra = cohort(root, json.loads((HERE / "transfer.json").read_text()), "transfer-")
    assert len(initial) == 21 and len(extra) == 9
    comparisons(root, initial)
    replay = load(root / "replay.jsonl")
    assert len(replay) == 2
    for repeated, arm, short in zip(
        replay, ["exception", "context"], ["fbd96ec", "258202e"], strict=True
    ):
        row = next(
            r for r in load(root / (arm + ".jsonl")) if r["id"].startswith(short)
        )
        assert repeated["suite"] == row["suite"]["counts"]
        assert repeated["candidate"] == row["attempts"][-1]["candidate"]
        assert repeated["failuresBefore"] == len(row["before"]["failed"])
        assert (
            repeated["attempts"] == 1 and repeated["original"] != repeated["candidate"]
        )
    rows = initial + extra
    assert len({r["id"] for r in rows}) == 30
    return {
        "first": summarize(initial),
        "transfer": summarize(extra),
        "tasks": rows,
        "byProject": {
            k: summarize([r for r in rows if r["project"] == k])
            for k in sorted({r["project"] for r in rows})
        },
    }


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O to preserve validation.")
    print(
        json.dumps(
            report(Path(sys.argv[1]) if len(sys.argv) > 1 else DATA),
            indent=2,
            sort_keys=True,
        )
    )
