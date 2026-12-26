"""One local, fixed model, no tools or network access for generated code."""

import json
import os
import shutil
import subprocess
import tempfile
import urllib.request
from pathlib import Path

from cases import ROOT, digest, targets
from constraint import grammar
from grade import controls, test
from search import ARMS, CLI, context

GRAMMAR = r'root ::= "- " [^\n\r]+ "\n+ " [^\n\r]+ "\n"'
MODEL = "Qwen2.5-Coder-3B-Instruct-Q4_K_M"


def generate(prompt, rules):
    body = {
        "prompt": prompt,
        "grammar": rules,
        "temperature": 0,
        "seed": 117,
        "n_predict": 160,
        "cache_prompt": False,
        "stop": ["<|im_end|>"],
    }
    req = urllib.request.Request(
        "http://127.0.0.1:19473/completion",
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=420) as response:
        result = json.load(response)
    assert result["tokens_evaluated"] > 0 and result["tokens_predicted"] > 0
    return result["content"], {
        "input": result["tokens_evaluated"],
        "output": result["tokens_predicted"],
    }


def proposal(before, content, arm):
    # Both arms have the same editing contract. Reindent at the only match.
    rows = content.splitlines()
    if len(rows) != 2 or not rows[0].startswith("- ") or not rows[1].startswith("+ "):
        return None, "format"
    old, new = (r[2:].strip() for r in rows)
    if not old or not new or old == new or old == "..." or "\x00" in content:
        return None, "invalid"
    lines = before.decode().split("\n")
    indices = [i for i, line in enumerate(lines) if line.strip() == old]
    if len(indices) != 1:
        return None, "match"
    i = indices[0]
    line = lines[i]
    lines[i] = line[: len(line) - len(line.lstrip())] + new
    expected = "\n".join(lines).encode()
    if arm in ("bm25", "bm25_full"):
        return expected, None
    with tempfile.TemporaryDirectory(dir=ROOT) as temp:
        path = Path(temp) / "candidate.py"
        path.write_bytes(before)
        result = subprocess.run(
            [CLI, "edit", "candidate.py"],
            cwd=temp,
            check=False,
            capture_output=True,
            timeout=30,
            env={
                **os.environ,
                "AHSARE_UNDO": "0",
                "AHSARE_PYTHON": "0",
                "AHSARE_JIT": "0",
            },
            input=("- " + line + "\n+ " + lines[i] + "\n").encode(),
        )
        if result.returncode or path.read_bytes() != expected:
            return None, "edit"
    return expected, None


def solve(root, path, issue, arm, before, check):
    view = context(root, path, issue, arm)
    prompt = (
        "<|im_start|>system\nYou fix Python bugs by replacing one line. Return exactly two lines. "
        'First "- " followed by the exact original line, then "+ " followed by its corrected version. '
        "Keep the same indentation. No explanation.<|im_end|>\n<|im_start|>user\n"
        + issue
        + "\nFile: "
        + path
        + "\nSource excerpts:\n"
        + view
        + "<|im_end|>\n<|im_start|>assistant\n"
    )
    rules = grammar(before, view) if os.getenv("FIELD_CONSTRAINT") == "1" else GRAMMAR
    attempts = []
    for trial in range(2):
        content, counts = generate(prompt, rules)
        data, reason = proposal(before, content, arm)
        if data is not None:
            reason = check(data)
        attempts.append(
            {
                **counts,
                "result": reason,
                "outputHash": digest(content.encode()),
                "candidate": digest(data) if data else None,
            }
        )
        if reason == "pass":
            break
        # The model sees only the failure category, never an assertion or test.
        prompt += content + "<|im_end|>\n<|im_start|>user\n"
        prompt += (
            "Tests failed."
            if reason in ("test", "regression")
            else "The one-line replacement was not accepted."
        )
        prompt += (
            " Try once more on the original code.<|im_end|>\n<|im_start|>assistant\n"
        )
    return {"view": digest(view.encode()), "attempts": attempts}


def evaluate(r, index):
    control, root, testpath, names, before, gold = controls(r)
    result = {
        "model": MODEL,
        "index": index,
        "control": control,
        "reference": digest(gold),
    }
    print("control", control, flush=True)
    file = root / r["path"]

    def check(data):
        file.write_bytes(data)
        try:
            results = test(root, testpath, names)
        finally:
            file.write_bytes(before)
        if results[0] != "passed":
            return "test"
        if any(s != "passed" for s in results[1:]):
            return "regression"
        return "pass"

    if control["valid"]:
        arms = ["bm25_full", "issue"] if os.getenv("FIELD_ISSUE") == "1" else ARMS
        if os.getenv("FIELD_CONSTRAINT") == "1":
            arms = ["issue"]
        for arm in arms if index % 2 == 0 else arms[::-1]:
            result[arm] = solve(
                root, r["path"], r["problem_statement"], arm, before, check
            )
            print(
                control["id"],
                arm,
                [t["result"] for t in result[arm]["attempts"]],
                flush=True,
            )
    shutil.rmtree(root)
    return result


if __name__ == "__main__":
    shard = int(os.environ["SHARD"])
    with open("paired.jsonl", "x") as out:
        for i, r in enumerate(targets()):
            if i % 5 == shard:
                print(json.dumps(evaluate(r, i)), file=out, flush=True)
