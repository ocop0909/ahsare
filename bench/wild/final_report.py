"""Charge the actual second run separately from the predeclared replay."""

import json
from collections import Counter
from pathlib import Path

from report import CASES, SELECTED, grade, records
from route import evaluate


def final(trials, explore, controls, improved):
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
            metrics.update(grade(row, controls[i], "lean"))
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
            final(*map(records, ["trials", "explore", "checked", "improved"])),
            sort_keys=True,
            indent=2,
        )
    )
