"""Both offline policies use the same test and budget. Never supply the source path."""

import ast
import json
from functools import partial

from assist import assist
from context import digest
from env import grade
from field import HERE, run
from memory import load
from preserve import preserve
from trial import repair


def compare(c, root):
    library = load(HERE / "results/rules.json")
    results = {}
    proposals = {}
    for name, store in [("prior", None), ("memory", library)]:
        result, chosen = repair(
            c, root, partial(assist, extra="first", library=store), preserve
        )
        messages = result.pop("handoff", None)
        if messages:
            result["requestBytes"] = len(
                json.dumps(messages, ensure_ascii=False).encode()
            )
        results[name] = result
        if chosen:
            proposals[name] = chosen[result["lean"]["trials"][-1]["candidate"]]
    target, gold = grade(c)
    results.update(target=target, reference=digest(gold))
    for name, data in proposals.items():
        results[name]["sameAST"] = results[name]["lean"]["path"] == target and ast.dump(
            ast.parse(gold)
        ) == ast.dump(ast.parse(data))
    return results


if __name__ == "__main__":
    run(json.loads((HERE / "selected.json").read_text()), compare)
