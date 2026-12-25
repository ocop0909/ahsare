"""Matched model calls. Neither expected outcomes nor raw model code enter the CLI."""

import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

import agent_trial
from requests150 import module, rules, tasks


def cli(binary, work, *args):
    root = Path(work) / "app"
    env = dict(
        os.environ,
        AHSARE_MEMORY_DIR=str(Path(work) / "state"),
        AHSARE_UNDO_DIR=str(Path(work) / "undo"),
        AHSARE_UNDO="1",
    )
    return subprocess.check_output(
        [binary, *args], cwd=root, env=env, encoding="utf-8", timeout=60
    ).strip()


def prepare(binary, work, project, assisted):
    root = Path(work) / "app"
    (root / ".git").mkdir(parents=True)
    (root / "rules.ahs").write_text(module(project))
    data = json.loads(cli(binary, work, "intent", "manual"))
    functions = {f["name"]: f["rule"] for f in data["functions"]}
    terms = list(rules(project))
    if assisted:
        for r in terms:
            cli(binary, work, "agent", "term", "@id:" + r.name, r.unit, r.en, r.tr)
    return functions


def context(binary, work, project, functions, query, lang, assisted):
    if assisted:
        result = json.loads(cli(binary, work, "agent", "understand", query))
        return result["hint"], result
    return "\n".join(
        f"{r.name} {functions[r.name]} {r.unit} {getattr(r, lang)}" for r in rules(project)
    ), {}


def attempt(query, ctx, functions, expected):
    allowed = " | ".join(map(json.dumps, sorted(functions)))
    grammar = 'root ::= "ask" | (' + allowed + ') "=" [0-9]{1,9}'
    prompt = (
        "<|im_start|>system\nReturn name=new_limit or ask if unclear. Guard requires explicit scope."
        "<|im_end|>\n<|im_start|>user\n" + ctx + "\n" + query
    )
    records = []
    for _ in range(2):
        prompt += "<|im_end|>\n<|im_start|>assistant\n"
        answer, sent, got = agent_trial.complete(prompt, grammar)
        records.append([answer, sent, got])
        # Only pass/fail is available, like a hidden acceptance test.
        if correct(answer, expected) or len(records) == 2:
            break
        prompt += (
            answer
            + "<|im_end|>\n<|im_start|>user\nCheck failed. Reconsider target, scope and number."
        )
    return records


def correct(answer, expected):
    if expected is None:
        return answer == "ask"
    name, sep, value = answer.partition("=")
    return bool(
        sep
        and name == expected[0]
        and value.isascii()
        and value.isdigit()
        and int(value) == expected[1]
    )


def run(binary, path, arm):
    assisted = arm == "assisted"
    assert assisted or arm == "base"
    done = {json.loads(s)[0] for s in path.read_text().splitlines()} if path.exists() else set()
    with tempfile.TemporaryDirectory() as w, path.open("a") as out:
        cache = {}
        for key, p, lang, query, expected in tasks():
            if key in done:
                continue
            work = Path(w) / p
            if p not in cache:
                cache[p] = prepare(binary, work, p, assisted)
            ctx, view = context(binary, work, p, cache[p], query, lang, assisted)
            rows = attempt(query, ctx, cache[p], expected)
            print(json.dumps([key, arm, rows, view], ensure_ascii=False), file=out, flush=True)


if __name__ == "__main__":
    agent_trial.SERVER = f"http://127.0.0.1:{int(sys.argv[4])}/completion"
    run(str(Path(sys.argv[1]).resolve()), Path(sys.argv[2]), sys.argv[3])
