"""Combine the five downloaded trial artifacts without dropping failed attempts."""

import json
import sys
from pathlib import Path

if __name__ == "__main__":
    if len(sys.argv) != 6:
        raise SystemExit("Pass five paired.jsonl paths in shard order (0 to 4)")
    rows = []
    for shard, path in enumerate(sys.argv[1:]):
        items = [json.loads(line) for line in Path(path).read_text().splitlines()]
        if [r["index"] for r in items] != list(range(shard, 17, 5)):
            raise SystemExit(f"Wrong or incomplete shard {shard}")
        rows.extend(items)
    for row in sorted(rows, key=lambda r: r["index"]):
        print(json.dumps(row))
