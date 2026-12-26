"""Fresh checkout for each hidden-target regression. Reuse the same isolated judge."""

import json
import os
from pathlib import Path

import env

HERE = Path(__file__).parent.resolve()
env.CASES = json.loads((HERE / "cases.json").read_text())
env.NAMES.update(
    {"jinja": "jinja2", "python-markdownify": "markdownify", "attrs": "attr"}
)


def run(indices, action):
    env.run(list(indices)[int(os.environ["SHARD"]) :: int(os.environ["WIDTH"])], action)


if __name__ == "__main__":
    run(range(len(env.CASES)), env.control)
