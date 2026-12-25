"""Recheck all local inference logs against a new prebuilt CLI, with no model server."""

import json
import os
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

from agent_trial import SOURCE, tasks


def verify(binary, files):
    rows = {}
    for path in files:
        for line in Path(path).read_text(encoding="utf-8").splitlines():
            record = json.loads(line)
            identity = record["task"], record["arm"]
            assert identity not in rows
            rows[identity] = record["attempts"]
    totals = {}
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "app"
        (root / ".git").mkdir(parents=True)
        (root / "rules.ahs").write_text(SOURCE, encoding="utf-8")
        env = dict(
            os.environ,
            AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
            AHSARE_UNDO_DIR=str(Path(work) / "undo"),
        )

        def call(*args):
            return subprocess.check_output(
                [binary, "agent", *args, "--encoding", "bytes"],
                cwd=root,
                env=env,
                encoding="utf-8",
                timeout=60,
            ).strip()

        for task, target, job, expected, options in tasks():
            grammar = ["grammar", target, *options]
            allowed = [f"change {target} {spec}" for spec in options]
            assert json.loads(call(*grammar)) == {"type": "string", "enum": allowed}
            assert call(*grammar, "--gbnf") == "root ::= " + " | ".join(map(json.dumps, allowed))
            menu = json.loads(call(*grammar, "--keys"))
            assert list(menu["options"].values()) == options
            assert menu["grammar"] == 'root ::= "A" | "B" | "C" | "D"'
            assert json.loads(call(*grammar, "--regions"))["enum"] == options
            assert call(*grammar, "--regions", "--gbnf") == "root ::= " + " | ".join(
                map(json.dumps, options)
            )
            for arm in ("plain", "grammar", "keys", "regions"):
                count = totals.setdefault(arm, Counter())
                attempts = rows.pop((task, arm))
                assert len(attempts) in (1, 2)
                assert len(attempts) == (1 if attempts[0]["ok"] else 2)
                for attempt in attempts:
                    answer = attempt["answer"]
                    if arm == "regions":
                        answer = f"change {target} {answer}"
                    valid = answer in (menu["options"] if arm == "keys" else allowed)
                    if arm == "keys" and valid:
                        answer = json.loads(call("select", menu["ref"], answer))["request"]
                    ok = answer == expected
                    assert valid == attempt["valid"] and ok == attempt["ok"]
                    assert attempt["sent"] > 0 and attempt["received"] > 0
                    count.update(
                        calls=1,
                        invalid=int(not valid),
                        request=attempt["sent"],
                        reply=attempt["received"],
                    )
                count.update(tasks=1, first=int(attempts[0]["ok"]), passed=int(attempts[-1]["ok"]))
    assert not rows
    print(json.dumps(totals, sort_keys=True))


if __name__ == "__main__":
    verify(Path(sys.argv[1]).resolve(), sys.argv[2:])
