"""Language bridge for execution counts and source spans. No patch data here."""

import ast
import io
import json
import keyword
import os
import re
import subprocess
import tokenize
from pathlib import Path

CLI = os.environ["AHSARE_CLI"]
PROGRAM = Path(__file__).resolve().parents[2] / "examples/ai/repair.ahs"


def ahsare(data,program=PROGRAM):
    if not data:
        return []
    output = subprocess.run(
        [CLI, "run", "--interp", "--all-checks", "--no-return-value", program],
        input="".join(json.dumps(r, ensure_ascii=False) + "\n" for r in data),
        text=True,
        capture_output=True,
        check=False,
        timeout=90,
    )
    if output.returncode:
        raise RuntimeError(output.stderr[:500], output.stdout[:250])
    results = [json.loads(line) for line in output.stdout.splitlines()]
    assert len(results) == len(data)
    return results


def reproducer(root, test, nodes):
    lines = (root / test).read_text().splitlines()
    tree = ast.parse("\n".join(lines))
    names = {node.split("::")[-1].split("[")[0] for node in nodes}
    return "\n".join(
        "\n".join(lines[f.lineno - 1 : f.end_lineno])
        for f in ast.walk(tree)
        if isinstance(f, ast.FunctionDef) and f.name in names
    )[:2000]


def rank(root, trace, example):
    features = []
    records = []
    files = {}
    names = set(re.findall(r"\b[A-Za-z_]\w*\b", example))
    for path, line, fail, ok, order in trace:
        if (
            not re.fullmatch(
                r"(?:networkx|src/packaging|packaging|more_itertools)/(?:\w+/)*\w+\.py",
                path,
            )
            or "/tests/" in path
        ):
            continue
        if path not in files:
            text = (root / path).read_text()
            funcs = [
                f for f in ast.walk(ast.parse(text)) if isinstance(f, ast.FunctionDef)
            ]
            files[path] = (text.splitlines(), funcs)
        rows, funcs = files[path]
        body = rows[line - 1]
        if (
            len(body) > 240
            or not body.strip()
            or body.lstrip().startswith(
                (
                    "#",
                    "@",
                    "def ",
                    "class ",
                    "import ",
                    "from ",
                    "raise ",
                    "assert ",
                    '"""',
                    "'''",
                )
            )
        ):
            continue
        scope = next((f for f in funcs if f.lineno <= line <= f.end_lineno), None)
        direct = bool(scope and scope.name in names)
        tail = body.strip().startswith(("return ", "yield ", "if ", "elif ", "while "))
        features.append(["rank", fail, ok, order, direct, tail])
        records.append((path, line, body))
    ranked = sorted(zip(ahsare(features), records), key=lambda p: (-p[0], p[1]))
    return ranked


def spans(body):
    try:
        parts = list(tokenize.generate_tokens(io.StringIO(body.strip()).readline))
    except (tokenize.TokenError, IndentationError):
        return []
    tokens = [
        t for t in parts if t.type in (tokenize.OP, tokenize.NAME, tokenize.NUMBER)
    ]
    names = [
        t.string
        for t in tokens
        if t.type == tokenize.NAME and not keyword.iskeyword(t.string)
    ]
    result = []
    pad = len(body) - len(body.lstrip())
    for i, t in enumerate(tokens):
        word = t.string
        if word in ["=", ":", "[", "]", "(", ")", "{", "}", ",", ".", ";"]:
            continue
        prev = tokens[i - 1].string if i else None
        after = tokens[i + 1].string if i + 1 < len(tokens) else None
        if after == "=" or (
            word == "in" and any(v.string == "for" for v in tokens[:i])
        ):
            continue
        other = []
        if word in names and prev != "." and after not in ["(", "."] and len(word) <= 2:
            other = sorted(
                {n for n in names if n != word and len(n) == len(word) and n.islower()}
            )[:3]
        result.append([pad + t.start[1], pad + t.end[1], other])
    return result


def candidates(ranked):
    head = ranked[:80]
    options = ahsare([["mutate", body, spans(body)] for score, (p, n, body) in head])
    pool = []
    for i, changes in enumerate(options):
        score, (path, line, old) = head[i]
        for cost, new in changes:
            if old.strip() != new.strip():
                pool.append((cost - score + i, i, new))
    return list(dict.fromkeys((i, new) for cost, i, new in sorted(pool)))


if __name__ == "__main__":
    assert ahsare([["rank", 1, 0, 9, True, True]]) == [291]
    assert (0, "    return n <= 1") in candidates(
        [(80, ("a.py", 8, "    return n < 1"))]
    )
    print("ok")
