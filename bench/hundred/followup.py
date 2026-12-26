"""Measure ONLY new recipes, keeping seen cases and remaining controls separate."""

import ast
import json
from functools import partial

from assist import assist
from batch import HERE, batch
from context import digest
from env import grade
from preserve import preserve
from trial import repair


def followup(c, root):
    result, chosen = repair(c, root, partial(assist, extra="only"), preserve)
    target, gold = grade(c)
    result.update(target=target, reference=digest(gold))
    arm = result["lean"]
    if "selected" in arm:
        data = chosen[arm["trials"][-1]["candidate"]]
        result["sameAST"] = arm["path"] == target and ast.dump(
            ast.parse(gold)
        ) == ast.dump(ast.parse(data))
    return result


if __name__ == "__main__":
    valid = [
        r["index"]
        for r in map(
            json.loads, (HERE / "results/control.jsonl").read_text().splitlines()
        )
        if r["eligible"]
    ]
    batch(valid, followup)
