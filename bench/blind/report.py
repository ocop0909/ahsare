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
        seconds=record["seconds"],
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
        return {**details, "reason": result["excluded"]}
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
        metrics.update(success=int(ok), exact=int(ok and arm["exact"]))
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
    for key in ("rules", "model", "replay"):
        c = Counter()
        for r in tried:
            c.update(r[key])
        c["seconds"] = round(c["seconds"], 2)
        c["tokensPerPass"] = c["tokens"] / c["success"] if c["success"] else None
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


def report(root):
    cases = inputs()
    ids = [c["fix"] for c in cases]
    assert len(ids) == len(set(ids)) == 21
    controls = index(load(root / "controls.jsonl"), ids)
    trials = index(load(root / "trial.jsonl"), ids)
    rows = [audit(c, controls[c["fix"]], trials[c["fix"]]) for c in cases]
    result = {"total": summarize(rows), "tasks": rows}
    for project in sorted({r["project"] for r in rows}):
        result[project] = summarize([r for r in rows if r["project"] == project])
    return result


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
