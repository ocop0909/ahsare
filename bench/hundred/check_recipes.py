"""Audit post-hoc rule coverage separately. No inferred success on untried cases."""

import json
from collections import Counter

from measure import HERE, records
from report import eligible

KINDS = {"exists", "bound", "distinct", "direct", "keyword"}


def compute():
    cases = json.loads((HERE / "cases.json").read_text())
    old = json.loads((HERE / "selected.json").read_text())
    controls = records("control")
    valid = [r["index"] for r in controls if eligible(r)]
    assert old == valid[:100] and len(valid) == 143
    groups = {"repeat": Counter(), "remaining": Counter()}
    passes = []
    for i, r in zip(valid, records("recipes"), strict=True):
        assert r["index"] == i and cases[i]["fix"] == controls[i]["id"] == r["id"]
        arm = r["lean"]
        trials = arm.get("trials", [])
        assert len(trials) <= 16 and len({t["candidate"] for t in trials}) == len(
            trials
        )
        assert not r["wide"] and "model" not in arm and "handoff" not in r
        assert all(t["kind"] in KINDS and t["path"] in r["top"][:2] for t in trials)
        stats = groups["repeat" if i in old else "remaining"]
        stats.update(
            {
                "n": 1,
                "attempted": int(bool(trials)),
                "edits": len(trials),
                "selected": int("selected" in arm),
            }
        )
        if "selected" not in arm:
            assert "suite" not in arm
            continue
        last = trials[-1]
        assert (
            last["path"] == arm["path"]
            and last["focus"] == last["fast"] == 0
            and last["payload"]
        )
        assert not last["preserve"]["error"] and last["preserve"]["changed"] == 0
        if (
            arm["path"] != r["target"]
            or arm["suite"] != controls[i]["suite"]
            or arm["selected"]["focus"] != controls[i]["after"]
        ):
            continue
        stats.update(
            {
                "passed": 1,
                "exact": int(last["candidate"] == r["reference"]),
                "sameAST": int(r["sameAST"]),
            }
        )
        passes.append([i, last["kind"]])
    return {"groups": groups, "passes": passes}


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    summary = compute()
    assert summary["groups"]["repeat"] == Counter(
        {
            "n": 100,
            "attempted": 6,
            "edits": 6,
            "selected": 5,
            "passed": 5,
            "exact": 5,
            "sameAST": 5,
        }
    )
    assert summary["groups"]["remaining"] == Counter({"n": 43})
    assert summary["passes"] == [
        [35, "distinct"],
        [45, "exists"],
        [76, "keyword"],
        [82, "direct"],
        [94, "bound"],
    ]
    print(json.dumps(summary, sort_keys=True))
