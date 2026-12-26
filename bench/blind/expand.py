"""Exploratory test-informed follow-up. No model or Git access during search."""

import ast
import os
import re

from localize import PROGRAM, ahsare, rank, reproducer
from runner import check, checkout, digest, grade, run
from solve import patch, try_one


def exception_pairs(text, actual, errors):
    """Allow a new attribute only on the same module imported by the source."""
    aliases = {
        n.asname or n.name.split(".")[0]
        for stmt in ast.parse(text).body
        if isinstance(stmt, ast.Import)
        for n in stmt.names
    }
    pairs = []
    for expected in errors:
        if expected == actual or not re.fullmatch(
            r"(?:[a-zA-Z]\w*\.)?[A-Z]\w*", expected
        ):
            continue
        module, _, _ = expected.rpartition(".")
        if module and module in aliases and actual.startswith(module + "."):
            pairs.append([actual, expected])
    return pairs


def options(root, trace, example, include_aliases=False):
    rows = rank(root, trace, example)
    files = {}
    errors = re.findall(r"\braises\(\s*([\w.]+)", example)
    exception_only = os.environ.get("BLIND_EXCEPTION") == "1"
    if exception_only and not errors:
        return [], []
    lookup = {(p, n) for _, (p, n, _) in rows}
    for path, line, fail, ok, order in trace:
        if (
            not re.fullmatch(
                r"(?:networkx|src|packaging|more_itertools)/(?:\w+/)*\w+\.py",
                path,
            )
            or "/tests/" in path
        ):
            continue
        if path not in files:
            text = (root / path).read_text()
            tree = ast.parse(text)
            funcs = [f for f in ast.walk(tree) if isinstance(f, ast.FunctionDef)]
            files[path] = (text.splitlines(), funcs)
        lines, _ = files[path]
        body = lines[line - 1]
        if (
            (path, line) not in lookup
            and body.lstrip().startswith("raise ")
            and len(body) < 240
        ):
            rows.append((250, (path, line, body)))
    inputs = []
    indexes = []
    pool = []
    for i, (score, (path, line, body)) in enumerate(rows):
        if len(inputs) >= 600:
            break
        lines, funcs = files[path]
        func = next((f for f in funcs if f.lineno <= line <= f.end_lineno), None)
        args = (
            []
            if func is None
            else [x.arg for x in func.args.args + func.args.kwonlyargs]
        )
        pairs = []
        raised = re.match(r"\s*raise\s+([\w.]+)", body)
        if exception_only:
            if raised:
                pairs = exception_pairs("\n".join(lines), raised[1], errors)
                if pairs:
                    inputs.append([body, [], pairs])
                    indexes.append(i)
            continue
        if raised:
            if include_aliases:
                pairs.extend(exception_pairs("\n".join(lines), raised[1], errors))
            for e in errors:
                if e != raised[1] and e in "\n".join(lines):
                    pairs.append([raised[1], e])
        inputs.append([body, args, pairs])
        indexes.append(i)

        def add(cost, new, body=body, score=score, i=i):
            if new != body:
                pool.append((cost, -score, i, new))

        # Attribute presence does not imply a usable protocol method.
        for m in re.finditer(r'hasattr\((\w+),\s*([\'"]\w+[\'"])\)', body):
            attr = f"getattr({m[1]}, {m[2]}, None)"
            for new in (attr + " is not None", "callable(" + attr + ")", attr):
                add(3, body.replace(m[0], new))
        for m in re.finditer(r'(\w+)\s*=\s*([\'"])(\w+)\2', body):
            if m[1] in args:
                add(2, body.replace(m[0], m[1] + "=" + m[1]))
        # Prefer length to the representation of an iterable when printing dimensions.
        if any(s in body for s in [".format(", 'f"', "f'", " % "]):
            for offset in ("", "[1]"):
                new = body
                for a in args:
                    new = re.sub(
                        r"\b" + re.escape(a) + r"(?:\[0\])?(?=[,})])",
                        f"len({a}{offset})",
                        new,
                    )
                add(6, new)
        # Also inspect regex literals referred to from a failing expression.
        if ".match(" in body or ".fullmatch(" in body:
            for name in re.findall(r"(\w+)\.(?:full)?match\(", body):
                for no, other in enumerate(lines, 1):
                    if (
                        re.match(r"^" + re.escape(name) + r"\s*=", other)
                        and "$" in other
                    ):
                        pool.append((4, -score, len(rows), other.replace("$", r"\Z")))
                        rows.append((score, (path, no, other)))
    answer = ahsare(inputs, PROGRAM.with_name("repair_context.ahs"))
    for i, changes in zip(indexes, answer, strict=True):
        for cost, new in changes:
            if exception_only and cost != 0:
                continue
            if new != rows[i][1][2]:
                pool.append((cost, -rows[i][0], i, new))
    return rows, list(dict.fromkeys((i, new) for cost, _, i, new in sorted(pool)))


def explore(case, root):
    checkout(case, root)
    test = case["test"]
    old = check(root, "trace", test)
    trace = old.pop("hits", [])
    report = {"id": case["fix"], "before": old, "attempts": []}
    if not (old["code"] == 1 and old["counts"].get("failed") and trace):
        return {**report, "excluded": "no reproducible failure"}
    example = reproducer(root, test, old["failed"])
    ranked, pool = options(root, trace, example)
    for i, new in pool[:40]:
        row = {}
        row["result"] = try_one(root, test, old["failed"], ranked, i, new, row, True)
        report["attempts"].append(row)
        if row["result"] != "selected":
            continue
        path, no, _ = ranked[i][1]
        updated = patch(root, path, no, new)
        (root / path).write_bytes(updated)
        suite = check(
            root, "suite", "tests" if test.startswith("tests/") else "networkx"
        )
        expected, gold = grade(case, root)
        report.update(
            file=path == expected,
            exact=path == expected and updated == gold,
            suite=suite,
            reference=digest(gold),
        )
        break
    return report


if __name__ == "__main__":
    run(explore)
