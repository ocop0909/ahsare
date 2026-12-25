"""Audit log structure and replay the 30 trusted target edits with a prebuilt CLI."""

import json
import os
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

from maintenance import LANGS, RULES, grade, module, read, score, tasks


def marked(edits=None):
    text = module("Ahsare", edits)
    for name in RULES:
        text = text.replace(f"fn {name}(", f"# @id {name}\nfn {name}(")
    return text


def replay(binary):
    with tempfile.TemporaryDirectory() as work:
        app = Path(work) / "app"
        (app / ".git").mkdir(parents=True)
        path = app / "limits.ahs"
        path.write_text(marked())
        env = dict(
            os.environ,
            AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
            AHSARE_UNDO_DIR=str(Path(work) / "undo"),
            AHSARE_UNDO="1",
        )

        def run(*args):
            return subprocess.check_output(
                [binary, *args], cwd=app, env=env, encoding="utf-8", timeout=30
            )

        mask = json.loads(run("intent", "mask"))["grammar"]
        assert (
            mask == "root ::= (" + " | ".join(map(json.dumps, sorted(RULES))) + ') "=" [0-9]{1,9}'
        )
        count = 0
        for _, lang, _, name, value in tasks():
            if lang != "Ahsare":
                continue
            plan = json.loads(run("intent", "pick", f"{name}={value}", "--strict", "--save"))
            assert plan["proofs"] == 1
            old, query = RULES[name]
            delta = json.loads(run("intent", "adjust", query, f"{value - old:+d}", "--strict"))
            assert delta == plan
            run("change", "--apply", plan["revision"])
            assert path.read_text() == marked({name: value})
            run("undo")
            assert path.read_text() == marked()
            count += 1
        print("validated and restored", count)


def audit(path):
    score(path)
    records = read(path)
    results = {lang: Counter() for lang in LANGS}
    for task, lang, _, name, value in tasks():
        for answer, _, _ in records[task, lang]:
            results[lang][grade(answer, lang, name, value)] += 1
    print(json.dumps(results, sort_keys=True))


if __name__ == "__main__":
    for log in sys.argv[2:]:
        audit(Path(log))
    replay(Path(sys.argv[1]).resolve())
