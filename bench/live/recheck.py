"""Reapply model-selected changes offline and run the separately written regressions."""

import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from common import HERE, check
from context import digest, pack
from model import apply


def replay(src, row):
    issue, arm = row["issue"], row["arm"]
    last = row["attempts"][-1]
    proposal = (HERE / "results" / f"{issue}-{arm}.json").read_text()
    assert digest(proposal.encode()) == last["reply"]
    with tempfile.TemporaryDirectory() as d:
        root = Path(d) / "tree"
        shutil.copytree(src, root)
        target = root / row["file"]
        assert target.resolve().is_relative_to(root / "src") and target.suffix == ".py"
        original = target.read_bytes()
        assert digest(original) == row["original"]
        data = apply(original, range(1, len(original.splitlines()) + 1), proposal)
        assert digest(data) == last["candidate"]
        if arm == "ahsare":
            assert pack(root, target, data) == last["payload"]
        else:
            target.write_bytes(data)
        public = check(root, "public", issue)
        extra = check(root, "extra", issue)
        assert public["code"] == 0 and extra == row["extra"]
        subprocess.run(
            ["git", "apply", "--include=tests/*", HERE / "reviewed" / f"{issue}.patch"],
            cwd=root,
            check=True,
        )
        assert target.read_bytes() == data
        suite = check(root, "suite")
        return {
            "issue": issue,
            "arm": arm,
            "candidate": last["candidate"],
            "public": public,
            "extra": extra,
            "suite": suite,
        }


if __name__ == "__main__":
    with open("replay.jsonl", "x") as out:
        for row in map(
            json.loads, (HERE / "results" / "paired.jsonl").read_text().splitlines()
        ):
            if row["attempts"][-1]["result"] == "selected":
                result = replay(Path(sys.argv[1]), row)
                print(result, flush=True)
                print(json.dumps(result), file=out, flush=True)
