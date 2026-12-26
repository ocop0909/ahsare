"""Recompute paired token totals and verify archived checks without running a model."""

import hashlib
import json
import re
from collections import Counter
from pathlib import Path

from common import BASE

DATA = Path(__file__).parent / "results"
ISSUES = {524: (6, 5), 566: (2, 13), 578: (6, 12), 602: (2, 6)}
ARMS = ("plain", "ahsare")


def records(path):
    return [json.loads(line) for line in path.read_text().splitlines()]


def suite(result, n):
    return result["code"] == 0 and bool(
        re.fullmatch(f"{n} passed, 2 skipped in .+", result["summary"])
    )


def index(rows):
    by_key = {(r["issue"], r["arm"]): r for r in rows}
    assert len(rows) == len(by_key)
    return by_key


def paired(rows, proofs, folder):
    first = index(rows)
    assert set(first) == {(i, arm) for i in ISSUES for arm in ARMS}
    replays = index(proofs)
    summary = {}
    totals = {
        arm: Counter(
            inputs=0, outputs=0, tokens=0, attempts=0, public=0, passed=0, rechecked=0
        )
        for arm in ARMS
    }
    for issue, (main, extra) in ISSUES.items():
        a, b = [first[issue, arm] for arm in ARMS]
        assert a["file"] == b["file"] and a["original"] == b["original"]
        assert a["prompt"] != b["prompt"] and a["lines"] > b["lines"] > 0
        summary[issue] = {}
        for arm in ARMS:
            row = first[issue, arm]
            assert row["base"] == BASE
            trials = row["attempts"]
            assert 0 < len(trials) <= 2 and all(
                r["input"] > 0 and r["output"] > 0 for r in trials
            )
            last = trials[-1]
            assert all(t["result"] != "selected" for t in trials[:-1])
            selected = last["result"] == "selected"
            assert len(trials) == 2 or selected
            assert selected == ("extra" in row) == ("suite" in row)
            passed = rechecked = False
            if selected:
                if arm == "ahsare":
                    assert last["payload"]
                raw = (folder / f"{issue}-{arm}.json").read_bytes()
                assert hashlib.sha256(raw).hexdigest() == last["reply"]
                proof = replays.pop((issue, arm))
                assert proof["candidate"] == last["candidate"] != row["original"]
                assert proof["public"] == {"code": 0, "checks": main}
                assert proof["extra"] == row["extra"]
                passed = row["extra"] == {"code": 0, "checks": extra} and suite(
                    row["suite"], 909
                )
                rechecked = passed and suite(proof["suite"], 910)
            inputs = sum(r["input"] for r in trials)
            outputs = sum(r["output"] for r in trials)
            counters = {
                "inputs": inputs,
                "outputs": outputs,
                "tokens": inputs + outputs,
                "attempts": len(trials),
                "public": int(selected),
                "passed": int(passed),
                "rechecked": int(rechecked),
            }
            totals[arm].update(counters)
            summary[issue][arm] = {
                **counters,
                "outcomes": [t["result"] for t in trials],
            }
    assert not replays
    return {"cases": summary, "total": totals}


def report(folder=DATA):
    controls = json.loads((folder / "control.json").read_text())
    assert controls["base"] == BASE and suite(controls["suite"], 909)
    for k in ISSUES:
        assert all(
            controls["issues"][str(k)][mode]["code"] == 1
            for mode in ("public", "extra")
        )
    followup = records(folder / "review.jsonl")
    assert [r["ids"] for r in followup] == [[i] for i in ISSUES] + [list(ISSUES)]
    for item in followup:
        n = len(item["ids"])
        assert item["base"] == BASE and item["before"]["code"] == 1
        assert item["before"]["summary"].startswith(
            f"{n} failed, 909 passed, 2 skipped"
        )
        assert suite(item["after"], 909 + n)
        for k in item["ids"]:
            for mode, count in zip(["public", "extra"], ISSUES[k], strict=True):
                assert item["checks"][str(k)][mode] == {"code": 0, "checks": count}
    return paired(
        records(folder / "paired.jsonl"), records(folder / "replay.jsonl"), folder
    )


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    print(json.dumps(report(), indent=2, sort_keys=True))
