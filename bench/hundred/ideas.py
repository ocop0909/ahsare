"""Small production-only AST proposals. Diagnostics choose classes, never literals."""

import ast
import json
import re

from edit_protocol import Invalid
from localize import ahsare
from search import RULES


def ideas(guard, focus, error, sample):
    pool = []
    hints = (sample + " " + error).lower()
    none = "none" in hints
    iterable = re.search(r"generator|iterator|iter\(|\bfor .+ in |map\(|zip\(", hints)
    mutation = re.search(r"\b(?:mutat\w*|unchanged|original|copy|inplace)\b", hints)
    boolean = re.search(r"\b(?:false|true|bool)\b", hints)

    def offer(priority, kind, node, name="", other="", insert=False):
        n = node.lineno
        if not guard.eligible(n) or (node.end_lineno != n and not insert):
            return
        line = guard.lines[n - 1]
        if len(line) > 200 or "#" in line:
            return
        old = (
            line.encode()[node.col_offset : node.end_col_offset].decode()
            if not insert
            else ""
        )
        if insert:
            if node.col_offset != len(line) - len(line.lstrip()) or ";" in line:
                return
        elif not old or line.count(old) != 1:
            return
        pool.append((priority, focus[n], n, [kind, line.lstrip(), old, name, other]))

    for node in ast.walk(guard.tree):
        if isinstance(node, ast.FunctionDef):
            body = (
                node.body[1:]
                if ast.get_docstring(node, clean=False) is not None
                else node.body
            )
            if not body or body[0].lineno not in focus:
                continue
            args = {a.arg for a in [*node.args.posonlyargs, *node.args.args]} - {
                "self",
                "cls",
            }
            for arg in sorted(args):
                refs = [
                    x
                    for x in ast.walk(node)
                    if isinstance(x, ast.Name)
                    and x.id == arg
                    and isinstance(x.ctx, ast.Load)
                ]
                if not refs:
                    continue
                indexed = any(
                    isinstance(x, ast.Subscript)
                    and x.value in refs
                    or isinstance(x, ast.Call)
                    and isinstance(x.func, ast.Name)
                    and x.func.id == "len"
                    and x.args
                    and x.args[0] in refs
                    for x in ast.walk(node)
                )
                if (iterable or ("TypeError" in error and indexed)) and (
                    len(refs) > 1 or indexed
                ):
                    offer(0, "materialize", body[0], arg, insert=True)
                if mutation and any(
                    isinstance(x, ast.Attribute)
                    and x.value in refs
                    and x.attr
                    in (
                        "pop",
                        "extend",
                        "sort",
                        "append",
                        "update",
                        "remove",
                        "reverse",
                        "clear",
                        "insert",
                    )
                    for x in ast.walk(node)
                ):
                    offer(0, "copy", body[0], arg, insert=True)
                if none and "NoneType" in error and len(args) == 1:
                    offer(1, "none", body[0], arg, insert=True)
        if getattr(node, "lineno", None) not in focus:
            continue
        if (
            isinstance(node, ast.Subscript)
            and isinstance(node.value, ast.Name)
            and isinstance(node.slice, ast.Slice)
        ):
            if none and "NoneType" in error:
                offer(1, "slice", node.value)
            for x in (node.slice.lower, node.slice.upper):
                if isinstance(x, ast.Name):
                    offer(3, "clamp", x)
        if (
            isinstance(node, ast.Compare)
            and len(node.ops) == 1
            and isinstance(node.ops[0], ast.Eq)
            and isinstance(node.left, ast.Name)
            and isinstance(node.comparators[0], ast.Name)
            and boolean
        ):
            offer(2, "strict", node, node.left.id, node.comparators[0].id)
        if isinstance(node, ast.Call):
            f = node.func
            if (
                isinstance(f, ast.Name)
                and f.id == "isinstance"
                and len(node.args) == 2
                and isinstance(node.args[0], ast.Name)
                and any(
                    isinstance(n, ast.Name) and n.id == "int"
                    for n in ast.walk(node.args[1])
                )
            ):
                offer(0 if boolean else 2, "nonbool", node, node.args[0].id)
            if isinstance(f, ast.Attribute) and isinstance(f.value, ast.Name):
                if f.attr == "strip" and not node.args and not node.keywords:
                    for side in ("rstrip", "lstrip"):
                        offer(2, side, node, f.value.id)
                if (
                    f.value.id == "re"
                    and f.attr
                    in ("search", "match", "split", "sub", "compile", "findall")
                    and node.args
                    and isinstance(node.args[0], ast.Name)
                ):
                    offer(2, "literal", node.args[0])
                if (
                    "TypeError" in error
                    and "str" in error
                    and f.attr
                    in ("replace", "startswith", "endswith", "split", "find", "count")
                ):
                    for arg in node.args[:1]:
                        if isinstance(arg, ast.Name):
                            offer(1, "text", arg)
    pool = sorted(pool)[:32]
    bodies = ahsare([spec for *_, spec in pool], RULES.with_name("rescue.ahs"))
    for (_, _, n, spec), body in zip(pool, bodies, strict=True):
        answer = {"edits": [{"line": n, "replacement": body}]}
        try:
            data = guard.apply(json.dumps(answer))
        except Invalid:
            continue
        yield spec[0], answer, data
