"""Recompute the paired scores, preserving misses, vetoes and failed-call usage."""

import json
from collections import Counter, defaultdict
from pathlib import Path

from report import eligible, grade

HERE = Path(__file__).parent
DATA = HERE / "results"
ARMS = ("frozen", "assist")


def records(name):
    return [json.loads(s) for s in (DATA / (name + ".jsonl")).read_text().splitlines()]


def score(name, row, control, replay):
    assert row["index"] == control["index"] == replay["index"]
    assert row["id"] == control["id"] == replay["id"]
    assert row["target"] == replay["target"] and row["reference"] == replay["reference"]
    assert not row["wide"]
    top = row["top"]
    assert len(set(top)) == len(top) <= 5
    arm = row["lean"]
    trials = arm.get("trials", [])
    chosen = arm.get("path", next(iter(top), None))
    if name == "assist":
        assert all(t["path"] in top[:2] for t in trials)
        if "selected" in arm:
            assert chosen == trials[-1]["path"]
            obs = trials[-1]["preserve"]
            assert (
                not obs["error"]
                and obs["changed"] == 0
                and obs["stable"] >= obs["shared"] >= 0
            )
        if arm.get("model"):
            assert arm["model"]["output"] <= 128
    else:
        assert "path" not in arm
    # Charge the selected file. Localization always uses the untouched ranking.
    metrics = grade({**row, "top": [chosen] if top else []}, control, "lean")
    metrics.update(
        first=int(top[:1] == [row["target"]]),
        two=int(row["target"] in top[:2]),
        five=int(row["target"] in top),
        unranked=int(not top),
        sameFirst=int(top[:1] == replay["top"][:1]),
        secondTried=int(any(t.get("path") in top[1:2] for t in trials)),
        secondPassed=int(metrics["passed"] and chosen in top[1:2]),
        vetoes=sum("veto" in t for t in trials),
        blocked=arm.get("blocked", 0),
        seconds=row["seconds"],
        replayed=0,
        shared=0,
        changed=0,
        sameAST=0,
        reviewed=0,
        neighbors=0,
        disagreements=0,
    )
    assert ("selected" in arm) == (name in replay)
    if name in replay:
        item = replay[name]
        assert item["candidate"] == trials[-1]["candidate"]
        ok = bool(
            metrics["passed"]
            and item["focus"] == arm["selected"]["focus"]
            and item["suite"] == arm["suite"]
        )
        obs = item["preserve"]
        edge = item["neighbors"]
        assert 0 <= obs["changed"] <= obs["shared"] <= obs["stable"]
        if edge:
            assert all(
                0 <= edge[k] <= edge["calls"] <= 160 for k in ("before", "after")
            )
            for k, idx in [("before", 0), ("after", 2)]:
                assert (edge["digests"][idx] == edge["digests"][1]) == (edge[k] == 0)
        if metrics["exact"]:
            assert item["sameAST"]
        if ok:
            metrics.update(
                replayed=1,
                shared=obs["shared"],
                changed=obs["changed"],
                sameAST=int(item["sameAST"]),
                neighbors=edge["calls"] if edge else 0,
                disagreements=edge["after"] if edge else 0,
                reviewed=int(
                    not obs["changed"]
                    and not obs["error"]
                    and not (edge and edge["after"])
                    and (item["sameAST"] or bool(edge and edge["before"]))
                ),
            )
    return metrics


def results():
    cases = json.loads((HERE / "cases.json").read_text())
    selected = json.loads((HERE / "selected.json").read_text())
    controls = records("control")
    assert len(controls) == len(cases) == len({r["id"] for r in controls})
    for i, c in enumerate(controls):
        assert (
            c["index"] == i
            and c["id"] == cases[i]["fix"]
            and c["eligible"] == eligible(c)
        )
    valid = [r["index"] for r in controls if r["eligible"]]
    assert len(selected) == 100 and selected == valid[:100]
    totals = {arm: Counter() for arm in ARMS}
    by_project = defaultdict(Counter)
    changes = Counter()
    details = []
    for i, a, b, replay in zip(
        selected, records("frozen"), records("assist"), records("audit"), strict=True
    ):
        assert a["index"] == i
        project = cases[i]["repo"]
        by_project[project]["n"] += 1
        entry = {"index": i}
        for name, row in zip(ARMS, (a, b), strict=True):
            result = score(name, row, controls[i], replay)
            totals[name].update(result)
            by_project[project][name] += result["passed"]
            entry[name] = {
                k: result[k] for k in ("first", "passed", "reviewed", "tokens")
            }
        for key in ("passed", "reviewed"):
            delta = entry["assist"][key] - entry["frozen"][key]
            changes[key + "Gain"] += int(delta > 0)
            changes[key + "Loss"] += int(delta < 0)
        details.append(entry)
    for count in totals.values():
        count["seconds"] = round(count["seconds"], 2)
    return {
        "candidates": len(cases),
        "eligible": len(valid),
        "tested": len(details),
        "totals": totals,
        "projects": by_project,
        "changes": changes,
        "details": details,
    }


def table(summary):
    cases = json.loads((HERE / "cases.json").read_text())
    print("# Cases · Görevler\n")
    print("A = Field Preview 4 · B = Rescue + Qwen\n")
    print(
        "For each policy, 1 means yes and 0 means no. Tokens include failed calls. [Criteria](README.md)\n"
    )
    print(
        "Her yöntem için 1 evet, 0 hayır anlamına gelir. Başarısız çağrılar tokenlara dahildir. [Ölçütler](README.md)\n"
    )
    print(
        "| ID | Upstream / Kaynak | A/B first / ilk | A/B pass / geçti | A/B reviewed / ek denetim | A/B tokens |"
    )
    print("|---:|---|---:|---:|---:|---:|")
    for item in summary["details"]:
        i = item["index"]
        c = cases[i]
        link = f"[{c['repo']} {c['fix'][:7]}](https://github.com/{c['repo']}/commit/{c['fix']})"
        metrics = [
            " / ".join(str(item[a][k]) for a in ARMS)
            for k in ("first", "passed", "reviewed", "tokens")
        ]
        print("| " + " | ".join([str(i), link, *metrics]) + " |")


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    summary = results()
    (DATA / "summary.json").write_text(
        json.dumps(summary, indent=2, sort_keys=True) + "\n"
    )
    table(summary)
