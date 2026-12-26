"""Exploratory second set of typed proposals, informed by the diagnostic categories."""

import ast
import json

from edit_protocol import Invalid
from guarded_edit import Guard
from localize import ahsare, reproducer
from search import RULES, rank


def proposals(guard, focus, error):
    candidates = []
    observed = error.partition(":")[0]
    simple = (ast.Name, ast.Attribute)

    def span(node):
        s = guard.lines[node.lineno - 1]
        return s.encode()[node.col_offset : node.end_col_offset].decode()

    def add(cost, kind, node, a, b=""):
        n = node.lineno
        if n != node.end_lineno or not guard.eligible(n):
            return
        line = guard.lines[n - 1]
        old = span(node)
        if len(line) > 240 or not old or line.count(old) != 1 or "#" in line:
            return
        candidates.append(
            (cost, focus.get(n, 100), n, [kind, line.lstrip(), old, a, b])
        )

    for node in ast.walk(guard.tree):
        if isinstance(node, ast.Try) and observed in {
            "OverflowError",
            "ValueError",
            "TypeError",
            "IndexError",
            "KeyError",
            "AttributeError",
            "OSError",
            "ZeroDivisionError",
        }:
            if not any(node.lineno <= i <= node.body[-1].end_lineno for i in focus):
                continue
            for handler in node.handlers:
                expr = handler.type
                if expr is None or expr.lineno != expr.end_lineno:
                    continue
                names = expr.elts if isinstance(expr, ast.Tuple) else [expr]
                if not all(isinstance(e, ast.Name) for e in names):
                    continue
                if observed in [e.id for e in names]:
                    continue
                add(0, "catch", expr, ", ".join(e.id for e in names), observed)
        n = getattr(node, "lineno", None)
        if n not in focus or (n != node.end_lineno and not isinstance(node, ast.If)):
            continue
        if isinstance(node, (ast.If, ast.IfExp)):
            test = node.test
            if test.lineno != test.end_lineno:
                continue
            if isinstance(test, simple):
                add(2, "present", test, span(test))
            if (
                isinstance(test, ast.UnaryOp)
                and isinstance(test.op, ast.Not)
                and isinstance(test.operand, simple)
            ):
                add(2, "missing", test, span(test.operand))
        if (
            isinstance(node, ast.BoolOp)
            and isinstance(node.op, ast.Or)
            and len(node.values) == 2
        ):
            a, b = node.values
            if isinstance(a, simple):
                add(2, "default", node, span(a), span(b))
        if (
            isinstance(node, ast.Delete)
            and len(node.targets) == 1
            and observed == "KeyError"
        ):
            t = node.targets[0]
            if (
                isinstance(t, ast.Subscript)
                and isinstance(t.value, simple)
                and not isinstance(t.slice, ast.Slice)
            ):
                add(0, "discard", node, span(t.value), span(t.slice))
        if (
            isinstance(node, ast.Subscript)
            and isinstance(node.ctx, ast.Load)
            and isinstance(node.value, simple)
            and not isinstance(node.slice, ast.Slice)
            and observed == "KeyError"
        ):
            add(1, "lookup", node, span(node.value), span(node.slice))
        if (
            isinstance(node, ast.Compare)
            and isinstance(node.left, simple)
            and len(node.ops) == 1
        ):
            rhs = node.comparators[0]
            if (
                isinstance(rhs, ast.Constant)
                and isinstance(rhs.value, str)
                and rhs.value.isalpha()
            ):
                if rhs.value.isupper() or rhs.value.islower():
                    add(
                        3,
                        "upper" if rhs.value.isupper() else "lower",
                        node.left,
                        span(node.left),
                    )
            elif isinstance(node.ops[0], (ast.In, ast.NotIn)):
                for kind in ("lower", "upper"):
                    add(5, kind, node.left, span(node.left))
    pool = sorted(candidates)[:64]
    changes = ahsare([spec for _, _, _, spec in pool], RULES.with_name("recovery.ahs"))
    for (_, _, n, spec), body in zip(pool, changes, strict=True):
        answer = {"edits": [{"line": n, "replacement": body}]}
        try:
            data = guard.apply(json.dumps(answer))
        except Invalid:
            continue
        yield spec[0], answer, data


def recover(root, test, trace, assess):
    sample = reproducer(root, test, trace["failed"])
    ranked = rank(root, trace, sample)
    out = {
        "top": list(dict.fromkeys(r[0] for _, r in ranked))[:5],
        "wide": {},
        "lean": {"trials": []},
    }
    if not ranked:
        return out
    path = out["top"][0]
    focus = {n: i for i, (_, (p, n, _)) in enumerate(ranked) if p == path}
    focus = dict(list(focus.items())[:80])
    before = (root / path).read_bytes()
    visible = set(focus)
    for node in ast.walk(ast.parse(before)):
        if isinstance(node, ast.ExceptHandler) and node.type:
            visible.add(node.type.lineno)
    guard = Guard(before, visible)
    for kind, answer, data in proposals(guard, focus, trace["error"]):
        if (
            assess(path, data, kind, answer, out["lean"])
            or len(out["lean"]["trials"]) >= 12
        ):
            break
    return out
