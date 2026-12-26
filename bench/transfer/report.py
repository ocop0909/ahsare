"""Recompute token charges and paired outcomes without running any external code."""

import hashlib
import json
import sys
from collections import Counter
from pathlib import Path

HERE = Path(__file__).parent
DATA = HERE / "results"
CASES = json.loads((HERE / "cases.json").read_text())
ARMS = ("full", "compact", "guarded")


def collect(path):
    for c in CASES:
        task = c["id"]
        control = json.loads((path / f"control-{task}" / "control.json").read_text())
        assert (control["id"], control["base"]) == (task, c["base"])
        for arm in ARMS:
            root = path / f"paired-{task}"
            row = json.loads((root / (arm + ".json")).read_text())
            assert (row["arm"], row["id"]) == (arm, task)
            for call in row["calls"]:
                reply = call.pop("replyText")
                assert hashlib.sha256(reply.encode()).hexdigest() == call["reply"]
                if call["result"] == "selected":
                    call["replyText"] = reply
            if "suite" in row:
                selected = (row["local"] + row["calls"])[-1]
                assert (
                    hashlib.sha256((root / (arm + ".py.txt")).read_bytes()).hexdigest()
                    == selected["candidate"]
                )
            yield {**row, "control": control}


def summarize(rows):
    by_key = {(r["id"], r["arm"]): r for r in rows}
    keys = {(c["id"], a) for c in CASES for a in ARMS}
    assert set(by_key) == keys and len(rows) == len(keys)
    totals = {
        arm: Counter(
            inputs=0,
            outputs=0,
            tokens=0,
            requests=0,
            local=0,
            accepted=0,
            passed=0,
            invalidSyntax=0,
            repeatReplies=0,
            beforeRetry=0,
        )
        for arm in ARMS
    }
    cases = {}
    for c in CASES:
        task = c["id"]
        trio = [by_key[task, a] for a in ARMS]
        control = trio[0]["control"]
        assert control["id"] == task and control["base"] == c["base"]
        assert (
            control["public"]["code"] == 1
            and control["extra"]["code"] == 1
            and control["suite"]["code"] == 0
            and control["suite"]["counts"]
        )
        assert len({r["original"] for r in trio}) == 1
        assert (
            trio[1]["context"] == trio[2]["context"]
            and trio[1]["lines"] <= trio[0]["lines"]
        )
        cases[task] = {}
        for r in trio:
            arm = r["arm"]
            assert r["base"] == c["base"] and r["control"] == control
            calls, local = r["calls"], r["local"]
            assert len(local) <= 32 and (arm == "guarded" or not local)
            assert len(calls) <= 2 and all(
                type(t["input"]) is int
                and type(t["output"]) is int
                and t["input"] > 0
                and t["output"] > 0
                for t in calls
            )
            assert all(
                t["result"] in {"pack", "selected", "report example failed"}
                for t in local
            )
            assert all("public" in t or t["result"] == "pack" for t in local)
            attempts = local + calls
            assert attempts and all(t["result"] != "selected" for t in attempts[:-1])
            selected = attempts[-1]["result"] == "selected"
            assert selected == ("extra" in r) == ("suite" in r)
            assert selected or len(calls) == 2
            assert len(calls) > 0 or arm == "guarded"
            hashes = []
            for t in attempts:
                if "public" in t:
                    assert t["candidate"] != r["original"]
                    if arm != "full":
                        assert t["payload"]
                    assert (t["public"] == 0) == (t["result"] == "selected")
                    hashes.append(t["candidate"])
                if t["result"] == "selected":
                    assert t["public"] == 0
                    if t in calls:
                        assert (
                            hashlib.sha256(t["replyText"].encode()).hexdigest()
                            == t["reply"]
                        )
            if arm == "guarded":
                assert len(hashes) == len(set(hashes))
            passed = (
                selected and r["extra"]["code"] == 0 and r["suite"] == control["suite"]
            )
            inputs = sum(t["input"] for t in calls)
            outputs = sum(t["output"] for t in calls)
            counters = {
                "inputs": inputs,
                "outputs": outputs,
                "tokens": inputs + outputs,
                "requests": len(calls),
                "local": len(local),
                "accepted": int(selected),
                "passed": int(passed),
                "invalidSyntax": sum(
                    t["result"].startswith(("syntax", "indent@")) for t in calls
                ),
                "repeatReplies": len(calls) - len({t["reply"] for t in calls}),
                "beforeRetry": int(passed and len(calls) <= 1),
            }
            totals[arm].update(counters)
            cases[task][arm] = {
                **counters,
                "outcome": attempts[-1]["result"],
                "seconds": r["seconds"],
            }
    for arm, stats in totals.items():
        stats["tokensPerPass"] = (
            round(stats["tokens"] / stats["passed"], 2) if stats["passed"] else None
        )
    return {"cases": cases, "totals": totals}


def records():
    return [
        json.loads(line) for line in (DATA / "trials.jsonl").read_text().splitlines()
    ]


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    if len(sys.argv) > 1:
        for record in collect(Path(sys.argv[1])):
            print(json.dumps(record))
    else:
        print(json.dumps(summarize(records()), indent=2, sort_keys=True))
