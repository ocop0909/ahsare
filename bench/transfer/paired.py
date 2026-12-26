"""Use the same original checkout for every attempt. Never import project code here."""

import ast
import json
import os
import subprocess
import time
from pathlib import Path

from context import digest, pack
from edit_protocol import reply, request
from environment import HERE, case, check, root
from guarded_edit import Guard
from model import SYSTEM, apply, infer


def view(original, c):
    tree = ast.parse(original)
    f = tree
    for name in c["function"].split("."):
        (f,) = [node for node in f.body if getattr(node, "name", None) == name]
    assert isinstance(f, ast.FunctionDef)
    doc = f.body[0] if ast.get_docstring(f) is not None else None
    lines = original.decode().splitlines()
    complete = list(enumerate(lines[f.lineno - 1 : f.end_lineno], f.lineno))
    lo, hi = (doc.lineno, doc.end_lineno) if doc else (0, 0)
    args = [[f.name], f.name, f.lineno, lo, hi, [s for _, s in complete]]
    run = subprocess.run(
        [
            os.environ["AHSARE_CLI"],
            "run",
            "--interp",
            "--all-checks",
            "--no-return-value",
            HERE.parents[1] / "examples/ai/issue_context.ahs",
        ],
        text=True,
        input=json.dumps(args, ensure_ascii=False) + "\n",
        check=True,
        capture_output=True,
        timeout=60,
    )
    compact = [(i, s) for i, s in json.loads(run.stdout)]
    assert compact and all(lines[i - 1] == s for i, s in compact)
    return {"full": complete, "compact": compact, "guarded": compact}


def question(c):
    obj = json.loads(Path(os.environ["RUNNER_TEMP"], "question.json").read_text())
    assert obj["number"] == c["id"]
    text = (
        obj["title"]
        + "\n"
        + obj["body"].replace("\r\n", "\n").split(c["cut"])[0].strip()
    )
    assert digest(text.encode()) == c["digest"]
    return text


def solve(c, arm, rows, text, original, path):
    start = time.monotonic()
    task = c["id"]
    prompt = text + "\n\n" + c["path"] + "\n" + "".join(f"{i}|{s}\n" for i, s in rows)
    row = {
        "id": task,
        "arm": arm,
        "base": c["base"],
        "original": digest(original),
        "context": digest(prompt.encode()),
        "lines": len(rows),
        "local": [],
        "calls": [],
    }
    visible = dict(rows)
    guard = Guard(original, visible)

    def test(data, info):
        info["candidate"] = digest(data)
        try:
            if arm != "full":
                info["payload"] = pack(root(), path, data)
            else:
                path.write_bytes(data)
            info["public"] = check(root(), task, "public")["code"]
            return "selected" if info["public"] == 0 else "report example failed"
        finally:
            path.write_bytes(original)

    chosen = None
    if arm == "guarded":
        for n, body, data in guard.variants():
            info = {"line": n}
            row["local"].append(info)
            try:
                info["result"] = test(data, info)
            except ValueError:
                info["result"] = "pack"
            if info["result"] == "selected":
                chosen = data
                break
    messages = [
        {"role": "system", "content": SYSTEM},
        {"role": "user", "content": prompt},
    ]
    reason = None
    while chosen is None and len(row["calls"]) < 2:
        if arm == "guarded":
            messages, schema = request(guard, prompt, reason)
            content, info = infer(messages, schema)
        else:
            content, info = infer(messages)
        row["calls"].append(info)
        info["replyText"] = content
        try:
            if arm == "guarded":
                data = reply(guard, content, reason is not None)
            else:
                data = apply(original, visible, content)
            result = test(data, info)
        except ValueError as err:
            result = str(err)
        info["result"] = result
        print(task, arm, info["input"], info["output"], result, flush=True)
        if result == "selected":
            chosen = data
            break
        reason = result
        messages.extend(
            [
                {"role": "assistant", "content": content},
                {
                    "role": "user",
                    "content": "Result: "
                    + reason
                    + ". Retry on the original code. Include the indentation in every replacement.",
                },
            ]
        )
    row["seconds"] = round(time.monotonic() - start, 2)
    if chosen is not None:
        Path(arm + ".py.txt").write_bytes(chosen)
        path.write_bytes(chosen)
        try:
            row["extra"] = check(root(), task, "extra")
            row["suite"] = check(root(), task, "suite")
        finally:
            path.write_bytes(original)
    return row


def main():
    c = case()
    path = root() / c["path"]
    assert path.resolve().is_relative_to(root()) and not path.is_symlink()
    original = path.read_bytes()
    contexts = view(original, c)
    text = question(c)
    for arm in os.environ["ARMS"].split(","):
        row = solve(c, arm, contexts[arm], text, original, path)
        assert path.read_bytes() == original
        Path(arm + ".json").write_text(json.dumps(row) + "\n")


if __name__ == "__main__":
    main()
