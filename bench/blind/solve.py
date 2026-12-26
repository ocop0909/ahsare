"""One fixed model vs deterministic search with the identical model as fallback."""

import ast
import json
import os
import subprocess
import time
import urllib.request

from localize import CLI, candidates, rank, reproducer
from runner import check, checkout, digest, grade, passed, run

LIMIT = 40


def infer(prompt, choices):
    grammar = (
        "root ::= ("
        + " | ".join(json.dumps(str(i)) for i in range(choices))
        + r') " | " [^\r\n]+ "\n"'
    )
    body = {
        "prompt": prompt,
        "grammar": grammar,
        "temperature": 0,
        "seed": 117,
        "n_predict": 128,
        "cache_prompt": False,
        "stop": ["<|im_end|>"],
    }
    request = urllib.request.Request(
        "http://127.0.0.1:19473/completion",
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(request, timeout=420) as response:
        result = json.load(response)
    content = result["content"]
    return content, {
        "input": result["tokens_evaluated"],
        "output": result["tokens_predicted"],
        "reply": digest(content.encode()),
    }


def model_requests(ranked, example):
    view = ""
    count = 0
    for i, (_, (path, no, text)) in enumerate(ranked[:48]):
        line = f"{i} | {path}:{no} | {text.strip()}\n"
        if len((view + line).encode()) > 4400:
            break
        view += line
        count += 1
    prompt = (
        "<|im_start|>system\nYou fix Python by replacing exactly one executed source line. Choose the most likely faulty row in the ranked trace. Output only its row ID, a pipe, and the complete corrected line. Indentation is restored automatically. Do not copy the original line.<|im_end|>\n<|im_start|>user\nFailing test:\n"
        + example
        + "\nExecuted lines, ranked by failure coverage:\n"
        + view
        + "<|im_end|>\n<|im_start|>assistant\n"
    )
    for _ in range(2):
        content, cost = infer(prompt, count)
        row, _, new = content.strip().partition(" | ")
        i = int(row) if row.isascii() and row.isdigit() and int(row) < count else -1
        reason = yield i, new, cost
        prompt += (
            content
            + "<|im_end|>\n<|im_start|>user\nResult: "
            + reason
            + ". Try a different fix on the original code.<|im_end|>\n<|im_start|>assistant\n"
        )


def patch(root, path, line, new):
    file = root / path
    old = file.read_bytes()
    lines = old.decode().split("\n")
    original = lines[line - 1]
    if (
        not new.strip()
        or new.strip() == original.strip()
        or len(new) > 360
        or len(new.splitlines()) != 1
    ):
        return None
    lines[line - 1] = original[: len(original) - len(original.lstrip())] + new.strip()
    data = "\n".join(lines).encode()
    try:
        ast.parse(data)
    except (ValueError, TypeError, SyntaxError, RecursionError):
        return None
    return data


def try_one(root, test, nodes, ranked, index, new, record, pack):
    if not 0 <= index < len(ranked):
        return "invalid"
    path, no, _ = ranked[index][1]
    file = root / path
    before = file.read_bytes()
    data = patch(root, path, no, new)
    if data is None:
        return "invalid"
    record.update(row=index, candidate=digest(data))
    try:
        if pack:

            def cli(args, payload):
                return subprocess.run(
                    [CLI, "edit", *args],
                    cwd=root,
                    input=payload,
                    capture_output=True,
                    check=False,
                    timeout=20,
                    env={
                        **os.environ,
                        "AHSARE_UNDO": "0",
                        "AHSARE_PYTHON": "0",
                        "AHSARE_JIT": "0",
                    },
                )

            p = cli(["--pack", path], data)
            assert file.read_bytes() == before
            if p.returncode:
                return "pack"
            if cli([], p.stdout).returncode or file.read_bytes() != data:
                return "edit"
            record["payload"] = digest(p.stdout)
        else:
            file.write_bytes(data)
        smoke = check(root, "smoke", *nodes)
        record["smoke"] = smoke["code"]
        if not passed(smoke) or smoke["counts"]["passed"] != len(nodes):
            return "test"
        module = check(root, "smoke", test)
        record["module"] = module["counts"]
        if not passed(module):
            return "module"
        return "selected"
    finally:
        file.write_bytes(before)


def search(root, test, nodes, ranked, example, model):
    start = time.monotonic()
    history = []
    if model:
        stream = model_requests(ranked, example)
        proposal = next(stream)
    else:
        stream = iter((i, line, {}) for i, line in candidates(ranked)[:LIMIT])
        proposal = next(stream, None)
    chosen = None
    while proposal is not None:
        index, new, record = proposal
        result = try_one(root, test, nodes, ranked, index, new, record, not model)
        record["result"] = result
        history.append(record)
        if result == "selected":
            path, no, _ = ranked[index][1]
            chosen = (path, patch(root, path, no, new))
            break
        if model:
            try:
                proposal = stream.send(result)
            except StopIteration:
                break
        else:
            proposal = next(stream, None)
    return {"attempts": history, "seconds": round(time.monotonic() - start, 2)}, chosen


def evaluate(case, root):
    checkout(case, root)
    test = case["test"]
    old = check(root, "trace", test)
    trace = old.pop("hits", [])
    report = {"id": case["fix"], "before": old, "lines": len(trace)}
    if not (old["code"] == 1 and old["counts"].get("failed") and trace):
        return {**report, "excluded": "no reproducible failure"}
    example = reproducer(root, test, old["failed"])
    ranked = rank(root, trace, example)
    report["ranked"] = len(ranked)
    if not ranked:
        return {**report, "excluded": "empty trace"}
    selected = {}
    for arm in ["rules", "model"]:
        report[arm], selected[arm] = search(
            root, test, old["failed"], ranked, example, arm == "model"
        )
        print(arm, len(report[arm]["attempts"]), bool(selected[arm]), flush=True)
    # Both arms have stopped. The grading path and the reference bytes first enter here.
    expected, gold = grade(case, root)
    before = (root / expected).read_bytes()
    oldlines = before.splitlines()
    newlines = gold.splitlines()
    changed = {i for i, (a, b) in enumerate(zip(oldlines, newlines), 1) if a != b}
    report["fileRank"] = next(
        (i for i, (_, (p, _, _)) in enumerate(ranked, 1) if p == expected), None
    )
    report["lineRank"] = next(
        (
            i
            for i, (_, (p, n, _)) in enumerate(ranked, 1)
            if p == expected and n in changed
        ),
        None,
    )
    report["reference"] = digest(gold)
    for arm, pair in selected.items():
        if pair is None:
            continue
        path, data = pair
        original = (root / path).read_bytes()
        (root / path).write_bytes(data)
        try:
            suite = check(
                root, "suite", "tests" if test.startswith("tests/") else "networkx"
            )
        finally:
            (root / path).write_bytes(original)
        report[arm].update(
            file=path == expected, exact=path == expected and data == gold, suite=suite
        )
    return report


if __name__ == "__main__":
    run(evaluate)
