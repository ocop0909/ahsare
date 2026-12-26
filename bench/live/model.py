"""Cold requests. Only report-example status is sent back for one optional retry."""

import ast
import json
import os
import sys
import urllib.request
from pathlib import Path

from common import BASE, check
from context import digest, pack, question, select

SYSTEM = """You fix Python 3 bugs. Given a report and lines numbered N|source, return one JSON object with key edits. Each edit has an integer line (the original N) and a string replacement (one or more complete Python lines replacing that single line). Do not include N| in the replacement. Preserve the original indentation, including on the first line. To insert code include the original line too. Use at most 5 edits. Keep the fix minimal and general, with no hardcoded test cases. Do not edit comments or documentation. No explanation."""
SCHEMA = {
    "type": "object",
    "properties": {
        "edits": {
            "type": "array",
            "minItems": 1,
            "maxItems": 5,
            "items": {
                "type": "object",
                "properties": {
                    "line": {"type": "integer"},
                    "replacement": {"type": "string"},
                },
                "required": ["line", "replacement"],
                "additionalProperties": False,
            },
        }
    },
    "required": ["edits"],
    "additionalProperties": False,
}


def infer(messages, schema=SCHEMA, max_tokens=384):
    body = {
        "messages": messages,
        "temperature": 0,
        "seed": 117,
        "max_tokens": max_tokens,
        "cache_prompt": False,
        "response_format": {
            "type": "json_schema",
            "json_schema": {"name": "patch", "strict": True, "schema": schema},
        },
    }
    req = urllib.request.Request(
        "http://127.0.0.1:19473/v1/chat/completions",
        data=json.dumps(body).encode(),
        headers={"Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=1100) as response:
        result = json.load(response)
    content = result["choices"][0]["message"]["content"]
    usage = result["usage"]
    assert usage["prompt_tokens"] > 0 and usage["completion_tokens"] > 0
    return content, {
        "input": usage["prompt_tokens"],
        "output": usage["completion_tokens"],
        "reply": digest(content.encode()),
    }


def apply(before, visible, answer):
    try:
        edits = json.loads(answer)["edits"]
        if not isinstance(edits, list) or not 1 <= len(edits) <= 5:
            raise ValueError("format")
        modifications = {e["line"]: e["replacement"] for e in edits}
    except (KeyError, TypeError, json.JSONDecodeError) as err:
        raise ValueError("format") from err
    if len(modifications) != len(edits):
        raise ValueError("duplicate")
    lines = before.decode().split("\n")
    for n, value in modifications.items():
        if type(n) is not int or n not in visible:
            raise ValueError("unknown line")
        if type(value) is not str or len(value) > 1200 or "\r" in value:
            raise ValueError("format")
        lines[n - 1] = value.rstrip("\n")
    data = "\n".join(lines).encode()
    if data == before:
        raise ValueError("unchanged")
    try:
        ast.parse(data)
    except (ValueError, SyntaxError, RecursionError) as err:
        raise ValueError("syntax or indentation") from err
    return data


def run(root, issue, arm):
    report = question(issue)
    path, views = select(root, report)
    original = path.read_bytes()
    view = views[arm]
    prompt = (
        report
        + "\n\n"
        + str(path.relative_to(root))
        + "\n"
        + "".join(f"{n}|{s}\n" for n, s in view)
    )
    messages = [
        {"role": "system", "content": SYSTEM},
        {"role": "user", "content": prompt},
    ]
    row = {
        "base": BASE,
        "issue": issue,
        "arm": arm,
        "file": str(path.relative_to(root)),
        "original": digest(original),
        "prompt": digest(prompt.encode()),
        "lines": len(view),
        "attempts": [],
    }
    for _ in range(2):
        content, cost = infer(messages)
        row["attempts"].append(cost)
        try:
            try:
                data = apply(original, dict(view), content)
                cost["candidate"] = digest(data)
                if arm == "ahsare":
                    cost["payload"] = pack(root, path, data)
                else:
                    path.write_bytes(data)
                cost["result"] = (
                    "selected"
                    if check(root, "public", issue)["code"] == 0
                    else "report example failed"
                )
            except ValueError as err:
                cost["result"] = str(err)
            print(issue, arm, cost["input"], cost["output"], cost["result"], flush=True)
            if cost["result"] == "selected":
                Path("proposal.json").write_text(content)
                row["extra"] = check(root, "extra", issue)
                row["suite"] = check(root, "suite")
                break
        finally:
            path.write_bytes(original)
        messages.extend(
            [
                {"role": "assistant", "content": content},
                {
                    "role": "user",
                    "content": "Result: "
                    + cost["result"]
                    + ". Retry on the original code. Include the indentation in every replacement.",
                },
            ]
        )
    Path("record.json").write_text(json.dumps(row) + "\n")


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), int(os.environ["ISSUE"]), os.environ["ARM"])
