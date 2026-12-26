"""Schedule independent clean checkouts. Never feed grading data to search."""

import json
import os
from pathlib import Path

import env

HERE = Path(__file__).parent.resolve()
env.CASES = json.loads((HERE / "cases.json").read_text())
env.NAMES["python-semver"] = "semver"


def batch(indices, action):
    shard = int(os.environ["SHARD"])
    width = int(os.environ.get("WIDTH", "16"))
    env.run(list(indices)[shard::width], action)


if __name__ == "__main__":
    batch(range(len(env.CASES)), env.control)
