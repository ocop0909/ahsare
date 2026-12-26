"""Generate bounded proposals for review. These rules were added after the trial."""

import ast
import json
from collections import defaultdict

from edit_protocol import Invalid


def arguments(fn):
    return [*fn.args.posonlyargs, *fn.args.args, *fn.args.kwonlyargs]


def sites(guard):
    functions = {f.name: f for f in guard.tree.body if isinstance(f, ast.FunctionDef)}
    for fn in ast.walk(guard.tree):
        if not isinstance(fn, ast.FunctionDef):
            continue
        if not any(fn.lineno <= n <= fn.end_lineno for n in guard.visible):
            continue
        # Stay inside this scope, even if a nested function is visible.
        parents = {}
        todo = [fn]
        while todo:
            parent = todo.pop()
            for node in ast.iter_child_nodes(parent):
                if isinstance(
                    node,
                    (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef, ast.Lambda),
                ):
                    continue
                parents[node] = parent
                todo.append(node)
        params = {a.arg for a in arguments(fn)}
        names = {node.id for node in parents if isinstance(node, ast.Name)} | params
        for call, owner in parents.items():
            if (
                not isinstance(call, ast.Call)
                or call.keywords
                or not call.args
                and not isinstance(call.func, ast.Attribute)
            ):
                continue
            if call.lineno != call.end_lineno or not guard.eligible(call.lineno):
                continue
            line = guard.lines[call.lineno - 1]
            raw = line.encode()[call.col_offset : call.end_col_offset].decode()
            if len(line) > 240 or line.count(raw) != 1 or "#" in line:
                continue
            fnref = call.func
            args = call.args
            if isinstance(fnref, ast.Name):
                callee = functions.get(fnref.id)
                if (
                    callee
                    and not raw[:-1].rstrip().endswith(",")
                    and not any(isinstance(a, ast.Starred) for a in args)
                ):
                    formal = [*callee.args.posonlyargs, *callee.args.args]
                    optional = formal[len(formal) - len(callee.args.defaults) :]
                    for option in optional:
                        if (
                            option in callee.args.args
                            and option in formal[len(args) :]
                            and option.arg in params
                        ):
                            yield (
                                fn,
                                call.lineno,
                                ["forward", line.lstrip(), raw, "", option.arg],
                            )
                if (
                    fnref.id in ("set", "frozenset")
                    and len(args) == 1
                    and isinstance(args[0], ast.Name)
                    and isinstance(owner, ast.Assign)
                    and len(owner.targets) == 1
                    and isinstance(owner.targets[0], ast.Name)
                ):
                    target = owner.targets[0].id
                    if any(
                        isinstance(x, ast.Compare)
                        and x.lineno > call.lineno
                        and any(
                            isinstance(op, (ast.In, ast.NotIn))
                            and isinstance(item, ast.Name)
                            and item.id == target
                            for op, item in zip(x.ops, x.comparators)
                        )
                        for x in ast.walk(fn)
                    ):
                        yield (
                            fn,
                            call.lineno,
                            ["membership", line.lstrip(), raw, args[0].id, ""],
                        )
            if not isinstance(fnref, ast.Attribute) or not isinstance(
                fnref.value, ast.Name
            ):
                continue
            obj = fnref.value.id
            if fnref.attr == "isdecimal" and not args:
                cond = parents.get(owner) if isinstance(owner, ast.BoolOp) else owner
                if isinstance(cond, ast.If) and any(
                    isinstance(x, ast.Call)
                    and isinstance(x.func, ast.Name)
                    and x.func.id == "int"
                    and x.args
                    and isinstance(x.args[0], ast.Name)
                    and x.args[0].id == obj
                    for x in ast.walk(cond)
                ):
                    yield fn, call.lineno, ["signed", line.lstrip(), raw, obj, ""]
            if (
                fnref.attr == "lstrip"
                and len(args) == 1
                and isinstance(args[0], ast.Name)
                and isinstance(owner, ast.Attribute)
                and owner.attr == "split"
                and "_prefix_pos" not in names
            ):
                split = parents.get(owner)
                assignment = parents.get(split)
                if (
                    isinstance(split, ast.Call)
                    and len(split.args) == 1
                    and isinstance(split.args[0], ast.Name)
                    and split.args[0].id == args[0].id
                    and isinstance(assignment, ast.Assign)
                    and assignment.value is split
                    and assignment.lineno == assignment.end_lineno
                    and assignment.col_offset == len(line) - len(line.lstrip())
                    and ";" not in line
                ):
                    yield (
                        fn,
                        call.lineno,
                        ["prefix", line.lstrip(), raw, obj, args[0].id],
                    )


def patterns(guard, run_ahsare):
    groups = defaultdict(list)
    for fn, n, spec in sites(guard):
        groups[(fn.lineno, spec[0], 0 if spec[0] == "signed" else n)].append((n, spec))
        if len(groups) >= 24:
            break
    for (_, kind, _), group in groups.items():
        if len(group) > 5:
            continue
        bodies = run_ahsare([["structural", *spec] for n, spec in group])
        answer = {
            "edits": [
                {"line": n, "replacement": body}
                for (n, _), body in zip(group, bodies, strict=True)
            ]
        }
        try:
            data = guard.apply(json.dumps(answer))
        except Invalid:
            continue
        yield kind, answer, data
