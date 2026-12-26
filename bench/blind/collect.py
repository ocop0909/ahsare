"""Validate all ten shard outputs and order by the frozen manifest."""

import json
import sys
from pathlib import Path

from report import index, inputs, load


def collect(folder, extra, filename="result.jsonl"):
    cases = inputs()[10:] if extra else inputs()[:10]
    if extra == "transfer":
        cases = json.loads(Path(__file__).with_name("transfer.json").read_text())
    rows = []
    for i in range(5):
        ids = [c["fix"] for c in cases[i::5]]
        rows.extend(index(load(Path(folder) / str(i) / filename), ids).values())
    by_id = {r["id"]: r for r in rows}
    return [by_id[c["fix"]] for c in cases]


if __name__ == "__main__":
    if sys.argv[1] == "transfer":
        records = collect(sys.argv[2], "transfer", sys.argv[3])
    else:
        records = collect(sys.argv[1], False) + collect(sys.argv[2], True)
    for record in records:
        print(json.dumps(record))
