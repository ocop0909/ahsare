"""Both strategies see only the buggy checkout, test failures and execution data."""

import ast
import json
import re
from pathlib import Path

from context import digest
from edit_protocol import Invalid, reply, request
from guarded_edit import Guard, run_ahsare
from localize import ahsare, candidates, reproducer
from model import infer
from structural_edits import patterns

RULES = Path(__file__).resolve().parents[2] / "examples/ai/find_fault.ahs"


def rank(root, trace, example):
    names = set(re.findall(r"\b[A-Za-z_]\w*", example))
    files = {}
    records = []
    features = []
    stack = {tuple(v) for v in trace["stack"]}
    last = max((h[4] for h in trace["hits"]), default=0)
    for path, num, bad, good, order in trace["hits"]:
        if not re.fullmatch(r"[\w./-]+\.py", path) or not (
            root / path
        ).resolve().is_relative_to(root):
            continue
        if path not in files:
            try:
                raw = (root / path).read_bytes()
                tree = ast.parse(raw)
                files[path] = (
                    raw.decode().splitlines(),
                    sorted(
                        [
                            f
                            for f in ast.walk(tree)
                            if isinstance(f, (ast.FunctionDef, ast.AsyncFunctionDef))
                        ],
                        key=lambda f: f.end_lineno - f.lineno,
                    ),
                )
            except (ValueError, SyntaxError, OSError):
                continue
        lines, funcs = files[path]
        if not 1 <= num <= len(lines):
            continue
        row = lines[num - 1]
        if (
            not row.strip()
            or len(row) > 240
            or row.strip().startswith(("#", "def ", "class ", "from ", "import ", "@"))
        ):
            continue
        fn = next((f for f in funcs if f.lineno <= num <= f.end_lineno), None)
        direct = bool(fn and fn.name in names)
        decision = row.lstrip().startswith(
            ("return ", "yield ", "if ", "elif ", "while ", "raise ")
        )
        features.append(
            [
                bad,
                good,
                round(order * 48 / max(last, 1)),
                direct,
                decision,
                (path, num) in stack,
            ]
        )
        records.append((path, num, row))
        if len(records) >= 49999:
            break
    ranked = sorted(
        zip(ahsare(features, RULES), records, strict=True), key=lambda a: (-a[0], a[1])
    )
    return ranked


def view(before, focus, small):
    lines = before.decode().splitlines()
    budget = 1100 if small else 3400
    rows = {}
    width = 2 if small else 6
    for gap in range(width + 1):
        for j in focus[: (7 if small else 16)]:
            for n in (j - gap, j + gap):
                if n in rows or not 1 <= n <= len(lines):
                    continue
                s = lines[n - 1]
                if not s.strip() or s.strip().startswith("#") or len(s) + 6 > budget:
                    continue
                rows[n] = s
                budget -= len(s) + 6
    return dict(sorted(rows.items()))


def proposals(guard, ranked):
    for kind, answer, data in patterns(guard, run_ahsare):
        yield kind, answer, data
    for i, text in candidates(ranked[:24])[:64]:
        n = ranked[i][1][1]
        patch = {"edits": [{"line": n, "replacement": text}]}
        try:
            data = guard.apply(json.dumps(patch))
        except Invalid:
            continue
        yield "mutate", patch, data
    for n, text, data in guard.variants():
        yield "variant", {"edits": [{"line": n, "replacement": text}]}, data


def solve(root, test, trace, assess):
    sample = reproducer(root, test, trace["failed"])
    ranked = rank(root, trace, sample)
    out = {
        "top": list(dict.fromkeys(r[0] for _, r in ranked))[:5],
        "wide": {},
        "lean": {},
    }
    if not ranked:
        return out
    path = ranked[0][1][0]
    before = (root / path).read_bytes()
    ranked = [p for p in ranked if p[1][0] == path]
    focus = [r[1] for _, r in ranked]
    out["lines"] = focus[:10]
    out["source"] = digest(before)
    for arm in ("wide", "lean"):
        attempt = out[arm]
        attempt["trials"] = []
        rows = view(before, focus, arm == "lean")
        guard = Guard(before, rows)
        attempt["visible"] = list(rows)
        if arm == "lean":
            for kind, answer, data in proposals(guard, ranked):
                if (
                    assess(path, data, kind, answer, attempt)
                    or len(attempt["trials"]) >= 16
                ):
                    break
            if attempt.get("selected"):
                continue
        body = (
            "Failing test:\n"
            + sample[: (630 if arm == "lean" else 1400)]
            + "\n"
            + trace["error"][:240]
            + "\n"
            + path
            + "\n"
            + "".join(f"{n}|{s}\n" for n, s in rows.items())
        )
        try:
            msgs, schema = request(guard, body)
            raw, cost = infer(msgs, schema, 192)
            attempt["model"] = cost
            cost["prompt"] = digest(body.encode())
            data = reply(guard, raw, False)
        except Invalid as err:
            attempt["rejected"] = str(err)
            continue
        assess(path, data, "model", json.loads(raw), attempt)
    return out
