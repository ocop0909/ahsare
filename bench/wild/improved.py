"""Follow-up policy. No target, issue ID, test literals or repository-specific maps."""

import ast
import json
import os
import re
from functools import partial
from pathlib import Path

from context import digest
from edit_protocol import Invalid, reply, request
from guarded_edit import Guard
from localize import ahsare, reproducer
from model import infer
from recovery import proposals as recoveries
from search import RULES, proposals, rank, view


def editable(path):
    p = Path(path)
    return (
        not p.is_absolute()
        and ".." not in p.parts
        and not {
            "test",
            "tests",
            "testing",
            "fixtures",
            "examples",
            "docs",
            "benchmarks",
            "specs",
        }
        & set(p.parts)
        and not p.stem.startswith(("test_", "spec_"))
        and not p.stem.endswith(("_test", "_spec", "_tests"))
        and p.stem not in ("conftest", "tests", "test", "testing", "setup")
        and p.suffix == ".py"
    )


def locate(root, test, trace, sample):
    clean = [r for r in trace["hits"] if editable(r[0])]
    ranked = rank(root, {**trace, "hits": clean}, sample)
    hint = Path(test).stem.removeprefix("test_").removesuffix("_test")
    words = set(re.findall(r"[a-zA-Z0-9]+", sample.lower()))
    if not ranked and hint.isidentifier():
        # A subprocess can leave no trace. Require an unambiguous module name.
        paths = [
            p
            for p in root.rglob(hint + ".py")
            if editable(p.relative_to(root))
            and not p.is_symlink()
            and p.resolve().is_relative_to(root)
        ]
        if len(paths) == 1:
            p = paths[0]
            text = p.read_text()
            for i, line in enumerate(text.splitlines(), 1):
                tokens = set(re.findall(r"[a-zA-Z0-9]+", line.lower()))
                if (
                    line.strip()
                    and not line.strip().startswith("#")
                    and tokens & words
                    and len(line) < 200
                ):
                    ranked.append(
                        (len(tokens & words), (str(p.relative_to(root)), i, line))
                    )
    paths = sorted({r[0] for _, r in ranked})
    features = []
    for path in paths:
        stem = Path(path).stem
        features.append(
            [stem == hint, len(stem) >= 3 and stem in words, stem == "__init__"]
        )
    bonus = dict(
        zip(paths, ahsare(features, RULES.with_name("rank_module.ahs")), strict=True)
    )
    return sorted(
        ((s + bonus[r[0]], r) for s, r in ranked), key=lambda r: (-r[0], r[1])
    )


def improve(root, test, trace, assess):
    sample = reproducer(root, test, trace["failed"])
    ranked = locate(root, test, trace, sample)
    arm = {"trials": []}
    out = {
        "top": list(dict.fromkeys(r[0] for _, r in ranked))[:5],
        "wide": {},
        "lean": arm,
    }
    if not ranked:
        return out
    path = out["top"][0]
    assert editable(path)
    before = (root / path).read_bytes()
    out["source"] = digest(before)
    ranked = [p for p in ranked if p[1][0] == path]
    focus = {n: i for i, (_, (_, n, _)) in enumerate(ranked[:80])}
    out["lines"] = list(focus)[:10]
    visible = set(focus)
    for node in ast.walk(ast.parse(before)):
        if isinstance(node, ast.ExceptHandler) and node.type:
            visible.add(node.type.lineno)
    guard = Guard(before, visible)
    arm["visible"] = sorted(visible)
    for kind, answer, data in recoveries(guard, focus, trace["error"]):
        if assess(path, data, kind, answer, arm):
            return out
        if len(arm["trials"]) >= 12:
            break
    rows = view(before, list(focus), True)
    guard.visible = set(rows)
    arm["visible"] = list(rows)
    for kind, answer, data in proposals(guard, ranked):
        if assess(path, data, kind, answer, arm):
            return out
        if len(arm["trials"]) >= 16:
            break
    body = (
        "Failing test:\n"
        + sample[:630]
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
        arm["model"] = cost
        cost["prompt"] = digest(body.encode())
        data = reply(guard, raw, False)
    except Invalid as err:
        arm["rejected"] = str(err)
        return out
    assess(path, data, "model", json.loads(raw), arm)
    return out


if __name__ == "__main__":
    from env import run
    from report import records
    from trial import trial

    valid = [r["index"] for r in records("checked") if r["eligible"]]
    run(valid[int(os.environ["SHARD"]) :: 12], partial(trial, strategy=improve))
