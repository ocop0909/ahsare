"""Recompute the original location and validate a local agent's one-shot reply."""

import json

from assist import compact, flips_boolean
from context import digest
from edit_protocol import Invalid
from guarded_edit import Guard
from improved import editable, locate
from localize import reproducer


def ticket(root, test, path, visible):
    state = [
        test,
        digest((root / test).read_bytes()),
        path,
        digest((root / path).read_bytes()),
        sorted(visible),
    ]
    return digest(json.dumps(state).encode())


def review(root, test, trace, assess, response):
    sample = reproducer(root, test, trace["failed"])
    ranked = locate(root, test, trace, sample)
    top = list(
        dict.fromkeys(r[0] for _, r in ranked if r[0] != test and editable(r[0]))
    )[:5]
    if not top:
        raise Invalid("no ranked source")
    path = top[0]
    before = (root / path).read_bytes()
    lines = [r[1] for _, r in ranked if r[0] == path][:80]
    rows = compact(before, {n: i for i, n in enumerate(lines)})
    if type(response) is not dict or set(response) != {"base", "edits"}:
        raise Invalid("expected base and edits")
    if response["base"] != ticket(root, test, path, rows):
        raise Invalid("stale answer")
    guard = Guard(before, rows)
    answer = {"edits": response["edits"]}
    data = guard.apply(json.dumps(answer))
    if flips_boolean(guard, answer):
        raise Invalid("boolean inversion")
    arm = {"trials": [], "path": path}
    assess(path, data, "answer", answer, arm)
    return {"top": top, "source": digest(before), "lean": arm, "wide": {}}
