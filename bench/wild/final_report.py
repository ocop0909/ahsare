"""Charge the actual second run separately from the predeclared replay."""

import json
from collections import Counter
from pathlib import Path

from report import CASES, SELECTED, grade, records
from route import evaluate


def audit(row, metrics, replay):
    assert replay["index"] == row["index"] and replay["id"] == row["id"]
    if not metrics["passed"]:
        return False
    candidate = row["lean"]["trials"][-1]["candidate"]
    (match,) = {r["sameAST"] for r in replay["verified"] if r["candidate"] == candidate}
    witness = replay.get("witness")
    if witness:
        assert witness["calls"] > 0
        assert (witness["digest"][1] == witness["digest"][2]) == (
            witness["afterDifferences"] == 0
        )
        return witness["beforeDifferences"] > 0 and witness["afterDifferences"] == 0
    return match


def final(trials, explore, controls, improved, replays):
    assert len(improved) == len(replays)
    replay = {r["index"]: r for r in replays}

    summary = evaluate(trials, explore, controls)
    assert [r["index"] for r in improved] == [r["index"] for r in explore]
    summary["retest"] = {}
    for group, rows in [
        ("same", improved[: len(SELECTED)]),
        ("remaining", improved[len(SELECTED) :]),
        ("all", improved),
    ]:
        metrics = Counter()
        for row in rows:
            i = row["index"]
            previous = next(r for r in explore if r["index"] == i)
            assert row["id"] == CASES[i]["fix"]
            assert (
                row["target"] == previous["target"]
                and row["reference"] == previous["reference"]
            )
            assert not row["wide"]
            for path in row["top"]:
                assert not Path(path).stem.startswith("test_")
            item = grade(row, controls[i], "lean")
            metrics.update(item)
            metrics["reviewed"] += int(audit(row, item, replay[i]))
        summary["retest"][group] = dict(
            metrics,
            tested=len(rows),
            first=sum(r["top"][:1] == [r["target"]] for r in rows),
            five=sum(r["target"] in r["top"] for r in rows),
            unranked=sum(not r["top"] for r in rows),
        )
    return summary


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    print(
        json.dumps(
            final(
                *map(records, ["trials", "explore", "checked", "improved", "replay"])
            ),
            sort_keys=True,
            indent=2,
        )
    )
