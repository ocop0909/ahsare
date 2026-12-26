"""Validate all ten shard outputs and order by the frozen manifest."""

import json
import sys
from pathlib import Path

from report import index, inputs, load


def collect(folder, extra):
    cases = inputs()[10:] if extra else inputs()[:10]
    rows = []
    for i in range(5):
        ids = [c["fix"] for c in cases[i::5]]
        rows.extend(index(load(Path(folder) / str(i) / "result.jsonl"), ids).values())
    by_id = {r["id"]: r for r in rows}
    return [by_id[c["fix"]] for c in cases]


if __name__ == "__main__":
    for record in collect(sys.argv[1], False) + collect(sys.argv[2], True):
        print(json.dumps(record))
