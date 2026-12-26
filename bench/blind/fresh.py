"""Time holdout. Use the unchanged solver and grade only after it stops."""

import json
import os
import tempfile
import time
from pathlib import Path
from unittest.mock import patch

import replay
from runner import HERE, check, checkout, digest, grade, passed


def evaluate(case, root):
    test = case["test"]
    checkout(case, root)
    result = {"id": case["fix"], "repo": case["repo"], "attempts": []}

    def observe(*args):
        outcome = attempt(*args)
        result["attempts"].append({**args[-2], "result": outcome})
        return outcome

    def monitor(*args):
        state = check(*args)
        result[args[1]] = {k: v for k, v in state.items() if k != "hits"}
        if "hits" in state:
            result["hits"] = len(state["hits"])
        return state

    attempt = replay.try_one
    start = time.monotonic()
    with (
        patch.object(replay, "try_one", observe),
        patch.object(replay, "check", monitor),
    ):
        try:
            result["choice"] = replay.solve(root, test)
        except RuntimeError as err:
            if str(err) != "No candidate passed":
                raise
            result["stop"] = "no candidate"
        except AssertionError:
            if "suite" in result and not passed(result["suite"]):
                result["stop"] = "suite failed"
            elif (
                not result.get("hits")
                or not result.get("trace", {}).get("failed")
                or result["trace"]["code"] != 1
            ):
                result["stop"] = "no usable failure"
            else:
                raise
    result["seconds"] = round(time.monotonic() - start, 2)
    if (
        result.get("hits")
        and result["trace"]["code"] == 1
        and result["trace"]["failed"]
    ):
        path, reference = grade(case, root)
        (root / path).write_bytes(reference)
        result["reference"] = digest(reference)
        result["moduleControl"] = check(root, "smoke", test)
        result["control"] = check(root, "suite", test.split("/")[0])
        if "choice" in result:
            result["rightFile"] = path == result["choice"]["path"]
    return result


if __name__ == "__main__":
    cases = json.loads((HERE / "fresh.json").read_text())
    with open("fresh.jsonl", "x") as out:
        for i, case in enumerate(cases):
            if i % 9 != int(os.environ["SHARD"]):
                continue
            with tempfile.TemporaryDirectory() as work:
                os.chmod(work, 0o755)
                print(case["fix"][:7], flush=True)
                result = evaluate(case, Path(work))
                print(json.dumps(result), file=out, flush=True)
