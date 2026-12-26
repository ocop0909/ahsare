"""Generate the standalone report only from archived outcomes."""

import json
from pathlib import Path

from check_filter import recount
from score import load, records, summarize

summary = summarize()
assert summary == load("results/summary.json") and recount()["n"] == 93
all_cases = load("cases.json")
rules = load("results/rules.json")["entries"]
teachers = {
    e["fix"]: e["repo"]
    for e in load("../hundred/cases.json")
    if any(e["fix"] in r["sources"] for r in rules)
}
cases = []
for row, extra, detail in zip(
    records("compare"), records("filtered"), summary["details"], strict=True
):
    i = row["index"]
    assert i == extra["index"] == detail["index"]
    old, new = row["prior"], row["memory"]
    trials = new["lean"].get("trials", [])
    used = (
        trials[-1]["kind"].removeprefix("learn/")
        if detail["memory"]["learnedPass"]
        else None
    )
    tests = [s["lean"].get("trials", []) for s in (old, new, extra)]
    assert row["target"] == extra["target"]
    cases.append(
        {
            "id": i,
            "sha": row["id"],
            "repo": all_cases[i]["repo"],
            "test": all_cases[i]["test"],
            "first": next(iter(new["top"]), ""),
            "target": row["target"],
            "n": list(map(len, tests)),
            "tried": [t["kind"][6:] for t in trials if t["kind"].startswith("learn/")],
            "used": used,
            "ok": [detail[k]["passed"] for k in ("prior", "memory")]
            + [
                int(
                    "selected" in extra["lean"]
                    and extra["lean"]["path"] == extra["target"]
                    and extra["lean"]["suite"] == records("ready")[i]["suite"]
                    and extra["lean"]["selected"]["focus"]
                    == records("ready")[i]["after"]
                )
            ],
        }
    )
payload = json.dumps(
    {"cases": cases, "rules": rules, "teachers": teachers}, separators=(",", ":")
).replace("<", "\\u003c")
page = (
    Path(__file__).with_name("view.html").read_text().replace("__EVIDENCE__", payload)
)
Path("rescue-report.html").write_text(page)
