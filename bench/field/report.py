"""Recompute paired scores using only the public metrics. No model or compiler needed."""

import json
import random
import sys
from collections import Counter
from pathlib import Path

DEFAULT = Path(__file__).parent / "results"
ARMS = ("bm25", "ahsare")
VIEWS = ("bm25_title", "look_title", "bm25_full", "issue")


def load(root, name, count):
    rows = [
        json.loads(line) for line in (root / (name + ".jsonl")).read_text().splitlines()
    ]
    assert (
        len(rows)
        == len({r["id"] if "id" in r else r["control"]["id"] for r in rows})
        == count
    )
    return rows


def paired(rows, a, b):
    # tuple is baseline success, candidate success, baseline tokens, candidate tokens
    pairs = [(int(r[a][0]), int(r[b][0]), r[a][1], r[b][1]) for r in rows]

    def metrics(p):
        x, y, c, d = map(sum, zip(*p))
        return (y - x, d - c, 1 - (d / y) / (c / x) if x and y and c else None)

    rng = random.Random(117)
    draws = [metrics(rng.choices(pairs, k=len(pairs))) for _ in range(10000)]

    def ci(i):
        v = [x[i] for x in draws if x[i] is not None]
        if len(v) != len(draws):
            return None
        v.sort()
        return [v[249], v[9749]]

    change, traffic, saving = metrics(pairs)
    return {
        "baseline": a,
        "candidate": b,
        "both": sum(x * y for x, y, _, _ in pairs),
        "won": sum(y > x for x, y, _, _ in pairs),
        "lost": sum(y < x for x, y, _, _ in pairs),
        "deltaSuccess": change,
        "deltaSuccess95": ci(0),
        "deltaTokens": traffic,
        "deltaTokens95": ci(1),
        "savingPerSuccess": saving,
        "savingPerSuccess95": ci(2),
        "undefinedDraws": sum(v[2] is None for v in draws),
    }


def search(rows, arms):
    def score(sub):
        return {
            a: {
                "visible": sum(r[a]["visible"] for r in sub),
                "tokens": sum(r[a]["tokens"] for r in sub),
                "empty": sum(r[a]["bytes"] == 0 for r in sub),
            }
            for a in arms
        }

    byRepo = {}
    for repo in sorted({r["id"].split("__")[0] for r in rows}):
        group = [r for r in rows if r["id"].split("__")[0] == repo]
        byRepo[repo] = {"n": len(group), "scores": score(group)}
    inputs = [{a: (r[a]["visible"], r[a]["tokens"]) for a in arms} for r in rows]
    return {
        "n": len(rows),
        "scores": score(rows),
        "byRepo": byRepo,
        "paired": paired(inputs, *arms[-2:]),
    }


def summary(root):
    first = load(root, "search", 71)
    controls = load(root, "controls", 17)
    assert all(
        r["valid"]
        and r["old"] == ["failed"] + ["passed"] * 3
        and r["gold"] == ["passed"] * 4
        for r in controls
    )
    facts = {r["id"]: r for r in first}
    assert [r["id"] for r in controls] == [
        r["id"] for r in first if r["id"].startswith("sympy__")
    ]
    for r in controls:
        assert (
            r["source"] == facts[r["id"]]["source"]
            and r["base"] == facts[r["id"]]["base"]
        )
    out = {
        "retrieval": search(first, ARMS),
        "unique": search([r for r in first if r["copies"] == 1], ARMS),
    }
    for filename, section in [("replay", "transport"), ("anchored", "anchored")]:
        if not (root / (filename + ".jsonl")).exists():
            continue
        replay = load(root, filename, 71)
        if section == "anchored":
            for initial, later in zip(load(root, "replay", 71), replay, strict=True):
                for key in ["id", "source", "reference", "gitTokens", "span"]:
                    assert initial[key] == later[key]
                assert later["editTokens"] >= initial["editTokens"]
        assert [r["id"] for r in replay] == list(facts)
        for r in replay:
            assert r["source"] == facts[r["id"]]["source"]
            assert r["span"] == (3 if r["id"] == "django__django-15851" else 1)
            assert r["status"] in ("unchanged", "unexpected", "exact")
            assert (
                (r["status"] == "unchanged")
                == (r["source"] == r["after"])
                == (r["restored"] is None)
            )
            assert r["status"] != "exact" or r["after"] == r["reference"]
        out[section] = {
            "n": len(replay),
            "outcomes": Counter(r["status"] for r in replay),
            "restored": sum(r["restored"] is True for r in replay),
            "gitTokens": sum(r["gitTokens"] for r in replay),
            "editTokens": sum(r["editTokens"] for r in replay),
            "gitTokensExact": sum(
                r["gitTokens"] for r in replay if r["status"] == "exact"
            ),
            "editTokensExact": sum(
                r["editTokens"] for r in replay if r["status"] == "exact"
            ),
        }
    if (root / "holdout.jsonl").exists():
        second = load(root, "holdout", 209)
        assert not set(facts).intersection(r["id"] for r in second)
        clean = [r for r in second if "excluded" not in r]
        out["holdout"] = {
            **search(clean, VIEWS),
            "againstTitle": paired(
                [{a: (r[a]["visible"], r[a]["tokens"]) for a in VIEWS} for r in clean],
                "bm25_title",
                "issue",
            ),
            "excluded": Counter(r["excluded"] for r in second if "excluded" in r),
            "lines": sum(r["unique"] for r in clean),
            "hits": {a: sum(r[a]["hits"] for r in clean) for a in VIEWS},
        }
    if not (root / "paired.jsonl").exists():
        return out
    primary = load(root, "paired", 17)
    if "transport" in out:
        references = {r["id"]: r["reference"] for r in replay}
        assert all(r["reference"] == references[r["control"]["id"]] for r in primary)
    out["repairs"] = repairs(primary, controls, facts, ARMS)
    if (root / "full.jsonl").exists():
        views = load(root, "repair-views", 17)
        assert [r["id"] for r in views] == [r["id"] for r in controls]
        assert all(r["source"] == facts[r["id"]]["source"] for r in views)
        full = load(root, "full", 17)
        assert {r["index"]: r["reference"] for r in full} == {
            r["index"]: r["reference"] for r in load(root, "paired", 17)
        }
        out["exploratory"] = repairs(
            full, controls, {r["id"]: r for r in views}, VIEWS[-2:]
        )
        if (root / "constrained.jsonl").exists():
            constrained = load(root, "constrained", 17)
            ordinary = {r["index"]: r for r in full}
            joint = []
            for row in constrained:
                other = ordinary[row["index"]]
                for key in ["control", "reference", "model"]:
                    assert row[key] == other[key]
                first = row["issue"]["attempts"][0]
                assert first["input"] == other["issue"]["attempts"][0]["input"]
                joint.append({**other, "constrained": row["issue"]})
            out["grammar"] = repairs(
                joint,
                controls,
                {v["id"]: {**v, "constrained": v["issue"]} for v in views},
                ("issue", "constrained"),
            )
    return out


def repairs(rows, controls, facts, arms):
    trials = sorted(rows, key=lambda r: r["index"])
    assert [r["index"] for r in trials] == list(range(17))
    assert [r["control"] for r in trials] == controls
    scores = {a: Counter() for a in arms}
    outcomes = []
    for r in trials:
        task = r["control"]["id"]
        record = {}
        for arm in arms:
            assert r[arm]["view"] == facts[task][arm]["view"]
            calls = r[arm]["attempts"]
            assert len(calls) == (1 if calls[0]["result"] == "pass" else 2)
            stat = scores[arm]
            assert r["model"] == "Qwen2.5-Coder-3B-Instruct-Q4_K_M"
            stat.update(
                visible=int(facts[task][arm]["visible"]),
                attempts=len(calls),
                repeated=int(
                    len(calls) == 2 and calls[0]["outputHash"] == calls[1]["outputHash"]
                ),
            )
            for t in calls:
                assert t["result"] in (
                    "invalid",
                    "format",
                    "match",
                    "edit",
                    "test",
                    "regression",
                    "pass",
                )
                assert bool(t["candidate"]) == (
                    t["result"] in ("test", "regression", "pass")
                )
                assert t["input"] > 0 and t["output"] > 0
                stat.update([t["result"]])
                stat.update(input=t["input"], output=t["output"])
            ok = calls[-1]["result"] == "pass"
            stat.update(
                first=int(calls[0]["result"] == "pass"),
                exact=int(ok and calls[-1]["candidate"] == r["reference"]),
            )
            record[arm] = (ok, sum(t["input"] + t["output"] for t in calls))
        outcomes.append(record)
    for s in scores.values():
        s["tokens"] = s["input"] + s["output"]
        s["tested"] = s["pass"] + s["regression"] + s["test"]
        s["successes"] = s["pass"]
        s["perCorrect"] = s["tokens"] / s["pass"] if s["pass"] else None
    return {"n": len(trials), "scores": scores, "paired": paired(outcomes, *arms)}


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O to retain validation")
    print(
        json.dumps(
            summary(Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT),
            indent=2,
            sort_keys=True,
        )
    )
