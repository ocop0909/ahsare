"""Follow-up only. Structural guards choose production spans for Ahsare edits."""

import ast
import json

from edit_protocol import Invalid
from localize import ahsare
from search import RULES


def recipes(guard, focus):
    pool = []

    def add(kind, node, a, b=""):
        n = node.lineno
        if n not in focus or n != node.end_lineno or not guard.eligible(n):
            return
        line = guard.lines[n - 1]
        old = line.encode()[node.col_offset : node.end_col_offset].decode()
        if len(line) <= 240 and "#" not in line and line.count(old) == 1:
            pool.append((focus[n], n, [kind, line.lstrip(), old, a, b]))

    for node in ast.walk(guard.tree):
        if isinstance(node, ast.If) and isinstance(node.test, ast.Call):
            call = node.test
            fn = call.func
            args = call.args
            if (
                isinstance(fn, ast.Attribute)
                and fn.attr == "get"
                and isinstance(fn.value, (ast.Name, ast.Attribute))
                and len(args) == 1
                and isinstance(args[0], ast.Name)
                and not call.keywords
                # Both the read and a write must reference the very same slot.
                and any(
                    isinstance(s, ast.Subscript)
                    and isinstance(s.ctx, ast.Store)
                    and ast.dump(s.value) == ast.dump(fn.value)
                    and ast.dump(s.slice) == ast.dump(args[0])
                    for s in ast.walk(node)
                )
            ):
                add("exists", call, args[0].id, ast.unparse(fn.value))
            if (
                isinstance(fn, ast.Name)
                and fn.id == "isinstance"
                and len(args) == 2
                and all(isinstance(x, ast.Name) for x in args)
            ):
                for stmt in node.body:
                    if (
                        not isinstance(stmt, ast.Assign)
                        or len(stmt.targets) != 1
                        or not isinstance(stmt.targets[0], ast.Name)
                        or stmt.targets[0].id != args[0].id
                    ):
                        continue
                    sub = stmt.value
                    if (
                        isinstance(sub, ast.Call)
                        and isinstance(sub.func, ast.Attribute)
                        and not sub.args
                        and not sub.keywords
                        and ast.dump(sub.func.value) == ast.dump(args[1])
                    ):
                        add("bound", sub, args[0].id, sub.func.attr)
        if isinstance(node, ast.FunctionDef) and node.args.kwonlyargs:
            for stmt in node.body:
                if not isinstance(stmt, ast.If):
                    continue
                for ret in stmt.body:
                    if not (
                        isinstance(ret, ast.Return)
                        and isinstance(ret.value, ast.Call)
                        and isinstance(ret.value.func, ast.Call)
                    ):
                        continue
                    inner = ret.value.func
                    if (
                        isinstance(inner.func, ast.Name)
                        and inner.func.id == node.name
                        and not inner.args
                        and not inner.keywords
                    ):
                        for arg in node.args.kwonlyargs:
                            add("keyword", inner, node.name, arg.arg)
        if isinstance(node, ast.Call):
            names = {a.id for a in node.args if isinstance(a, ast.Name)}
            for arg in node.args:
                if (
                    isinstance(arg, ast.IfExp)
                    and isinstance(arg.body, ast.Name)
                    and isinstance(arg.orelse, ast.Name)
                ):
                    x, y = arg.body.id, arg.orelse.id
                    if (x in names) != (y in names):
                        add("distinct", arg, y if x in names else x)
                if (
                    isinstance(arg, ast.BoolOp)
                    and isinstance(arg.op, ast.Or)
                    and len(arg.values) == 2
                ):
                    first, last = arg.values
                    if (
                        isinstance(first, ast.Name)
                        and isinstance(last, (ast.Tuple, ast.List))
                        and not last.elts
                    ):
                        add("direct", arg, first.id)
    pool = sorted(pool)[:32]
    bodies = ahsare([spec for _, _, spec in pool], RULES.with_name("recipes.ahs"))
    for (_, n, spec), body in zip(pool, bodies, strict=True):
        answer = {"edits": [{"line": n, "replacement": body}]}
        try:
            data = guard.apply(json.dumps(answer))
        except Invalid:
            continue
        yield spec[0], answer, data
