"""Find a production module from pytest evidence. Does not call a model or edit."""

import argparse
import hashlib
import json
import os
import re
import sys
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("test", help="Relative path to a failing pytest module")
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument(
        "--trace", type=Path, help="Read JSON produced by bench/wild/probe.py"
    )
    source.add_argument(
        "--package", help="Run the failing module offline in the wild Docker image"
    )
    args = parser.parse_args()
    root = args.checkout.resolve(strict=True)
    test = root / args.test
    if (
        not root.is_dir()
        or not test.is_file()
        or not test.resolve().is_relative_to(root)
        or not re.fullmatch(r"[\w][\w./-]*\.py", args.test)
        or ".." in test.parts
    ):
        parser.error("invalid test module")
    os.environ.setdefault("AHSARE_CLI", "ahsare")
    sys.path[1:1] = [
        str(BASE / "bench" / folder) for folder in ("wild", "live", "blind")
    ]
    from improved import locate
    from localize import reproducer
    from search import view

    if args.trace:
        trace = json.loads(args.trace.read_text())
    else:
        if not args.package.isidentifier():
            parser.error("invalid package name")
        os.environ.setdefault("RUNNER_TEMP", str(root))
        from env import check

        trace = check(root, {"repo": "local/" + args.package}, "trace", args.test)
    if trace["code"] != 1 or not trace["failed"] or trace["counts"].get("collection"):
        parser.error("expected a reproducible test failure")
    if any(n.split("::")[0] != args.test for n in trace["failed"]):
        parser.error("trace is from a different test module")
    trace["hits"] = [h for h in trace["hits"] if not (root / h[0]).is_symlink()]
    ranked = locate(
        root, args.test, trace, reproducer(root, args.test, trace["failed"])
    )
    if not ranked:
        raise SystemExit("E_NO_TARGET")
    path = ranked[0][1][0]
    target = root / path
    if not target.resolve().is_relative_to(root) or target.is_symlink():
        raise SystemExit("E_PATH")
    before = target.read_bytes()
    lines = [r[1] for _, r in ranked if r[0] == path]
    print(
        json.dumps(
            {
                "file": path,
                "sha256": hashlib.sha256(before).hexdigest(),
                "lines": lines[:10],
                "context": view(before, lines, True),
            },
            ensure_ascii=False,
        )
    )


if __name__ == "__main__":
    main()
