"""Rescue strategy. The runner explicitly opts into one compact model request."""

import ast
import json

from context import digest
from edit_protocol import Invalid, reply, request
from guarded_edit import Guard
from ideas import ideas
from improved import editable, locate
from localize import reproducer
from recovery import proposals as recoveries
from search import proposals, view


def flips_boolean(guard, answer):
    for edit in answer["edits"]:
        old = guard.lines[edit["line"] - 1].strip()
        new = edit["replacement"].strip()
        if {old, new} == {"return False", "return True"}:
            return True
    return False


def compact(before, focus):
    lines = view(before, list(focus), True)
    room = 510
    kept = {}
    for n in sorted(lines, key=lambda i: (focus.get(i, 100), i)):
        width = len(str(n)) + len(lines[n]) + 2
        if width <= room:
            kept[n] = lines[n]
            room -= width
    return dict(sorted(kept.items()))


def options(guard, ranked, focus, error, sample, extra):
    if extra:
        from recipes import recipes

        yield from recipes(guard, focus)
        if extra == "only":
            return
    for node in ast.walk(guard.tree):
        if isinstance(node, ast.ExceptHandler) and node.type:
            guard.visible.add(node.type.lineno)
    yield from ideas(guard, focus, error, sample)
    yield from recoveries(guard, focus, error)
    guard.visible = set(view(guard.before, list(focus), True))
    yield from proposals(guard, ranked)


def assist(root, test, trace, assess, model=None, extra=None, library=None):
    sample = reproducer(root, test, trace["failed"])
    ranked = locate(root, test, trace, sample)
    top = list(
        dict.fromkeys(r[0] for _, r in ranked if r[0] != test and editable(r[0]))
    )[:5]
    arm = {"trials": [], "blocked": 0}
    out = {"top": top, "wide": {}, "lean": arm}
    if not top:
        return out
    seen = set()
    files = []
    for path in top[:2]:
        rows = [r for r in ranked if r[1][0] == path]
        focus = {r[1]: i for i, (_, r) in enumerate(rows[:80])}
        guard = Guard((root / path).read_bytes(), focus)
        files.append(
            (
                path,
                guard,
                focus,
                options(guard, rows, focus, trace["error"], sample, extra),
            )
        )
    path, guard, focus, _ = files[0]
    out.update(source=digest(guard.before), lines=list(focus)[:10])

    def submit(path, guard, kind, answer, data):
        h = digest(data)
        if h in seen or flips_boolean(guard, answer):
            arm["blocked"] += 1
            return False
        seen.add(h)
        ok = assess(path, data, kind, answer, arm)
        arm["trials"][-1]["path"] = path
        if ok:
            out["source"] = digest(guard.before)
            arm.update(path=path, visible=sorted(guard.visible))
        return ok

    if library:
        from memory import proposals as learned

        # Transfer at most four edits, inside the original sixteen-attempt cap.
        inactive = {tuple(row) for row in trace.get("sameIf", [])}
        for file, g, locations, _ in files:
            pool = dict(locations)
            for block in ast.walk(g.tree):
                if isinstance(block, ast.Try) and any(
                    block.lineno <= n <= block.body[-1].end_lineno for n in locations
                ):
                    for handler in block.handlers:
                        if handler.type:
                            pool[handler.lineno] = len(pool)
            old_visible = g.visible
            g.visible = set(pool)
            rejected = []
            for candidate in learned(
                g,
                pool,
                library,
                error=trace["error"],
                stable={n for path, n in inactive if path == file},
                rejected=rejected,
            ):
                if submit(file, g, *candidate):
                    if rejected:
                        arm.setdefault("filtered", []).extend(
                            [[file, *row] for row in rejected]
                        )
                    return out
                if len(arm["trials"]) >= 4:
                    break
            if rejected:
                arm.setdefault("filtered", []).extend(
                    [[file, *row] for row in rejected]
                )
            g.visible = old_visible
            if len(arm["trials"]) >= 4:
                break

    # Reserve four slots for a second file. Return unused slots to the first.
    for index, limit in [(0, 12), (1, 16), (0, 16)]:
        if index >= len(files):
            continue
        file, g, _, stream = files[index]
        while len(arm["trials"]) < limit:
            option = next(stream, None)
            if option is None:
                break
            if submit(file, g, *option):
                return out
    if extra == "only":
        return out
    rows = compact(guard.before, focus)
    guard.visible = set(rows)
    arm["visible"] = list(rows)
    body = (
        sample[:300]
        + "\n"
        + trace["error"][:140]
        + "\n"
        + path
        + "\n"
        + "".join(f"{n}|{s}\n" for n, s in rows.items())
    )
    try:
        msgs, schema = request(guard, body)
        if model is None:
            out["handoff"] = {"messages": msgs, "schema": schema}
            return out
        raw, cost = model(msgs, schema, 128)
        arm["model"] = dict(cost, prompt=digest(body.encode()))
        data = reply(guard, raw, False)
        count = len(arm["trials"])
        submit(path, guard, "model", json.loads(raw), data)
        if count == len(arm["trials"]):
            arm["rejected"] = "blocked"
    except Invalid as err:
        arm["rejected"] = str(err)
    return out


if __name__ == "__main__":
    from functools import partial

    from batch import HERE, batch
    from model import infer
    from preserve import preserve
    from trial import trial

    batch(
        json.loads((HERE / "selected.json").read_text()),
        partial(trial, strategy=partial(assist, model=infer), preserve=preserve),
    )
