"""Recompute both arms and top-file accuracy using only recorded evidence."""

import json
from collections import Counter
from pathlib import Path

HERE = Path(__file__).parent
DATA = HERE / "results"
CASES = json.loads((HERE / "cases.json").read_text())
SELECTED = json.loads((HERE / "selected.json").read_text())
ARMS = ("wide", "lean")


def records(name):
    return [json.loads(s) for s in (DATA / (name + ".jsonl")).read_text().splitlines()]


def passed(state):
    return (
        state["code"] == 0
        and state["counts"].get("passed", 0) > 0
        and not state["failed"]
    )


def eligible(row):
    return bool(
        row["before"]["code"] == 1
        and row["before"]["counts"].get("failed")
        and row["before"]["failed"]
        and not row["before"]["counts"].get("collection")
        and "after" in row
        and passed(row["after"])
        and "suite" in row
        and passed(row["suite"])
    )


def grade(row, control, key):
    arm = row[key]
    trials = arm.get("trials", [])
    model = arm.get("model")
    assert len(trials) <= (17 if key == "lean" else 1)
    assert len({t["candidate"] for t in trials}) == len(trials)
    assert all(t["candidate"] != row["source"] for t in trials)
    local = sum(t["kind"] != "model" for t in trials)
    assert local <= (16 if key == "lean" else 0)
    assert len(trials) - local == int(bool(model) and "rejected" not in arm)
    if model:
        assert all(type(model[k]) is int and model[k] > 0 for k in ("input", "output"))
        assert model["output"] <= 192 and model["prompt"] and model["reply"]
    if row["top"]:
        assert model or "selected" in arm or arm.get("rejected") == "empty context"
    assert all(t.get("focus") != 0 for t in trials[:-1])
    selected = "selected" in arm
    assert selected == ("suite" in arm) == bool(trials and trials[-1].get("focus") == 0)
    if selected:
        assert trials[-1]["fast"] == 0 and trials[-1]["payload"]
        assert passed(arm["selected"]["focus"])
    solved = (
        selected
        and row["top"][0] == row["target"]
        and arm["suite"] == control["suite"]
        and arm["selected"]["focus"] == control["after"]
    )
    inputs, outputs = (model[k] if model else 0 for k in ("input", "output"))
    return {
        "passed": int(solved),
        "exact": int(solved and trials[-1]["candidate"] == row["reference"]),
        "localPass": int(solved and not model),
        "module": int(selected),
        "requests": int(bool(model)),
        "local": local,
        "inputs": inputs,
        "outputs": outputs,
        "tokens": inputs + outputs,
    }


def summarize(rows, controls):
    assert [r["index"] for r in controls] == list(range(len(CASES)))
    for r, c in zip(controls, CASES, strict=True):
        assert r["id"] == c["fix"] and r["eligible"] == eligible(r)
    valid = [r["index"] for r in controls if r["eligible"]]
    assert len(SELECTED) == len(set(SELECTED)) == 30 and SELECTED == valid[:30]
    assert [r["index"] for r in rows] == SELECTED
    assert len({r["id"] for r in rows}) == len(rows)
    totals = {k: Counter() for k in ARMS}
    cases = []
    for row in rows:
        i = row["index"]
        assert row["id"] == CASES[i]["fix"]
        assert len(row["top"]) == len(set(row["top"])) <= 5
        item = {
            "index": i,
            "first": row["top"][:1] == [row["target"]],
            "five": row["target"] in row["top"],
        }
        for k in ARMS:
            item[k] = grade(row, controls[i], k)
            totals[k].update(item[k])
        cases.append(item)
    return {
        "candidates": len(CASES),
        "eligible": len(valid),
        "tested": len(rows),
        "first": sum(r["first"] for r in cases),
        "five": sum(r["five"] for r in cases),
        "unranked": sum(not r["top"] for r in rows),
        "totals": totals,
        "cases": cases,
    }


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    print(
        json.dumps(
            summarize(records("trials"), records("checked")), sort_keys=True, indent=2
        )
    )
