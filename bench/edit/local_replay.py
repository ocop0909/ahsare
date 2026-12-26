"""Run the previously frozen bilingual tasks without any model or generated code."""

import json
import os
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

from requests150 import module, rules, tasks


def run(binary):
    stats = Counter()
    plans = []
    gate = Path(__file__).resolve().parents[2] / "examples/ai/decisions_test.ahs"
    with tempfile.TemporaryDirectory() as w:
        root = Path(w)
        poison = root / "untrusted"
        poison.mkdir()
        (poison / "sitecustomize.py").write_text(
            "raise SystemExit('unexpected site import')"
        )
        for _, project, lang, query, expected in tasks():
            work = root / project
            app = work / "app"
            path = app / "rules.ahs"
            env = {
                "PATH": os.environ["PATH"],
                "AHSARE_MEMORY_DIR": str(work / "memory"),
                "AHSARE_UNDO_DIR": str(work / "undo"),
                "AHSARE_UNDO": "1",
                "HOME": str(work),
            }
            if "SYSTEMROOT" in os.environ:
                env["SYSTEMROOT"] = os.environ["SYSTEMROOT"]

            def call(*args, app=app, env=env):
                return subprocess.check_output(
                    [binary, *args], cwd=app, env=env, encoding="utf-8", timeout=60
                )

            if not app.exists():
                (app / ".git").mkdir(parents=True)
                path.write_text(module(project))
                for r in rules(project):
                    call(
                        "agent",
                        "term",
                        "@id:" + r.name,
                        r.unit,
                        r.en,
                        r.tr,
                        "--encoding",
                        "bytes",
                    )
            env["PYTHONPATH"] = str(poison)
            before = path.read_bytes()
            args = ["local", "say", query]
            plan = json.loads(call(*args))
            plans.append(plan)
            assert plan["model_calls"] == 0
            assert path.read_bytes() == before
            if expected is None:
                assert (
                    plan["status"] == "ask"
                    and "revision" not in plan
                    and plan["question"]["ask"]
                ), plan
                stats["questions"] += 1
                continue
            assert plan["status"] == "ready" and plan["proofs"] == 1, plan
            name, value = expected
            assert (
                plan["changes"][0]["target"] == "@id:" + name
                and plan["changes"][0]["to"] == f"n<={value}"
            )
            done = json.loads(call(*args, "--apply", plan["revision"]))
            assert done["model_calls"] == 0 and done["status"] == "applied"
            assert path.read_text() == module(project, expected)
            call("undo")
            assert path.read_bytes() == before
            stats["restored"] += 1
            stats[lang] += 1
        batch = root / "plans.json"
        batch.write_text(json.dumps(plans), encoding="utf-8")
        subprocess.run(
            [binary, "run", "--interp", "--no-return-value", str(gate), str(batch)],
            env={**env, "AHSARE_PYTHON": "0", "PATH": str(root / "empty")},
            check=True,
            timeout=60,
        )
    assert stats == {"questions": 30, "restored": 120, "tr": 60, "en": 60}
    print("local say", dict(stats))


if __name__ == "__main__":
    run(str(Path(sys.argv[1]).resolve()))
