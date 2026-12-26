"""Exploratory retest on known cases, separate from the paired token ledger."""

import json
from pathlib import Path

from environment import case, check, root
from guarded_edit import run_ahsare
from paired import Guard, digest, pack, view
from structural_edits import patterns


def main():
    c = case()
    path = root() / c["path"]
    original = path.read_bytes()
    visible = dict(view(original, c)["compact"])
    row = {
        "id": c["id"],
        "base": c["base"],
        "original": digest(original),
        "attempts": [],
    }
    for kind, answer, data in patterns(Guard(original, visible), run_ahsare):
        item = {"rule": kind, "answer": answer, "candidate": digest(data)}
        row["attempts"].append(item)
        try:
            item["payload"] = pack(root(), path, data)
            item["public"] = check(root(), c["id"], "public")
            if item["public"] == {"code": 0}:
                row["extra"] = check(root(), c["id"], "extra")
                row["suite"] = check(root(), c["id"], "suite")
                break
        finally:
            path.write_bytes(original)
    print(json.dumps(row))
    Path("patterns.json").write_text(json.dumps(row) + "\n")


if __name__ == "__main__":
    main()
