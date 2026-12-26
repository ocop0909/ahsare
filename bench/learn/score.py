"""Accounting for offline learning and independent projects. No compiler or model needed."""

import hashlib
import json
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).parent
DATA = HERE / "results"
ARMS = ("prior", "memory")


def load(name):
    return json.loads((HERE / name).read_text())


def digest(obj):
    return hashlib.sha256(
        json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def records(name):
    return list(map(json.loads, (DATA / (name + ".jsonl")).read_text().splitlines()))


def passed(s):
    return s["code"] == 0 and s["counts"].get("passed", 0) > 0 and not s["failed"]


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


def training(cases):
    control = records("../../hundred/results/control")
    teachers = load("../hundred/cases.json")
    assert not {c["repo"] for c in cases} & {c["repo"] for c in teachers}
    assert not {c["fix"] for c in cases} & {c["fix"] for c in teachers}
    entries = load("results/rules.json")
    assert entries["version"] == 1 and entries["digest"] == digest(entries["entries"])
    allowed = {}
    for entry in entries["entries"]:
        ident = entry["id"]
        assert (
            ident == digest(entry["rule"]) and ident not in allowed and entry["sources"]
        )
        allowed[ident] = entry["sources"]
    expected = defaultdict(list)
    skips = Counter()
    for c, r in zip(
        (c for c in control if c["eligible"]),
        load("results/training.json"),
        strict=True,
    ):
        assert (
            c["id"] == r["id"] == teachers[r["index"]]["fix"]
            and c["index"] == r["index"]
            and eligible(c)
        )
        assert ("skip" in r) != ("rule" in r)
        if "skip" in r:
            skips[r["skip"]] += 1
        else:
            expected[r["rule"]].append(c["id"])
    assert allowed == {k: sorted(v) for k, v in expected.items()}
    return set(allowed), {
        "qualified": len(load("results/training.json")),
        "rules": len(allowed),
        "examples": sum(map(len, allowed.values())),
        "skips": skips,
    }


def score(r, control, name, allowed):
    assert r["id"] == control["id"] and r["index"] == control["index"]
    out = r[name]
    top = out["top"]
    assert not out["wide"] and len(top) == len(set(top)) <= 5
    arm = out["lean"]
    assert "model" not in arm and "handoff" not in out
    trials = arm.get("trials", [])
    assert len(trials) <= 16 and len({t["candidate"] for t in trials}) == len(trials)
    learning = 0
    for t in trials:
        assert t["path"] in top[:2] and t["kind"] != "model"
        if t["kind"].startswith("learn/"):
            assert name == "memory" and t["kind"][6:] in allowed
            learning += 1
    assert learning <= 4
    chosen = "selected" in arm
    assert chosen == ("suite" in arm) == ("sameAST" in out)
    assert all(t.get("focus") != 0 for t in (trials[:-1] if chosen else trials))
    ok = False
    exact = False
    learned = False
    if chosen:
        t = trials[-1]
        assert (
            t["path"] == arm["path"] and t["payload"] and t["focus"] == t["fast"] == 0
        )
        assert t["candidate"] != out["source"] and passed(arm["selected"]["focus"])
        assert not t["preserve"]["error"] and t["preserve"]["changed"] == 0
        ok = (
            arm["path"] == r["target"]
            and arm["suite"] == control["suite"]
            and arm["selected"]["focus"] == control["after"]
        )
        exact = ok and t["candidate"] == r["reference"]
        assert not exact or out["sameAST"]
        learned = t["kind"].startswith("learn/")
    return {
        "first": int(top[:1] == [r["target"]]),
        "five": int(r["target"] in top),
        "attempts": len(trials),
        "attempted": int(bool(trials)),
        "learnedAttempts": learning,
        "learnedCases": int(learning > 0),
        "learnedFailed": learning - int(learned and ok),
        "veto": sum("veto" in t for t in trials),
        "selected": int(chosen),
        "passed": int(ok),
        "exact": int(exact),
        "sameAST": int(ok and out["sameAST"]),
        "learnedPass": int(ok and learned),
        "learnedExact": int(exact and learned),
        "seconds": out["seconds"],
        "modelCalls": 0,
    }


def summarize():
    cases = load("cases.json")
    allowed, info = training(cases)
    assert len(cases) == len({r["fix"] for r in cases}) == 155
    qualification = []
    for phase in ("initial", "checked", "ready"):
        controls = records(phase)
        for i, (r, c) in enumerate(zip(controls, cases, strict=True)):
            assert (
                i == r["index"] and c["fix"] == r["id"] and r["eligible"] == eligible(r)
            )
        indices = [r["index"] for r in controls if r["eligible"]]
        qualification.append(len(indices))
    assert indices == load("selected.json")
    totals = {arm: Counter() for arm in ARMS}
    projects = defaultdict(Counter)
    paired = Counter()
    replay = records("replay")
    checked = {row["index"]: row for row in replay}
    assert len(checked) == len(replay)
    selections = set()
    details = []
    for i, r in zip(indices, records("compare"), strict=True):
        project = cases[i]["repo"]
        projects[project]["n"] += 1
        assert r["index"] == i
        pair = {"index": i}
        for name in ARMS:
            outcome = score(r, controls[i], name, allowed)
            projects[project][name] += outcome["passed"]
            outcome["reproduced"] = 0
            if outcome["selected"]:
                selections.add(i)
                assert checked[i]["id"] == r["id"]
                proof = checked[i][name]
                arm = r[name]["lean"]
                assert proof["candidate"] == arm["trials"][-1]["candidate"]
                outcome["reproduced"] = int(
                    outcome["passed"]
                    and proof["focus"] == arm["selected"]["focus"]
                    and proof["suite"] == arm["suite"]
                    and not proof["preserve"]["error"]
                    and not proof["preserve"]["changed"]
                )
            else:
                assert name not in checked.get(i, {})
            totals[name].update(outcome)
            pair[name] = {
                k: outcome[k]
                for k in ("first", "passed", "exact", "learnedAttempts", "learnedPass")
            }
        paired["gain"] += int(pair["memory"]["passed"] > pair["prior"]["passed"])
        paired["loss"] += int(pair["memory"]["passed"] < pair["prior"]["passed"])
        paired["sameFirst"] += int(r["prior"]["top"][:1] == r["memory"]["top"][:1])
        details.append(pair)
    assert selections == set(checked)
    for count in totals.values():
        count["seconds"] = round(count["seconds"], 2)
    return {
        "training": info,
        "qualification": qualification,
        "n": len(details),
        "totals": totals,
        "projects": projects,
        "paired": paired,
        "details": details,
    }


def table(details):
    cases = load("cases.json")
    print("# New cases · Yeni görevler\n")
    print("A = Rescue 5 · B = Rescue + memory / bellek · 1 yes / evet · 0 no / hayır\n")
    print(
        "| ID | Upstream / Kaynak | A/B first / ilk | A/B passed / geçti | A/B exact / birebir | Learned tries / Kural denemesi | Learned pass / Kural başarısı |"
    )
    print("|---:|---|---:|---:|---:|---:|---:|")
    for item in details:
        i = item["index"]
        c = cases[i]
        link = f"[{c['repo']} {c['fix'][:7]}](https://github.com/{c['repo']}/commit/{c['fix']})"
        values = [
            " / ".join(str(item[a][key]) for a in ARMS)
            for key in ("first", "passed", "exact")
        ]
        print(
            "| "
            + " | ".join(
                [
                    str(i),
                    link,
                    *values,
                    str(item["memory"]["learnedAttempts"]),
                    str(item["memory"]["learnedPass"]),
                ]
            )
            + " |"
        )


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    summary = summarize()
    (DATA / "summary.json").write_text(
        json.dumps(summary, indent=2, sort_keys=True) + "\n"
    )
    table(summary["details"])
