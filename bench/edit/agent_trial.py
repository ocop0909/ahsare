"""Paired, deterministic constrained decoding trial with a local llama.cpp server.

Only synthetic prompts reach the loopback server. Model text is compared with a
checked set of requests. It is never executed, evaluated or passed to a shell.
"""

import json
import os
import random
import subprocess
import sys
import tempfile
import urllib.request
from collections import Counter
from pathlib import Path

SOURCE = """# @id SHIP
fn free(premium: Bool, total: Int) -> Bool:
    return premium and total >= 500
# @id FEE
fn fee(total: Int) -> Int:
    return 20
# @id LABEL
fn label(total: Int) -> Str:
    return "standard"
"""
SERVER = "http://127.0.0.1:19473/completion"


def tasks():
    rng = random.Random(117)
    labels = ["silver", "gold", "priority", "express", "rapid", "economy"]
    for i in range(10):
        threshold = 250 + i * 13
        for kind in ("SHIP", "FEE", "LABEL"):
            if kind == "SHIP":
                options = [f"premium=true,total={threshold + d}..499=>true" for d in (0, -1, 1, 10)]
                job = f"Premium orders now ship free starting at {threshold} inclusive. Previously 500."
            elif kind == "FEE":
                fee = 5 + i
                options = [
                    f"total={threshold + d}..499=>{fee + x}"
                    for d, x in [(0, 0), (1, 0), (0, 1), (-1, -1)]
                ]
                job = f"Set the fee to {fee} for totals {threshold} through 499, inclusive."
            else:
                words = [labels[(i + k) % len(labels)] for k in range(3)]
                options = [
                    f'total={threshold + d}..499=>"{words[x]}"'
                    for d, x in [(0, 0), (0, 1), (1, 0), (-1, 2)]
                ]
                job = f"Use the {words[0]} label for orders from {threshold} inclusive up to but excluding 500."
            target = "@id:" + kind
            expected = f"change {target} {options[0]}"
            rng.shuffle(options)
            yield kind + str(i), target, job, expected, options


def complete(prompt, grammar):
    data = {
        "prompt": prompt,
        "n_predict": 48,
        "temperature": 0,
        "seed": 117,
        "cache_prompt": False,
        "stop": ["<|im_end|>", "\n"],
    }
    if grammar:
        data["grammar"] = grammar
    req = urllib.request.Request(
        SERVER, json.dumps(data).encode(), {"Content-Type": "application/json"}
    )
    with urllib.request.urlopen(req, timeout=180) as reply:
        row = json.load(reply)
    assert row["tokens_evaluated"] > 0 and row["tokens_predicted"] >= 0
    return row["content"].strip(), row["tokens_evaluated"], row["tokens_predicted"]


def run(binary, output, keys=False, regions=False):
    totals = {"keys": Counter()} if keys else {"plain": Counter(), "grammar": Counter()}
    if regions:
        assert not keys
        totals = {"regions": Counter()}
    with tempfile.TemporaryDirectory() as work, open(output, "x", encoding="utf-8") as log:
        root = Path(work) / "app"
        (root / ".git").mkdir(parents=True)
        (root / "rules.ahs").write_text(SOURCE, encoding="utf-8")
        env = dict(
            os.environ,
            AHSARE_MEMORY_DIR=str(Path(work) / "memory"),
            AHSARE_UNDO_DIR=str(Path(work) / "undo"),
        )
        for i, (name, target, job, expected, options) in enumerate(tasks()):

            def checked(*extra, target=target, options=options):
                return subprocess.check_output(
                    [binary, "agent", "grammar", target, *options, "--encoding", "bytes", *extra],
                    cwd=root,
                    env=env,
                    encoding="utf-8",
                    timeout=60,
                ).strip()

            if regions:
                candidates = json.loads(checked("--regions"))["enum"]
                assert candidates == options
                expected = expected.split(" ", 2)[2]
                grammar = checked("--regions", "--gbnf")
                problem = (
                    job
                    + "\nChoose exactly one rule for "
                    + target
                    + ". Return only that line.\n"
                    + "\n".join(candidates)
                )
            elif keys:
                menu = json.loads(checked("--keys"))
                candidates = menu["options"]
                assert len(candidates) == 4 and list(candidates.values()) == options
                expected = next(
                    k for k, v in candidates.items() if f"change {target} {v}" == expected
                )
                grammar = menu["grammar"]
                problem = (
                    job
                    + "\nChoose one change for "
                    + target
                    + ". Return only its letter.\n"
                    + "\n".join(f"{k} {v}" for k, v in candidates.items())
                )
            else:
                candidates = json.loads(checked())["enum"]
                grammar = checked("--gbnf")
                assert expected in candidates and len(candidates) == 4
                problem = (
                    job
                    + "\nChoose exactly one command from this list. Return only that line.\n"
                    + "\n".join(candidates)
                )
            for arm in list(reversed(totals)) if i % 2 else list(totals):
                dialogue = (
                    "<|im_start|>system\nYou edit Ahsare rules.<|im_end|>\n<|im_start|>user\n"
                    + problem
                )
                attempts = []
                for _ in range(2):
                    dialogue += "<|im_end|>\n<|im_start|>assistant\n"
                    answer, sent, got = complete(dialogue, grammar if arm != "plain" else "")
                    valid, ok = answer in candidates, answer == expected
                    if keys and valid:
                        chosen = subprocess.check_output(
                            [binary, "agent", "select", menu["ref"], answer, "--encoding", "bytes"],
                            cwd=root,
                            env=env,
                            encoding="utf-8",
                            timeout=60,
                        )
                        assert (
                            json.loads(chosen)["request"] == f"change {target} {candidates[answer]}"
                        )
                    attempts.append(
                        {"answer": answer, "sent": sent, "received": got, "valid": valid, "ok": ok}
                    )
                    totals[arm].update(request=sent, reply=got, invalid=int(not valid), calls=1)
                    if ok:
                        break
                    hint = (
                        "Check both the value and endpoints."
                        if valid
                        else "Copy one listed line exactly."
                    )
                    dialogue += answer + "<|im_end|>\n<|im_start|>user\n" + hint
                totals[arm].update(passed=int(ok), first=int(attempts[0]["ok"]), tasks=1)
                print(
                    json.dumps({"task": name, "arm": arm, "attempts": attempts}),
                    file=log,
                    flush=True,
                )
            print(name, json.dumps(totals), flush=True)
    assert all(t["tasks"] == 30 for t in totals.values())
    print(json.dumps(totals, sort_keys=True))


if __name__ == "__main__":
    run(
        Path(sys.argv[1]).resolve(),
        sys.argv[2],
        keys="--keys" in sys.argv[3:],
        regions="--regions" in sys.argv[3:],
    )
