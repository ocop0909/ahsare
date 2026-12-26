"""Turn line-addressed JSON into an Ahsare edit, without writing the source."""

import argparse
import ast
import hashlib
import io
import json
import os
import subprocess
import sys
import tokenize
from pathlib import Path

RULES = Path(__file__).resolve().parents[1] / "examples/ai/guarded_edit.ahs"
LIMIT = 32768


class Invalid(ValueError):
    """Short machine-facing retry reason."""


def run_ahsare(batch):
    if not batch:
        return []
    p = subprocess.run(
        [
            os.environ.get("AHSARE_CLI", "ahsare"),
            "run",
            "--interp",
            "--all-checks",
            "--no-return-value",
            RULES,
        ],
        input=b"".join(
            json.dumps(r, ensure_ascii=False).encode() + b"\n" for r in batch
        ),
        capture_output=True,
        check=True,
        timeout=60,
    )
    values = [json.loads(line) for line in p.stdout.splitlines()]
    if len(values) != len(batch):
        raise RuntimeError("rule output count")
    return values


def prefix(s):
    return s[: len(s) - len(s.lstrip(" \t"))]


def parse_answer(raw):
    def unique(pairs):
        if len(dict(pairs)) != len(pairs):
            raise Invalid("duplicate key")
        return dict(pairs)

    if len(raw) > LIMIT:
        raise Invalid("size")
    try:
        obj = json.loads(raw, object_pairs_hook=unique)
    except (json.JSONDecodeError, RecursionError, UnicodeError) as e:
        raise Invalid("json") from e
    if type(obj) is not dict or set(obj) != {"edits"}:
        raise Invalid("shape")
    edits = obj["edits"]
    if type(edits) is not list or not 1 <= len(edits) <= 5:
        raise Invalid("count")
    return edits


def block(original, value):
    if (
        type(value) is not str
        or len(value) > 1200
        or any(c in value for c in "\r\x00\f")
    ):
        raise Invalid("body")
    try:
        value.encode()
    except UnicodeError as e:
        raise Invalid("encoding") from e
    rows = value.rstrip("\n").split("\n")
    if len(rows) > 32 or not rows[0].strip():
        raise Invalid("empty or long")
    initial = prefix(rows[0])
    parts = []
    for row in rows:
        indent = prefix(row)
        if row.strip() and not indent.startswith(initial):
            raise Invalid("dedent")
        parts.append([indent[len(initial) :], row[len(indent) :]])
    return ["align", prefix(original), parts]


def syntax(data):
    try:
        tree = ast.parse(data)
        compile(tree, "<proposal>", "exec", dont_inherit=True)
        return tree
    except SyntaxError as e:
        code = "indent" if isinstance(e, IndentationError) else "syntax"
        raise Invalid(f"{code}@{e.lineno}") from e
    except (ValueError, OverflowError, RecursionError) as e:
        raise Invalid("syntax") from e


def spans(line):
    try:
        tokens = list(tokenize.generate_tokens(io.StringIO(line).readline))
    except (tokenize.TokenError, IndentationError):
        return []
    return [
        [t.start[1], t.end[1]]
        for t in tokens
        if t.type in (tokenize.OP, tokenize.NAME, tokenize.NUMBER)
    ]


class Guard:
    def __init__(self, before, visible):
        if len(before) > 4 * 1024 * 1024:
            raise Invalid("file size")
        self.before = before
        self.end = "\r\n" if b"\r\n" in before else "\n"
        self.lines = before.decode().split(self.end)
        if any("\r" in s or "\n" in s for s in self.lines):
            raise Invalid("mixed endings")
        self.tree = syntax(before)
        self.visible = set(visible)
        self.seen = set()
        self.answers = set()
        # Never rewrite the indentation of the body of a multiline string.
        self.strings = set()
        for item in tokenize.tokenize(io.BytesIO(before).readline):
            if item.type == tokenize.STRING and item.start[0] != item.end[0]:
                self.strings.update(range(item.start[0], item.end[0] + 1))

    def eligible(self, n):
        return (
            type(n) is int
            and n in self.visible
            and 1 <= n <= len(self.lines)
            and n not in self.strings
            and bool(self.lines[n - 1].strip())
            and not self.lines[n - 1].lstrip().startswith("#")
        )

    def validate(self, changes):
        rows = self.lines.copy()
        for n, body in changes.items():
            rows[n - 1] = self.end.join(body)
        data = self.end.join(rows).encode()
        key = hashlib.sha256(data).digest()
        if key in self.seen:
            raise Invalid("repeated patch")
        self.seen.add(key)
        if data == self.before:
            raise Invalid("unchanged")
        tree = syntax(data)
        if ast.dump(tree) == ast.dump(self.tree):
            raise Invalid("no semantic change")
        if len(data) > 4 * 1024 * 1024:
            raise Invalid("file size")
        return data

    def apply(self, raw):
        edits = parse_answer(raw)
        key = json.dumps(edits, sort_keys=True)
        if key in self.answers:
            raise Invalid("repeated proposal")
        self.answers.add(key)
        requests = {}
        for edit in edits:
            if type(edit) is not dict or set(edit) != {"line", "replacement"}:
                raise Invalid("edit")
            n = edit["line"]
            if not self.eligible(n):
                raise Invalid("unknown line")
            if n in requests:
                raise Invalid("duplicate line")
            requests[n] = block(self.lines[n - 1], edit["replacement"])
        if max(requests) - min(requests) >= 32:
            raise Invalid("span")
        aligned = run_ahsare(list(requests.values()))
        return self.validate(dict(zip(requests, aligned, strict=True)))

    def variants(self, limit=32):
        numbers = [
            n
            for n in sorted(self.visible)
            if self.eligible(n) and len(self.lines[n - 1]) <= 240
        ][:160]
        requests = [
            ["variants", self.lines[n - 1], spans(self.lines[n - 1])] for n in numbers
        ]
        groups = run_ahsare(requests)
        pool = sorted(
            (cost, n, body)
            for n, group in zip(numbers, groups, strict=True)
            for cost, body in group
        )
        for _, n, body in pool[:256]:
            if limit <= 0:
                return
            try:
                data = self.validate({n: [body]})
            except Invalid:
                continue
            yield n, body, data
            limit -= 1


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("file", type=Path)
    parser.add_argument("--sha256", help="Require this original file digest")
    args = parser.parse_args()
    before = args.file.read_bytes()
    if args.sha256 and hashlib.sha256(before).hexdigest() != args.sha256:
        raise Invalid("stale")
    guard = Guard(before, range(1, before.count(b"\n") + 2))
    data = guard.apply(sys.stdin.buffer.read(LIMIT + 1))
    if args.file.read_bytes() != before:
        raise Invalid("stale")
    packed = subprocess.run(
        [os.environ.get("AHSARE_CLI", "ahsare"), "edit", "--pack", str(args.file)],
        input=data,
        capture_output=True,
        check=False,
        timeout=30,
    )
    if packed.returncode:
        raise Invalid("pack")
    if args.file.read_bytes() != before:
        raise Invalid("stale")
    sys.stdout.buffer.write(packed.stdout)


if __name__ == "__main__":
    try:
        main()
    except Invalid as err:
        sys.exit(f"E_EDIT {err}")
