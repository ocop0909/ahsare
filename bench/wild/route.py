"""Fixed order simulation. Neither suite nor gold file can decide the route."""

from collections import Counter

from report import CASES, SELECTED, records, summarize


def choose(trial, exploration):
    attempt = exploration["lean"]
    if "selected" in attempt:
        return exploration
    return trial


def evaluate(rows, exploration, controls):
    paired = summarize(rows, controls)
    assert [r["index"] for r in exploration] == [
        r["index"] for r in controls if r["eligible"]
    ]
    by_index = {r["index"]: r for r in exploration}
    totals = {"additional": Counter(), "reserve": Counter(), "simulation": Counter()}
    for row in exploration:
        i = row["index"]
        assert row["id"] == CASES[i]["fix"]
        assert not row["wide"] and "model" not in row["lean"]
        trials = row["lean"].get("trials", [])
        assert len(trials) <= 12
        if trials:
            assert all(t["kind"] != "model" for t in trials)
            assert all(t.get("focus") != 0 for t in trials[:-1])
        metrics = score(row, controls[i])
        totals["additional" if i in SELECTED else "reserve"].update(metrics)
    for trial, item in zip(rows, paired["cases"], strict=True):
        i = trial["index"]
        other = by_index[i]
        assert (trial["target"], trial["reference"]) == (
            other["target"],
            other["reference"],
        )
        chosen = choose(trial, other)
        stats = score(chosen, controls[i]) if chosen is other else dict(item["lean"])
        if chosen is trial:
            stats["local"] += len(other["lean"].get("trials", []))
        item["simulation"] = stats
        item["additional"] = score(other, controls[i])
        totals["simulation"].update(stats)
    return {**paired, "exploration": totals}


def score(row, control):
    arm = row["lean"]
    trials = arm.get("trials", [])
    selected = "selected" in arm
    assert selected == ("suite" in arm) == bool(trials and trials[-1].get("focus") == 0)
    if selected:
        assert trials[-1]["fast"] == 0 and trials[-1]["payload"]
    passed = (
        selected
        and row["top"][:1] == [row["target"]]
        and arm["suite"] == control["suite"]
        and arm["selected"]["focus"] == control["after"]
    )
    return {
        "passed": int(passed),
        "exact": int(passed and trials[-1]["candidate"] == row["reference"]),
        "localPass": int(passed),
        "local": len(trials),
        "module": int(selected),
        "inputs": 0,
        "outputs": 0,
        "tokens": 0,
        "requests": 0,
    }


if __name__ == "__main__":
    import json

    if not __debug__:
        raise SystemExit("Run without -O")
    print(
        json.dumps(
            evaluate(records("trials"), records("explore"), records("checked")),
            sort_keys=True,
            indent=2,
        )
    )
