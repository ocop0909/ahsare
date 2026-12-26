"""Paired context experiment on 30 synthetic model configuration edits.

Use an already running local llama.cpp server. Only a fixed numeric option
is decoded. Model output never becomes a program or a shell argument.
"""

import json
import random
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

import agent_trial

FIELDS = {
    "width": 8,
    "heads": 2,
    "blocks": 2,
    "epochs": 24,
    "warmup": 3,
    "batch": 4,
    "seed": 789,
    "vocab": 128,
    "limit": 16,
    "rank": 1,
}
CHANGES = {
    "width": [("double", 16), ("halve", 4), ("add 4 to", 12)],
    "heads": [("double", 4), ("halve", 1), ("keep", 2)],
    "blocks": [("add one to", 3), ("double", 4), ("halve", 1)],
    "epochs": [("halve", 12), ("add six to", 30), ("double", 48)],
    "warmup": [("double", 6), ("add two to", 5), ("subtract one from", 2)],
    "batch": [("quadruple", 16), ("halve", 2), ("double", 8)],
    "seed": [("increment", 790), ("subtract 100 from", 689), ("keep", 789)],
    "vocab": [("halve", 64), ("add 32 to", 160), ("double", 256)],
    "limit": [("halve", 8), ("double", 32), ("subtract two from", 14)],
    "rank": [("double", 2), ("quadruple", 4), ("increment", 2)],
}


def tasks():
    rng = random.Random(117)
    for name, edits in CHANGES.items():
        for op, expected in edits:
            vals = {expected, FIELDS[name], expected + 1, max(1, expected - 1)}
            while len(vals) < 4:
                vals.add(max(vals) + 1)
            options = sorted(vals)
            rng.shuffle(options)
            yield name, op, expected, options


def measure(name, op, expected, options, mode):
    source = FIELDS if mode == "full" else {name: FIELDS[name]}
    context = "\n".join(f"let {key} = {value}" for key, value in source.items())
    prompt = (
        "<|im_start|>system\nReturn just the updated integer. Pick from the list."
        "<|im_end|>\n<|im_start|>user\n"
        + context
        + f"\nModel configuration. {op} {name}. Options {options}"
    )
    grammar = "root ::= " + " | ".join(json.dumps(str(x)) for x in options)
    calls = []
    for _ in range(2):
        prompt += "<|im_end|>\n<|im_start|>assistant\n"
        answer, sent, got = agent_trial.complete(prompt, grammar)
        calls.append([answer, sent, got])
        if answer == str(expected):
            break
        prompt += answer + "<|im_end|>\n<|im_start|>user\nFailed. Check arithmetic."
    return calls


def trial(path):
    totals = {"full": Counter(), "field": Counter()}
    with open(path, "x", encoding="utf-8") as log:
        for i, (name, op, expected, options) in enumerate(tasks()):
            modes = ("full", "field") if i % 2 == 0 else ("field", "full")
            for mode in modes:
                calls = measure(name, op, expected, options, mode)
                ok = calls[-1][0] == str(expected)
                totals[mode].update(
                    tasks=1,
                    first=int(len(calls) == 1 and ok),
                    correct=int(ok),
                    retries=len(calls) - 1,
                    sent=sum(c[1] for c in calls),
                    got=sum(c[2] for c in calls),
                    failed_tokens=sum(
                        c[1] + c[2] for c in calls if c[0] != str(expected)
                    ),
                )
                print(
                    json.dumps([i, mode, name, op, expected, options, calls]),
                    file=log,
                    flush=True,
                )
    assert all(t["tasks"] == 30 for t in totals.values())
    print(json.dumps(totals))


def exact(binary):
    program = Path(__file__).resolve().parents[2] / "examples/ai/adjust.ahs"
    rows = list(tasks())
    with tempfile.TemporaryDirectory() as work:
        path = Path(work) / "edits.json"
        path.write_text(json.dumps([[FIELDS[name], op] for name, op, _, _ in rows]))
        out = subprocess.check_output(
            [binary, "run", "--interp", "--no-return-value", str(program), str(path)],
            timeout=30,
        )
        assert json.loads(out) == [expected for _, _, expected, _ in rows]
        print("structured configuration edits", len(rows))


if __name__ == "__main__":
    if len(sys.argv) == 2:
        exact(sys.argv[1])
    else:
        agent_trial.SERVER = f"http://127.0.0.1:{int(sys.argv[1])}/completion"
        trial(sys.argv[2])
