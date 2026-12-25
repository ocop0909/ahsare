"""Audit typed requests with a GitHub-built CLI. No model output is executed."""

import json
import sys
import tempfile
from collections import Counter
from pathlib import Path

from request_trial import cli, prepare
from requests150 import module, rules, tasks


def replay(binary):
    totals = Counter()
    with tempfile.TemporaryDirectory() as w:
        for key, p, lang, query, expected in tasks():
            work = Path(w) / p
            path = work / "app" / "rules.ahs"
            if not path.exists():
                prepare(binary, work, p, True)

            def call(*args, work=work):
                return cli(binary, work, *args)

            original = path.read_bytes()
            plan = json.loads(call("agent", "understand", query))
            assert original == path.read_bytes()
            if expected is None:
                assert plan["ask"] and "ref" not in plan and plan["hint"] == "ask", (key, plan)
                totals["clarify"] += 1
                continue
            name, value = expected
            rule = next(r for r in rules(p) if r.name == name)
            target = "@id:" + name
            totals["first"] += plan["top"][0] == target
            totals["three"] += target in plan["top"]
            assert plan["target"] == target and plan["new"] == value, (key, plan)
            assert plan["scope"] == ("priority=true" if rule.guarded else None)
            assert plan["goal"] == f"n<={value}"
            handoff = json.loads(call("agent", "relay", plan["ref"]))
            assert handoff["goal"] == plan["goal"] and handoff["revision"] == plan["revision"]
            job = work / "proposal.txt"
            job.write_text(f"goal {target} {plan['goal']}")
            probes = {}
            for n in {rule.value - 1, rule.value, rule.value + 1, value - 1, value, value + 1}:
                for guard in [True, False] if rule.guarded else [True]:
                    flag = f"priority={str(guard).lower()}," if rule.guarded else ""
                    probes[f"{flag}n={n}"] = (guard and n <= rule.value, guard and n <= value)
            shadow = json.loads(call("intent", "shadow", str(job), target, *probes))
            assert {r["input"]: (r["before"], r["after"]) for r in shadow} == probes
            totals["probes"] += len(probes)
            save = json.loads(call("goal", target, plan["goal"], "--strict", "--json", "--save"))
            assert save["proofs"] == 1 and save["revision"] == plan["revision"]
            call("change", "--apply", save["revision"])
            assert path.read_text() == module(p, expected), key
            call("undo")
            assert original == path.read_bytes()
            totals["restored"] += 1
            totals[lang] += 1
    print(json.dumps(totals, sort_keys=True))
    assert totals["restored"] == 120 and totals["clarify"] == 30


if __name__ == "__main__":
    replay(str(Path(sys.argv[1]).resolve()))
