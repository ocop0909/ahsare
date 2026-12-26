"""Python syntax spans and a bounded, data-only rule store. Ahsare learns and binds."""

import ast
import hashlib
import io
import json
import re
import tokenize
from pathlib import Path

from edit_protocol import Invalid, unique
from localize import ahsare

HERE = Path(__file__).parent.resolve()
PROGRAM = HERE.parents[1] / "examples/ai/learn.ahs"
SLOTS = {"$" + ch for ch in "ABCDEFGHIJLM"}
WORDS = {
    "if",
    "elif",
    "else",
    "return",
    "except",
    "while",
    "for",
    "in",
    "is",
    "not",
    "and",
    "or",
    "None",
    "True",
    "False",
    "int",
    "float",
    "str",
    "bytes",
    "bool",
    "list",
    "tuple",
    "set",
    "sorted",
    "len",
    "range",
    "min",
    "max",
    "sum",
    "any",
    "all",
    "iter",
    "type",
    "isinstance",
    "abs",
    "round",
    "enumerate",
    "zip",
    "reversed",
    "TypeError",
    "ValueError",
    "IndexError",
    "KeyError",
    "AttributeError",
    "OverflowError",
    "get",
    "keys",
    "items",
    "values",
    "lower",
    "upper",
    "strip",
    "lstrip",
    "rstrip",
    "split",
    "join",
    "copy",
    "0",
    "1",
    "2",
    "-",
    "+",
    "*",
    "/",
    "//",
    "%",
    ".",
    ",",
    ":",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    "<",
    ">",
    "<=",
    ">=",
    "==",
    "!=",
    "=",
}
MAX_RULES = 128


def digest(obj):
    return hashlib.sha256(
        json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


def tokens(text):
    if not text or len(text) > 240 or "\n" in text:
        return None
    words = []
    gaps = []
    offset = 0
    try:
        for t in tokenize.generate_tokens(io.StringIO(text).readline):
            if t.type in (tokenize.NEWLINE, tokenize.ENDMARKER):
                continue
            if t.string in WORDS:
                token = t.string
            elif (
                t.type == tokenize.NAME
                and t.string.isidentifier()
                and not t.string.startswith("__")
            ):
                token = "@" + t.string
            else:
                return None
            gap = text[offset : t.start[1]]
            if gap not in ("", " "):
                return None
            words.append(token)
            gaps.append(gap)
            offset = t.end[1]
    except (tokenize.TokenError, IndentationError):
        return None
    if not 1 <= len(words) <= 64 or words[0] in (
        "@import",
        "@from",
        "@assert",
        "@class",
        "@def",
        "@raise",
        "@del",
        "@with",
        "@global",
        "@nonlocal",
        "@async",
        "@yield",
    ):
        return None
    return words, gaps


def option(tree, n):
    scopes = [
        f
        for f in ast.walk(tree)
        if isinstance(f, ast.FunctionDef) and f.lineno < n <= f.end_lineno
    ]
    if scopes:
        fn = min(scopes, key=lambda f: f.end_lineno - f.lineno)
        if len(fn.args.kwonlyargs) == 1:
            return "@" + fn.args.kwonlyargs[0].arg
    return ""


def validate(rule):
    if (
        type(rule) != list
        or len(rule) != 3
        or not all(
            type(a) == list and 0 < len(a) <= 64 and all(type(t) == str for t in a)
            for a in rule
        )
    ):
        raise Invalid("rule shape")
    before, after, gaps = rule
    if not set(before) <= WORDS | SLOTS or not set(after) <= WORDS | (
        {"$K"} | (SLOTS & set(before))
    ):
        raise Invalid("rule vocabulary")
    if (
        len(gaps) != len(after)
        or not set(gaps) <= {"", " "}
        or gaps[0]
        or before == after
        or not set(before) & SLOTS
        and before[0] != "except"
    ):
        raise Invalid("rule format")
    if "$K" in after and not any(
        after[i : i + 3] == ["$K", "=", "$K"] for i in range(len(after))
    ):
        raise Invalid("unbound keyword")
    return digest(rule)


def learn(before, after):
    if before == after or max(len(before), len(after)) > 4 * 1024**2:
        raise Invalid("unchanged or too large")
    a, b = before.decode().splitlines(), after.decode().splitlines()
    if len(a) != len(b):
        raise Invalid("line count")
    changes = [i for i, (x, y) in enumerate(zip(a, b, strict=True)) if x != y]
    if len(changes) != 1:
        raise Invalid("one changed line required")
    i = changes[0]
    x, y = a[i], b[i]
    if x[: len(x) - len(x.lstrip())] != y[: len(y) - len(y.lstrip())]:
        raise Invalid("indent")
    src, dst = tokens(x.lstrip()), tokens(y.lstrip())
    if not src or not dst:
        raise Invalid("unsupported tokens")
    tree = ast.parse(before)
    if ast.dump(tree) == ast.dump(ast.parse(after)):
        raise Invalid("no syntax change")
    (rule,) = ahsare([["learn", src[0], dst[0], dst[1], option(tree, i + 1)]], PROGRAM)
    if not rule:
        raise Invalid("not transferable")
    validate(rule)
    return rule, i + 1


def bank(items):
    entries = {}
    for rule, source in items:
        ident = validate(rule)
        if type(source) != str or not re.fullmatch("[0-9a-f]{40}|[0-9a-f]{64}", source):
            raise Invalid("source digest")
        entries.setdefault(ident, {"id": ident, "rule": rule, "sources": set()})[
            "sources"
        ].add(source)
    if len(entries) > MAX_RULES:
        raise Invalid("too many rules")
    ordered = sorted(entries.values(), key=lambda x: (-len(x["sources"]), x["id"]))
    for e in ordered:
        e["sources"] = sorted(e["sources"])
    return {"version": 1, "entries": ordered, "digest": digest(ordered)}


def items(record):
    for e in record["entries"]:
        for source in e["sources"]:
            yield e["rule"], source


def load(path):
    with Path(path).open("rb") as f:
        raw = f.read(256 * 1024 + 1)
    if len(raw) > 256 * 1024:
        raise Invalid("bank size")
    try:
        record = json.loads(raw, object_pairs_hook=unique)
        if record != bank(items(record)) or type(record["version"]) != int:
            raise Invalid("bank mismatch")
    except (KeyError, TypeError, RecursionError) as err:
        raise Invalid("bank format") from err
    return record


def proposals(guard, focus, store, error=None, stable=(), rejected=None):
    index = {}
    for e in store["entries"]:
        index.setdefault(len(e["rule"][0]), []).append(e)
    jobs = []
    details = []
    for n in focus:
        if not guard.eligible(n):
            continue
        source = tokens(guard.lines[n - 1].lstrip())
        if not source or len(source[0]) not in index:
            continue
        rules = index[len(source[0])]
        opt = option(guard.tree, n)
        jobs.append(
            ["suggest", source[0], opt, [r["rule"] for r in rules], n in stable]
        )
        details.append((n, rules))
    results = ahsare(jobs, PROGRAM)
    for (n, rules), matches in zip(details, results, strict=True):
        # Conflicting outcomes from the same shape require human review.
        if len({s for _, s, _ in matches}) != 1:
            continue
        j, text, skip = matches[0]
        template = rules[j]["rule"]
        if (
            error is not None
            and template[0][0] == "except"
            and error.partition(":")[0] not in set(template[1]) - set(template[0])
        ):
            continue
        if not tokens(text):
            continue
        answer = {"edits": [{"line": n, "replacement": text}]}
        try:
            data = guard.apply(json.dumps(answer))
        except Invalid:
            continue
        if skip:
            if rejected is not None:
                rejected.append([n, rules[j]["id"]])
            continue
        yield "learn/" + rules[j]["id"], answer, data
