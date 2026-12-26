"""Manage local, explicitly requested rule changes. Store only shapes and digests."""

import json
import os
import re
import tempfile
from pathlib import Path

from assist import flips_boolean
from edit_protocol import Invalid
from guarded_edit import Guard
from improved import editable
from memory import bank, digest, items, learn, load, proposals, validate


def update(path, change):
    import fcntl

    path = Path(path)
    if (
        path.is_symlink()
        or path.suffix != ".json"
        or path.exists()
        and not path.is_file()
    ):
        raise Invalid("bank path")
    # Serialize writers even when creating a brand new bank.
    fd = os.open(path.parent, os.O_RDONLY | os.O_DIRECTORY)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX)
        current = load(path) if path.exists() else bank([])
        new = change(current)
        if current == new:
            return new
        raw = (json.dumps(new, sort_keys=True, indent=2) + "\n").encode()
        if len(raw) > 256 * 1024:
            raise Invalid("bank size")
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
            temp = Path(out.name)
            try:
                out.write(raw)
                out.flush()
                os.fsync(out.fileno())
                os.replace(temp, path)
                os.fsync(fd)
            finally:
                temp.unlink(missing_ok=True)
        return new
    finally:
        os.close(fd)


def forget(path, ident):
    def remove(current):
        pairs = [(rule, src) for rule, src in items(current) if validate(rule) != ident]
        result = bank(pairs)
        if result == current:
            raise Invalid("unknown rule")
        return result

    return update(path, remove)


def derive(before, after):
    rule, n = learn(before, after)
    source = digest([before.hex(), after.hex()])
    single = bank([(rule, source)])
    g = Guard(before, [n])
    variants = list(proposals(g, [n], single))
    if (
        len(variants) != 1
        or variants[0][-1] != after
        or flips_boolean(g, variants[0][1])
    ):
        raise Invalid("round trip")
    return rule, source, variants[0][1]


def remember(path, before, after):
    rule, source, _ = derive(before, after)

    def add(current):
        for existing, _ in items(current):
            if existing[0] == rule[0] and existing != rule:
                raise Invalid("conflicting correction")
        return bank([*items(current), (rule, source)])

    saved = update(path, add)
    return {
        "rule": validate(rule),
        "rules": len(saved["entries"]),
        "digest": saved["digest"],
    }


def demonstrate(root, test, trace, assess, example):
    path, fixed = example
    if (
        not re.fullmatch(r"[\w./-]+\.py", path)
        or not editable(path)
        or not (root / path).is_file()
        or path == test
    ):
        raise Invalid("source path")
    before = (root / path).read_bytes()
    with Path(fixed).open("rb") as f:
        after = f.read(4 * 1024**2 + 1)
    _, _, answer = derive(before, after)
    arm = {"trials": [], "path": path}
    assess(path, after, "example", answer, arm)
    from context import digest as checksum

    return {"top": [path], "source": checksum(before), "wide": {}, "lean": arm}


def display(library):
    return [
        {
            "id": e["id"],
            "pattern": " ".join(e["rule"][0]),
            "replacement": " ".join(e["rule"][1]),
            "examples": len(e["sources"]),
        }
        for e in library["entries"]
    ]
