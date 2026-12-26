"""Recount the explicitly post-hoc retest. Never treat a skipped edit as a success."""

import json
from collections import Counter

from score import load, records, training


def recount():
    allowed, _ = training(load("cases.json"))
    bare = {
        entry["id"]
        for entry in load("results/rules.json")["entries"]
        if entry["rule"][:2]
        == [["if", "$A", ":"], ["if", "$A", "is", "not", "None", ":"]]
    }
    controls = records("ready")
    stats = Counter()
    for i, base, row in zip(
        load("selected.json"), records("compare"), records("filtered"), strict=True
    ):
        assert i == base["index"] == row["index"]
        for key in ("id", "target", "reference"):
            assert row[key] == base[key]
        arm = row["lean"]
        trials = arm.get("trials", [])
        assert "model" not in arm and not row["wide"] and len(trials) <= 16
        assert all(t["kind"] != "model" and t["path"] in row["top"][:2] for t in trials)
        skips = arm.get("filtered", [])
        for path, n, rule in skips:
            assert path in row["top"][:2] and type(n) is int and n > 0 and rule in bare
        learned = [t["kind"][6:] for t in trials if t["kind"].startswith("learn/")]
        assert len(learned) <= 4 and set(learned) <= allowed
        stats.update(
            {
                "n": 1,
                "skips": len(skips),
                "casesWithSkips": int(bool(skips)),
                "attempts": len(trials),
                "learnedAttempts": len(learned),
                "learnedCases": int(bool(learned)),
            }
        )
        if "selected" not in arm:
            assert "suite" not in arm
            continue
        last = trials[-1]
        assert (
            arm["path"] == last["path"]
            and last["focus"] == last["fast"] == 0
            and last["payload"]
        )
        assert not last["preserve"]["changed"] and not last["preserve"]["error"]
        if (
            arm["path"] == row["target"]
            and arm["suite"] == controls[i]["suite"]
            and arm["selected"]["focus"] == controls[i]["after"]
        ):
            stats.update(
                {
                    "passed": 1,
                    "exact": int(last["candidate"] == row["reference"]),
                    "learnedPass": int(last["kind"].startswith("learn/")),
                }
            )
    return stats


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    totals = recount()
    assert totals == Counter(
        {
            "n": 93,
            "skips": 87,
            "casesWithSkips": 36,
            "attempts": 1235,
            "learnedAttempts": 129,
            "learnedCases": 57,
            "passed": 1,
            "exact": 1,
            "learnedPass": 1,
        }
    )
    print(json.dumps(totals, sort_keys=True))
